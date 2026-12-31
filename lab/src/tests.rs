use super::*;

#[test]
fn gzip_primary_has_identical_read_calls_with_or_without_observers() -> Result<()> {
    struct Recorder<'a> {
        decoder: GzDecoder<&'a [u8]>,
        trace: Vec<(usize, usize, usize)>,
    }
    impl Read for Recorder<'_> {
        fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
            let n = self.decoder.read(buf)?;
            self.trace
                .push((buf.len(), n, self.decoder.get_ref().len()));
            Ok(n)
        }
    }
    for goal in [
        Goal::Prefix(1),
        Goal::Prefix(575),
        Goal::Prefix(576),
        Goal::Prefix(20_224),
        Goal::Check,
    ] {
        let measure = |observed: bool| -> Result<_> {
            let mut host = Recorder {
                decoder: GzDecoder::new(SAMPLE),
                trace: Vec::new(),
            };
            let mut plan = Plan::new(REV, LENGTH, goal, Limits::default())?;
            let end = plan.cost().decoded;
            let mut keys = vec![];
            let tap = if observed {
                for (id, (lo, hi)) in FILES.into_iter().enumerate() {
                    let size = (hi - lo).min(64);
                    plan.member(id as u64, lo..hi)?;
                    let g = plan.grant(id as u64, 0..size, Need::Preview)?;
                    for count in [1, 16, size] {
                        match plan.request(&[g.window(0..count)?]) {
                            Ok(key) => keys.push(key),
                            Err(Error::WouldExtend { .. }) => {}
                            Err(e) => return Err(e.into()),
                        }
                    }
                }
                Some(plan)
            } else {
                None
            };
            let (out, _) = drive(&mut host, end, goal == Goal::Check, tap)?;
            if let Some(out) = out {
                for key in keys {
                    assert!(!out.open(key)?[0].is_empty());
                }
            }
            Ok(host.trace)
        };
        assert_eq!(measure(false)?, measure(true)?);
    }
    Ok(())
}

#[test]
fn precomputed_index_matches_the_real_tar() -> Result<()> {
    let mut raw = vec![];
    GzDecoder::new(SAMPLE).read_to_end(&mut raw)?;
    assert_eq!(raw.len() as u64, LENGTH);
    let mut archive = tar::Archive::new(raw.as_slice());
    let mut actual = Vec::new();
    for entry in archive.entries()? {
        let file = entry?;
        assert!(file.header().entry_type().is_file());
        let start = file.raw_file_position();
        actual.push((start, start + file.size()));
    }
    assert_eq!(actual, FILES);
    Ok(())
}

#[test]
fn three_distinct_probes_share_a_real_pass() -> Result<()> {
    let short = demo(Some(576), 64, false)?;
    assert_eq!(short.kind, Ok("image/bmp"));
    assert_eq!(short.size, Ok(Some((96, 64))));
    assert_eq!(short.charset, Err(Error::WouldExtend { by: 19648 }));
    assert_eq!(short.ends, Err(Error::WouldCheck));
    assert_eq!((short.cost.retained, short.cost.disclosed), (64, 96));
    let full = demo(None, 4096, false)?;
    assert_eq!(full.charset, Ok(Some("windows-1251")));
    assert_eq!(full.ends, Ok(true));
    assert_eq!(
        full.cost,
        Cost {
            decoded: 22528,
            retained: 333,
            disclosed: 365,
            windows: 5,
            regions: 4
        }
    );
    assert_eq!(full.verdict, Verdict::Passed);
    Ok(())
}

#[test]
fn a_small_storage_budget_does_not_cancel_the_primary_job() -> Result<()> {
    let report = demo(None, 32, false)?;
    assert_eq!(report.kind, Ok("image/bmp"));
    assert_eq!(report.size, Err(Error::Limit(spanvisor::Budget::Retained)));
    assert_eq!(report.verdict, Verdict::Passed);
    assert_eq!(report.cost.decoded, LENGTH);
    Ok(())
}

#[test]
fn failed_gzip_check_publishes_no_report() {
    assert!(demo(None, 4096, true).is_err());
}

#[test]
fn actual_zip_entry_is_read_once_and_drained() -> Result<()> {
    let zip = include_bytes!("../fixtures/sample.zip");
    let r = zip_member(zip, 0)?;
    assert_eq!(r.kind, "image/bmp");
    assert_eq!(r.image_size, Some((96, 64)));
    assert_eq!(r.cost.decoded, 18486);
    assert_eq!(r.cost.retained, 4096);
    assert_eq!(r.cost.disclosed, 4608);
    assert!(zip_member(zip, 3).is_err());
    assert!(zip_member(&zip[..50], 0).is_err());
    Ok(())
}

#[test]
fn unknown_or_incomplete_probe_results_are_not_positive() {
    assert_eq!(encoding(b"abc\0def", true), None);
    assert_eq!(dimensions(b"BM"), None);
    assert_eq!(encoding("текст".as_bytes(), true), Some("UTF-8"));
}

#[test]
#[cfg(not(target_family = "wasm"))]
fn native_parallel_probes_match_serial_results_and_decode_cost() -> Result<()> {
    for goal in [None, Some(576), Some(20_224)] {
        for budget in [32, 333, 4096] {
            assert_eq!(
                demo_with_workers(goal, budget, false, 1)?,
                demo_with_workers(goal, budget, false, 4)?
            );
        }
    }
    Ok(())
}

#[test]
fn checked_real_decoder_with_shared_budget_refusal_keeps_the_read_trace() -> Result<()> {
    use spanvisor::{Budget, CaptureBudget, CaptureError};
    let budget = CaptureBudget::new(32);
    let request = || -> Result<_> {
        let mut plan = Plan::new(REV, LENGTH, Goal::Check, Limits::default())?;
        let (lo, hi) = FILES[0];
        plan.member(0, lo..hi)?;
        let grant = plan.grant(0, 0..32, Need::Checked)?;
        let ticket = plan.request(&[grant.window(0..32)?])?;
        Ok((plan, ticket))
    };
    let (plan_a, ticket_a) = request()?;
    let mut source_a = GzDecoder::new(SAMPLE);
    let mut observed_a = CaptureReader::new_with_budget(&mut source_a, plan_a, REV, &budget);
    let calls_a = primary_read(&mut observed_a, LENGTH, true)?;
    let delivery_a = observed_a.finish_checked(REV, Verdict::Passed)?;
    assert_eq!(delivery_a.open(ticket_a)?[0].len(), 32);
    assert_eq!(budget.reserved(), 32);

    // While the first delivery holds its capture, the second observes no data
    // but finishes the same decoder verification loop with the same costs.
    let (plan_b, _) = request()?;
    let mut source_b = GzDecoder::new(SAMPLE);
    let mut observed_b = CaptureReader::new_with_budget(&mut source_b, plan_b, REV, &budget);
    assert_eq!(primary_read(&mut observed_b, LENGTH, true)?, calls_a);
    assert_eq!(
        observed_b.finish_checked(REV, Verdict::Passed).err(),
        Some(CaptureError::Observer(Error::Limit(Budget::Retained)))
    );
    assert_eq!(source_a.get_ref().len(), source_b.get_ref().len());
    assert_eq!(budget.reserved(), 32);
    drop(delivery_a);
    assert_eq!(budget.reserved(), 0);
    Ok(())
}

#[test]
fn portable_runtime_contract_handles_early_stop_and_shared_quota() -> Result<()> {
    assert!(portability_contract()?);
    Ok(())
}

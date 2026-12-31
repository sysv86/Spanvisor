//! Working adapters for Spanvisor. Only the host reads the archive.
#![forbid(unsafe_code)]

use chardetng::{EncodingDetector, Iso2022JpDetection, Utf8Detection};
use file_format::FileFormat;
use flate2::bufread::GzDecoder;
use spanvisor::{
    CaptureReader, Cost, Delivery, Error, Goal, Limits, Need, ParallelJobError, ParallelLimits,
    Plan, Verdict,
};
use std::io::{self, Read};

mod layout {
    include!("../fixtures/layout.rs");
}
pub use layout::{FILES, LENGTH};
pub const SAMPLE: &[u8] = include_bytes!("../fixtures/sample.tar.gz");
const REV: u64 = 1; // the owner holds immutable bytes for this whole operation
pub type Failure = Box<dyn std::error::Error>;
pub type Result<T> = std::result::Result<T, Failure>;

/// Signature only. Complex readers and file access are disabled.
pub fn signature(data: &[u8]) -> &'static str {
    FileFormat::from_bytes(data).media_type()
}

/// Only header metadata. Bound dimensions again before allocating any pixels.
pub fn dimensions(data: &[u8]) -> Option<(usize, usize)> {
    let size = imagesize::blob_size(data).ok()?;
    let pixels = size.width.checked_mul(size.height)?;
    (1..=32_000_000)
        .contains(&pixels)
        .then_some((size.width, size.height))
}

/// For known text candidates only. A guess is for display, never a path or an ACL.
pub fn encoding(data: &[u8], complete: bool) -> Option<&'static str> {
    if data.is_empty() || data.contains(&0) {
        return None;
    }
    if std::str::from_utf8(data).is_ok() {
        return Some(encoding_rs::UTF_8.name());
    }
    let mut detector = EncodingDetector::new(Iso2022JpDetection::Deny);
    detector.feed(data, complete);
    let guess = detector.guess(None, Utf8Detection::Allow);
    let (_, malformed) = guess.decode_without_bom_handling(data);
    (!malformed).then_some(guess.name())
}

/// The host owns the read loop. Its read sizes depend only on the primary goal.
/// A rejected optional observer never causes a retry or a longer read.
fn drive(
    reader: &mut impl Read,
    length: u64,
    check: bool,
    plan: Option<Plan>,
) -> Result<(Option<Delivery>, usize)> {
    if let Some(plan) = plan {
        let mut observed = CaptureReader::new(reader, plan, REV);
        let calls = primary_read(&mut observed, length, check)?;
        let delivery = if check {
            observed.finish_checked(REV, Verdict::Passed)?
        } else {
            observed.finish_preview(REV)?
        };
        Ok((Some(delivery), calls))
    } else {
        Ok((None, primary_read(reader, length, check)?))
    }
}

// This is the whole pre-existing primary read/verification loop. It knows
// nothing about tickets, observer admission, or the capture budget.
fn primary_read(reader: &mut impl Read, length: u64, check: bool) -> Result<usize> {
    let mut buf = [0u8; 1024];
    let mut position = 0;
    let mut calls = 0;
    while position < length {
        let ask = (length - position).min(buf.len() as u64) as usize;
        let n = reader.read(&mut buf[..ask])?;
        calls += 1;
        if n == 0 {
            return Err(io::Error::from(io::ErrorKind::UnexpectedEof).into());
        }
        position += n as u64;
    }
    if check {
        // The decoder's existing EOF read finalizes its own integrity check.
        // Spanvisor never performs or requests it.
        calls += 1;
        if reader.read(&mut buf[..1])? != 0 {
            return Err("decoder exceeded its declared length".into());
        }
    }
    Ok(calls)
}

#[derive(Debug, PartialEq, Eq)]
pub struct Report {
    pub cost: Cost,
    pub calls: usize,
    pub verdict: Verdict,
    pub kind: std::result::Result<&'static str, Error>,
    pub size: std::result::Result<Option<(usize, usize)>, Error>,
    pub charset: std::result::Result<Option<&'static str>, Error>,
    pub ends: std::result::Result<bool, Error>,
}

/// Run the real single-member gzip fixture with a pre-existing TAR index.
/// None means the primary task is a full integrity check.
pub fn demo(prefix: Option<u64>, retained: usize, corrupt: bool) -> Result<Report> {
    let workers = if cfg!(target_family = "wasm") { 1 } else { 4 };
    demo_with_workers(prefix, retained, corrupt, workers)
}

/// Run the same archive with an explicit native worker limit. Browser WASM
/// callers must request one worker. The host reads exactly the same prefix.
pub fn demo_with_workers(
    prefix: Option<u64>,
    retained: usize,
    corrupt: bool,
    workers: usize,
) -> Result<Report> {
    let goal = prefix.map_or(Goal::Check, Goal::Prefix);
    let mut plan = Plan::new(
        REV,
        LENGTH,
        goal,
        Limits {
            retained,
            ..Limits::default()
        },
    )?;
    for (id, (lo, hi)) in FILES.into_iter().enumerate() {
        plan.member(id as u64, lo..hi)?;
    }
    let magic = plan.grant(0, 0..32, Need::Preview)?;
    let image = plan.grant(0, 0..64, Need::Preview)?;
    let text = plan.grant(1, 0..256, Need::Preview)?;
    let first = plan.grant(2, 0..5, Need::Checked)?;
    let len = FILES[2].1 - FILES[2].0;
    let last = plan.grant(2, len - 8..len, Need::Checked)?;
    let a = plan.request(&[magic.window(0..32)?]);
    let b = plan.request(&[image.window(0..64)?]);
    let c = plan.request(&[text.window(0..256)?]);
    let d = plan.request(&[first.window(0..5)?, last.window(len - 8..len)?]);
    let mut data = SAMPLE.to_vec();
    if corrupt {
        if prefix.is_some() {
            return Err("CRC exercise needs a full verification".into());
        }
        data[SAMPLE.len() - 8] ^= 1;
    }
    let mut decoder = GzDecoder::new(data.as_slice());
    let (out, calls) = drive(
        &mut decoder,
        prefix.unwrap_or(LENGTH),
        prefix.is_none(),
        Some(plan),
    )?;
    if prefix.is_none() && !decoder.into_inner().is_empty() {
        return Err("unexpected trailing input".into());
    }
    let out = out.ok_or("missing capture")?;
    // Different consumers can use a single bounded worker batch. Keep the
    // admission outcome for a rejected request; no worker may run for it.
    enum Probe {
        Kind(&'static str),
        Size(Option<(usize, usize)>),
        Charset(Option<&'static str>),
        Ends(bool),
    }
    let mut tickets = Vec::new();
    let mut kinds = Vec::new();
    let mut received: [Option<std::result::Result<Probe, Error>>; 4] =
        std::array::from_fn(|_| None);
    for (index, request) in [a, b, c, d].into_iter().enumerate() {
        match request {
            Ok(ticket) => {
                tickets.push(ticket);
                kinds.push(index);
            }
            Err(error) => received[index] = Some(Err(error)),
        }
    }
    let batch = out.process_parallel_indexed(
        tickets,
        ParallelLimits { workers, jobs: 4 },
        |index, views| match kinds[index] {
            0 => Probe::Kind(signature(views[0])),
            1 => Probe::Size(dimensions(views[0])),
            2 => Probe::Charset(encoding(views[0], false)),
            _ => Probe::Ends(views[0] == b"Final" && views[1] == b"rchive.\n"),
        },
    )?;
    for (index, result) in kinds.into_iter().zip(batch) {
        received[index] = Some(match result {
            Ok(probe) => Ok(probe),
            Err(ParallelJobError::Delivery(error)) => Err(error),
            Err(error) => return Err(error.into()),
        });
    }
    let [kind, size, charset, ends] = received;
    let kind = match kind.ok_or("missing format probe")? {
        Ok(Probe::Kind(v)) => Ok(v),
        Err(e) => Err(e),
        _ => return Err("unexpected format probe".into()),
    };
    let size = match size.ok_or("missing dimension probe")? {
        Ok(Probe::Size(v)) => Ok(v),
        Err(e) => Err(e),
        _ => return Err("unexpected dimension probe".into()),
    };
    let charset = match charset.ok_or("missing encoding probe")? {
        Ok(Probe::Charset(v)) => Ok(v),
        Err(e) => Err(e),
        _ => return Err("unexpected encoding probe".into()),
    };
    let ends = match ends.ok_or("missing end probe")? {
        Ok(Probe::Ends(v)) => Ok(v),
        Err(e) => Err(e),
        _ => return Err("unexpected end probe".into()),
    };
    Ok(Report {
        cost: out.cost(),
        calls,
        verdict: out.verdict(),
        kind,
        size,
        charset,
        ends,
    })
}

#[cfg(not(target_arch = "wasm32"))]
mod zip_host;
#[cfg(not(target_arch = "wasm32"))]
pub use zip_host::{ZipReport, zip_member};

#[cfg(test)]
mod tests;

/// Portable contract probe for the built-in browser fixture. It exercises
/// bounded scheduling, an early stop and a late ticket without any host I/O.
pub fn portability_contract() -> Result<bool> {
    use spanvisor::{CaptureBudget, ParallelError};
    let budget = CaptureBudget::new(4);
    let mut plan = Plan::new(REV, 8, Goal::Prefix(8), Limits::default())?;
    plan.member(0, 0..8)?;
    let grant = plan.grant(0, 0..8, Need::Preview)?;
    let a = plan.request(&[grant.window(0..2)?])?;
    let b = plan.request(&[grant.window(6..8)?])?;
    let c = plan.request(&[grant.window(0..2)?])?;
    let d = plan.request(&[grant.window(6..8)?])?;
    let mut tap = plan.begin_with_budget(&budget)?;
    tap.push(REV, 0, b"abc")?;
    let delivery = tap.stop_preview(REV)?;
    let want = [Ok(2), Err(ParallelJobError::Delivery(Error::NotReached))];
    let parallel = delivery.process_parallel(
        vec![a, b],
        ParallelLimits {
            workers: 2,
            jobs: 2,
        },
        |views| views[0].len(),
    );
    let parallel_ok = if cfg!(target_family = "wasm") {
        parallel == Err(ParallelError::Unsupported)
    } else {
        parallel? == want
    };
    let serial = delivery.process_parallel(
        vec![c, d],
        ParallelLimits {
            workers: 1,
            jobs: 2,
        },
        |views| views[0].len(),
    )?;
    let held = budget.reserved() == 4 && delivery.cost().decoded == 3;
    drop(delivery);
    Ok(parallel_ok && serial == want && held && budget.reserved() == 0)
}

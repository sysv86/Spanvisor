use spanvisor::{CaptureError, CaptureReader, Error, Goal, Limits, Need, Plan, Ticket, Verdict};
use std::io::{self, Cursor, Read};

fn preview(length: u64, limit: u64) -> (Plan, Ticket) {
    let mut plan = Plan::new(7, length, Goal::Prefix(limit), Limits::default()).unwrap();
    plan.member(4, 0..length).unwrap();
    let grant = plan.grant(4, 0..2, Need::Preview).unwrap();
    let ticket = plan.request(&[grant.window(0..2).unwrap()]).unwrap();
    (plan, ticket)
}

#[test]
fn observer_keeps_primary_reads_and_returns_authorized_prefix() {
    let (plan, ticket) = preview(8, 8);
    let mut original = Cursor::new(b"abcdefgh");
    let mut observed = CaptureReader::new(&mut original, plan, 7);
    let mut chunk = [0; 3];
    assert_eq!(observed.read(&mut []).unwrap(), 0);
    assert_eq!(observed.read(&mut chunk).unwrap(), 3);
    assert_eq!(&chunk, b"abc");
    let result = observed.finish_preview(7).unwrap();
    assert_eq!(result.open(ticket).unwrap(), [b"ab"]);
    assert_eq!(original.position(), 3);
}

#[test]
fn inconsistent_observer_prefix_does_not_limit_primary_read() {
    let (plan, _ticket) = preview(8, 2);
    let mut observed = CaptureReader::new(Cursor::new(b"abcdefgh"), plan, 7);
    let mut chunk = [0; 8];
    assert_eq!(observed.read(&mut chunk).unwrap(), 8);
    assert_eq!(&chunk, b"abcdefgh");
    assert_eq!(
        observed.finish_preview(7).err(),
        Some(CaptureError::Observer(Error::Sequence))
    );
}

#[test]
fn early_eof_withholds_even_completed_ticket() {
    let (plan, _ticket) = preview(8, 8);
    let mut observed = CaptureReader::new(Cursor::new(b"abc"), plan, 7);
    let mut chunk = [0; 8];
    assert_eq!(observed.read(&mut chunk).unwrap(), 3);
    assert_eq!(observed.read(&mut chunk).unwrap(), 0);
    assert_eq!(
        observed.finish_preview(7).err(),
        Some(CaptureError::UnexpectedEof)
    );
}

#[test]
fn changed_source_revision_withholds_delivery() {
    let (plan, _ticket) = preview(8, 8);
    let mut observed = CaptureReader::new(Cursor::new(b"abcdefgh"), plan, 7);
    let mut chunk = [0; 8];
    assert_eq!(observed.read(&mut chunk).unwrap(), 8);
    assert_eq!(
        observed.finish_preview(8).err(),
        Some(CaptureError::Observer(Error::Stale))
    );
}

#[test]
fn read_failure_is_preserved_and_invalidates_capture() {
    let (plan, _ticket) = preview(8, 8);
    let mut observed = CaptureReader::new(FailingReader, plan, 7);
    let mut chunk = [0; 8];
    let error = observed.read(&mut chunk).unwrap_err();
    assert_eq!(error.kind(), io::ErrorKind::BrokenPipe);
    assert_eq!(error.to_string(), "fixture failed");
    assert_eq!(
        observed.finish_preview(7).err(),
        Some(CaptureError::ReadFailed)
    );
}

struct FailingReader;
impl Read for FailingReader {
    fn read(&mut self, _: &mut [u8]) -> io::Result<usize> {
        Err(io::Error::new(io::ErrorKind::BrokenPipe, "fixture failed"))
    }
}

#[test]
fn broken_reader_count_does_not_panic_adapter_or_release_data() {
    let (plan, _ticket) = preview(8, 8);
    let mut observed = CaptureReader::new(BrokenReader, plan, 7);
    let mut chunk = [0; 4];
    assert_eq!(observed.read(&mut chunk).unwrap(), 5);
    assert_eq!(
        observed.finish_preview(7).err(),
        Some(CaptureError::InvalidReadCount)
    );
}

struct BrokenReader;
impl Read for BrokenReader {
    fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
        Ok(buffer.len() + 1)
    }
}

#[test]
fn preview_adapter_cannot_attest_checked_delivery() {
    let mut plan = Plan::new(7, 8, Goal::Check, Limits::default()).unwrap();
    plan.member(4, 0..8).unwrap();
    let grant = plan.grant(4, 0..2, Need::Checked).unwrap();
    let _ticket = plan.request(&[grant.window(0..2).unwrap()]).unwrap();
    let mut observed = CaptureReader::new(Cursor::new(b"abcdefgh"), plan, 7);
    let mut chunk = [0; 8];
    assert_eq!(observed.read(&mut chunk).unwrap(), 8);
    assert_eq!(
        observed.finish_preview(7).err(),
        Some(CaptureError::Observer(Error::Integrity))
    );
}

#[test]
fn vectored_reads_preserve_original_call_and_contiguous_capture() {
    use std::io::IoSliceMut;
    struct Vectored {
        calls: usize,
    }
    impl Read for Vectored {
        fn read(&mut self, _: &mut [u8]) -> io::Result<usize> {
            panic!("scalar fallback")
        }
        fn read_vectored(&mut self, buffers: &mut [IoSliceMut<'_>]) -> io::Result<usize> {
            self.calls += 1;
            buffers[0][0] = b'a';
            buffers[2][..2].copy_from_slice(b"bc");
            Ok(3)
        }
    }
    let (plan, ticket) = preview(8, 8);
    let mut source = Vectored { calls: 0 };
    let mut observed = CaptureReader::new(&mut source, plan, 7);
    let mut left = [0; 1];
    let mut right = [0; 5];
    let mut empty = [];
    let mut vectors = [
        IoSliceMut::new(&mut left),
        IoSliceMut::new(&mut empty),
        IoSliceMut::new(&mut right),
    ];
    assert_eq!(observed.read_vectored(&mut vectors).unwrap(), 3);
    let result = observed.finish_preview(7).unwrap();
    assert_eq!(result.open(ticket).unwrap(), [b"ab"]);
    assert_eq!(result.cost().decoded, 3);
    assert_eq!(source.calls, 1);
    assert_eq!(&right[..2], b"bc");
}

#[test]
fn invalid_vectored_count_invalidates_without_altering_result() {
    use std::io::IoSliceMut;
    struct Invalid;
    impl Read for Invalid {
        fn read(&mut self, _: &mut [u8]) -> io::Result<usize> {
            unreachable!()
        }
        fn read_vectored(&mut self, _: &mut [IoSliceMut<'_>]) -> io::Result<usize> {
            Ok(100)
        }
    }
    let (plan, _) = preview(8, 8);
    let mut observed = CaptureReader::new(Invalid, plan, 7);
    let mut a = [0; 2];
    let mut b = [0; 3];
    let mut vectors = [IoSliceMut::new(&mut a), IoSliceMut::new(&mut b)];
    assert_eq!(observed.read_vectored(&mut vectors).unwrap(), 100);
    assert_eq!(
        observed.finish_preview(7).err(),
        Some(CaptureError::InvalidReadCount)
    );
}

fn checked() -> (Plan, Ticket) {
    let mut plan = Plan::new(7, 8, Goal::Check, Limits::default()).unwrap();
    plan.member(4, 0..8).unwrap();
    let grant = plan.grant(4, 0..8, Need::Checked).unwrap();
    let ticket = plan
        .request(&[grant.window(6..8).unwrap(), grant.window(0..2).unwrap()])
        .unwrap();
    (plan, ticket)
}

#[test]
fn checked_pass_reuses_host_reads_and_does_not_probe_for_eof() {
    struct Source {
        calls: usize,
    }
    impl Read for Source {
        fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
            assert_eq!(self.calls, 0, "unexpected additional read");
            self.calls += 1;
            buf.copy_from_slice(b"abcdefgh");
            Ok(8)
        }
    }
    let (plan, ticket) = checked();
    let mut source = Source { calls: 0 };
    let mut observed = CaptureReader::new(&mut source, plan, 7);
    let mut buf = [0; 8];
    observed.read_exact(&mut buf).unwrap();
    assert_eq!(buf, *b"abcdefgh");
    let delivery = observed.finish_checked(7, Verdict::Passed).unwrap();
    assert_eq!(delivery.verdict(), Verdict::Passed);
    assert_eq!(delivery.open(ticket).unwrap(), [b"gh", b"ab"]);
    assert_eq!(source.calls, 1);
}

#[test]
fn checked_pass_refuses_unverified_negative_and_wrong_mode_verdicts() {
    for (is_checked, verdict) in [
        (true, Verdict::Unchecked),
        (true, Verdict::Failed),
        (false, Verdict::Passed),
        (false, Verdict::Unchecked),
        (false, Verdict::Failed),
    ] {
        let (plan, _) = if is_checked { checked() } else { preview(8, 8) };
        let mut reader = CaptureReader::new(Cursor::new(b"abcdefgh"), plan, 7);
        reader.read_exact(&mut [0; 8]).unwrap();
        assert_eq!(
            reader.finish_checked(7, verdict).err(),
            Some(CaptureError::Observer(Error::Integrity))
        );
    }
}

#[test]
fn checked_pass_refuses_short_and_overlong_primary_reads_and_changed_revision() {
    for (extent, revision, error) in [
        (2, 7, Error::Sequence),
        (9, 7, Error::Sequence),
        (8, 8, Error::Stale),
    ] {
        let (plan, _) = checked();
        let mut reader = CaptureReader::new(Cursor::new(b"abcdefghi"), plan, 7);
        reader.read_exact(&mut [0; 9][..extent]).unwrap();
        assert_eq!(
            reader.finish_checked(revision, Verdict::Passed).err(),
            Some(CaptureError::Observer(error))
        );
    }
}

#[test]
fn checked_pass_remembers_eof_and_error_even_if_host_reports_success() {
    let (plan, _) = checked();
    let mut truncated = CaptureReader::new(Cursor::new(b"abcd"), plan, 7);
    truncated.read_to_end(&mut Vec::new()).unwrap();
    assert_eq!(
        truncated.finish_checked(7, Verdict::Passed).err(),
        Some(CaptureError::UnexpectedEof)
    );

    // Payload is complete, but the decoder reports a failing trailer afterwards.
    let (plan, _) = checked();
    let mut trailing = CaptureReader::new(Cursor::new(b"abcdefgh").chain(FailingReader), plan, 7);
    trailing.read_exact(&mut [0; 8]).unwrap();
    assert_eq!(
        trailing.read(&mut [0]).unwrap_err().kind(),
        io::ErrorKind::BrokenPipe
    );
    assert_eq!(
        trailing.finish_checked(7, Verdict::Passed).err(),
        Some(CaptureError::ReadFailed)
    );
}

#[test]
fn admission_refusal_disables_checked_capture_not_primary_reads() {
    use spanvisor::{Budget, CaptureBudget};

    let budget = CaptureBudget::new(4);
    let (first, first_ticket) = checked();
    let (second, _) = checked();
    let mut first = CaptureReader::new_with_budget(Cursor::new(b"abcdefgh"), first, 7, &budget);
    assert_eq!(budget.reserved(), 4);
    let mut refused = CaptureReader::new_with_budget(Cursor::new(b"12345678"), second, 7, &budget);
    let mut bytes = [0; 8];
    refused.read_exact(&mut bytes).unwrap();
    assert_eq!(bytes, *b"12345678");
    assert_eq!(
        refused.finish_checked(7, Verdict::Passed).err(),
        Some(CaptureError::Observer(Error::Limit(Budget::Retained)))
    );
    first.read_exact(&mut bytes).unwrap();
    let delivery = first.finish_checked(7, Verdict::Passed).unwrap();
    assert_eq!(delivery.open(first_ticket).unwrap(), [b"gh", b"ab"]);
    assert_eq!(budget.reserved(), 4);
    drop(delivery);
    assert_eq!(budget.reserved(), 0);
}

#[test]
fn late_decoder_error_releases_reserved_bytes_before_adapter_is_dropped() {
    use spanvisor::CaptureBudget;
    let budget = CaptureBudget::new(4);
    let (plan, _) = checked();
    let mut reader = CaptureReader::new_with_budget(
        Cursor::new(b"abcdefgh").chain(FailingReader),
        plan,
        7,
        &budget,
    );
    reader.read_exact(&mut [0; 8]).unwrap();
    assert_eq!(budget.reserved(), 4);
    assert!(reader.read(&mut [0]).is_err());
    assert_eq!(budget.reserved(), 0);
    assert_eq!(
        reader.finish_checked(7, Verdict::Passed).err(),
        Some(CaptureError::ReadFailed)
    );
}

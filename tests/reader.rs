use spanvisor::{CaptureError, CaptureReader, Error, Goal, Limits, Need, Plan, Ticket};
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

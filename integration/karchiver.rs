//! Tests against the exact production Scanner and scan_reader in a Git commit.
//! Run with scripts/karchiver.sh <checkout> [commit].
#![forbid(unsafe_code)]

#[allow(dead_code)]
mod content_search {
    include!(env!("KARCHIVER_SCANNER"));
}
use content_search::{LineMatch, scan_reader};
use spanvisor::{CaptureError, CaptureReader, Error, Goal, Limits, Need, Plan, Ticket, Verdict};
use std::io::{self, Cursor, Read};

const REVISION: u64 = 9;

#[derive(Debug, PartialEq, Eq)]
struct Call {
    requested: usize,
    returned: Option<usize>,
}

/// Make the decoder's externally visible Read calls comparable even when the
/// production scanner supplies a 64 KiB buffer.
struct TraceReader<R> {
    reader: R,
    fragment: usize,
    calls: Vec<Call>,
}

impl<R: Read> TraceReader<R> {
    fn new(reader: R, fragment: usize) -> Self {
        Self {
            reader,
            fragment,
            calls: Vec::new(),
        }
    }
}

impl<R: Read> Read for TraceReader<R> {
    fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
        let requested = buffer.len();
        let n = requested.min(self.fragment);
        let result = self.reader.read(&mut buffer[..n]);
        self.calls.push(Call {
            requested,
            returned: result.as_ref().ok().copied(),
        });
        result
    }
}

fn matched(a: &io::Result<Option<LineMatch>>, b: &io::Result<Option<LineMatch>>) {
    match (a, b) {
        (Ok(a), Ok(b)) => assert_eq!(a, b),
        (Err(a), Err(b)) => assert_eq!(a.kind(), b.kind()),
        _ => panic!("capture changed the primary result"),
    }
}

fn plan_with_tickets(size: u64, prefix: u64) -> (Plan, Ticket, Option<Ticket>) {
    let mut plan = Plan::new(REVISION, size, Goal::Prefix(prefix), Limits::default()).unwrap();
    plan.member(3, 0..size).unwrap();
    let head = plan.grant(3, 0..5, Need::Preview).unwrap();
    let preview = plan.request(&[head.window(0..5).unwrap()]).unwrap();
    let tail = plan.grant(3, size - 4..size, Need::Preview).unwrap();
    let pair = plan.request(&[
        head.window(0..5).unwrap(),
        tail.window(size - 4..size).unwrap(),
    ]);
    let pair = if prefix < size {
        assert_eq!(pair.err(), Some(Error::WouldExtend { by: size - prefix }));
        None
    } else {
        Some(pair.unwrap())
    };
    (plan, preview, pair)
}

#[test]
fn first_match_releases_only_reached_tickets() {
    let data = b"title\nneedle found\nthese bytes must never cause a second read";
    let size = data.len() as u64;
    let (plan, preview, pair) = plan_with_tickets(size, size);
    let mut baseline = TraceReader::new(Cursor::new(data), 10);
    let reference = scan_reader(&mut baseline, "needle", true, size);
    let mut observed = TraceReader::new(Cursor::new(data), 10);
    let mut tap = CaptureReader::new(&mut observed, plan, REVISION);
    let result = scan_reader(&mut tap, "needle", true, size);
    matched(&reference, &result);
    assert_eq!(result.unwrap().unwrap().line, 2);
    let delivery = tap.finish_preview(REVISION).unwrap();
    assert_eq!(baseline.calls, observed.calls);
    assert_eq!(observed.reader.position(), 20);
    assert_eq!(delivery.verdict(), Verdict::Unchecked);
    assert_eq!(delivery.cost().decoded, 20);
    assert_eq!(delivery.open(preview).unwrap(), [b"title"]);
    assert_eq!(delivery.open(pair.unwrap()), Err(Error::NotReached));
}

#[test]
fn no_match_delivers_all_requested_windows() {
    let data = b"title\nalpha\nbeta\nno match!\n";
    let size = data.len() as u64;
    let (plan, preview, pair) = plan_with_tickets(size, size);
    let mut baseline = TraceReader::new(Cursor::new(data), 7);
    let reference = scan_reader(&mut baseline, "needle", true, size + 32);
    let mut observed = TraceReader::new(Cursor::new(data), 7);
    let mut tap = CaptureReader::new(&mut observed, plan, REVISION);
    let result = scan_reader(&mut tap, "needle", true, size + 32);
    matched(&reference, &result);
    assert!(result.unwrap().is_none());
    let delivery = tap.finish_preview(REVISION).unwrap();
    assert_eq!(baseline.calls, observed.calls);
    assert_eq!(observed.reader.position(), size);
    assert_eq!(delivery.open(preview).unwrap(), [b"title"]);
    let views = delivery.open(pair.unwrap()).unwrap();
    assert_eq!(views, [&data[..5], &data[data.len() - 4..]]);
}

#[test]
fn fixed_prefix_cannot_be_extended_by_capture() {
    let data = b"title\nalpha\nneedle beyond authorized primary prefix";
    let size = data.len() as u64;
    let prefix = 11;
    let (plan, preview, pair) = plan_with_tickets(size, prefix);
    assert!(pair.is_none());
    let mut baseline = TraceReader::new(Cursor::new(data), 7);
    let reference = scan_reader(&mut baseline, "needle", true, prefix);
    let mut observed = TraceReader::new(Cursor::new(data), 7);
    let mut tap = CaptureReader::new(&mut observed, plan, REVISION);
    let result = scan_reader(&mut tap, "needle", true, prefix);
    matched(&reference, &result);
    assert!(result.unwrap().is_none());
    let delivery = tap.finish_preview(REVISION).unwrap();
    assert_eq!(baseline.calls, observed.calls);
    assert_eq!(observed.reader.position(), prefix);
    assert_eq!(delivery.open(preview).unwrap(), [b"title"]);
}

#[test]
fn truncation_blocks_all_delivery_even_when_search_returns_ok() {
    let data = b"title\nalpha\nbeta\n";
    let declared = data.len() as u64 + 10;
    let (plan, _preview, _pair) = plan_with_tickets(declared, declared);
    let mut baseline = TraceReader::new(Cursor::new(data), 8);
    let reference = scan_reader(&mut baseline, "needle", true, declared);
    let mut observed = TraceReader::new(Cursor::new(data), 8);
    let mut tap = CaptureReader::new(&mut observed, plan, REVISION);
    let result = scan_reader(&mut tap, "needle", true, declared);
    matched(&reference, &result);
    assert!(result.unwrap().is_none());
    assert_eq!(
        tap.finish_preview(REVISION).err(),
        Some(CaptureError::UnexpectedEof)
    );
    assert_eq!(baseline.calls, observed.calls);
}

struct FailingReader(bool);
impl Read for FailingReader {
    fn read(&mut self, output: &mut [u8]) -> io::Result<usize> {
        if self.0 {
            return Err(io::Error::other("fixture read failed"));
        }
        self.0 = true;
        output[..5].copy_from_slice(b"title");
        Ok(5)
    }
}

#[test]
fn decoder_error_cannot_release_a_partial_capture() {
    let (plan, _preview, _pair) = plan_with_tickets(20, 20);
    let mut baseline = TraceReader::new(FailingReader(false), 10);
    let reference = scan_reader(&mut baseline, "needle", true, 20);
    let mut observed = TraceReader::new(FailingReader(false), 10);
    let mut tap = CaptureReader::new(&mut observed, plan, REVISION);
    let result = scan_reader(&mut tap, "needle", true, 20);
    matched(&reference, &result);
    assert!(result.is_err());
    assert_eq!(
        tap.finish_preview(REVISION).err(),
        Some(CaptureError::ReadFailed)
    );
    assert_eq!(baseline.calls, observed.calls);
}

#[test]
fn observer_failure_does_not_change_search_or_read_calls() {
    let data = b"title\nalpha\nneedle found\n";
    let size = data.len() as u64;
    // Deliberately mismatch only the observer's revision. It must be disabled
    // without terminating or repeating the original operation.
    let (plan, _preview, _pair) = plan_with_tickets(size, size);
    let mut baseline = TraceReader::new(Cursor::new(data), 7);
    let reference = scan_reader(&mut baseline, "needle", true, size);
    let mut observed = TraceReader::new(Cursor::new(data), 7);
    let mut tap = CaptureReader::new(&mut observed, plan, REVISION + 1);
    let result = scan_reader(&mut tap, "needle", true, size);
    matched(&reference, &result);
    assert_eq!(result.unwrap().unwrap().line, 3);
    assert_eq!(
        tap.finish_preview(REVISION + 1).err(),
        Some(CaptureError::Observer(Error::Stale))
    );
    assert_eq!(baseline.calls, observed.calls);
}

#[test]
fn revision_change_at_completion_blocks_delivery() {
    let data = b"title\nneedle\n";
    let size = data.len() as u64;
    let (plan, _preview, _pair) = plan_with_tickets(size, size);
    let mut source = Cursor::new(data);
    let mut tap = CaptureReader::new(&mut source, plan, REVISION);
    assert!(
        scan_reader(&mut tap, "needle", true, size)
            .unwrap()
            .is_some()
    );
    assert_eq!(
        tap.finish_preview(REVISION + 1).err(),
        Some(CaptureError::Observer(Error::Stale))
    );
}

#[test]
fn empty_read_is_not_an_eof_event() {
    let data = b"title\nneedle\n";
    let size = data.len() as u64;
    let (plan, preview, _pair) = plan_with_tickets(size, size);
    let mut source = Cursor::new(data);
    let mut tap = CaptureReader::new(&mut source, plan, REVISION);
    assert_eq!(tap.read(&mut []).unwrap(), 0);
    assert!(
        scan_reader(&mut tap, "needle", true, size)
            .unwrap()
            .is_some()
    );
    let delivery = tap.finish_preview(REVISION).unwrap();
    assert_eq!(delivery.open(preview).unwrap(), [b"title"]);
}

#[test]
fn parallel_consumers_do_not_reread_or_release_unreached_windows() {
    use spanvisor::{ParallelJobError, ParallelLimits};

    let data = b"title\nneedle found\nthese bytes must never cause a second read";
    let size = data.len() as u64;
    let (plan, preview, pair) = plan_with_tickets(size, size);
    let mut baseline = TraceReader::new(Cursor::new(data), 10);
    let reference = scan_reader(&mut baseline, "needle", true, size);
    let mut observed = TraceReader::new(Cursor::new(data), 10);
    let mut tap = CaptureReader::new(&mut observed, plan, REVISION);
    let result = scan_reader(&mut tap, "needle", true, size);
    matched(&reference, &result);
    let delivery = tap.finish_preview(REVISION).unwrap();
    let actual = delivery
        .process_parallel(
            vec![preview, pair.unwrap()],
            ParallelLimits {
                workers: 2,
                jobs: 2,
            },
            |views| views.iter().map(|view| view.len()).sum::<usize>(),
        )
        .unwrap();
    assert_eq!(
        actual,
        [Ok(5), Err(ParallelJobError::Delivery(Error::NotReached))]
    );
    assert_eq!(baseline.calls, observed.calls);
    assert_eq!(observed.reader.position(), 20);
}

#[cfg(feature = "karchiver-interop")]
mod archive_cases;

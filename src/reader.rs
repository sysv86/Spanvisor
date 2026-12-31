//! Opt-in capture adapter for an existing, host-authorized pull-based decode loop.
//!
//! The host owns the reader, policy, source revision, and successful-stop
//! decision. No archive paths or additional reader calls are introduced.

use crate::{Budget, BudgetedBeginError, CaptureBudget, Delivery, Error, Plan, Tap, Verdict};
use std::fmt;
use std::io::{self, IoSliceMut, Read};

/// Failure of optional capture never changes the primary reader's result.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CaptureError {
    /// Spanvisor refused or invalidated capture.
    Observer(Error),
    /// The underlying reader returned an error.
    ReadFailed,
    /// The reader reached EOF before the declared pass extent.
    UnexpectedEof,
    /// The observed byte count exceeded the coordinate representation.
    LengthOverflow,
    /// The underlying reader violated its contract by reporting more bytes
    /// than fit in the supplied buffer.
    InvalidReadCount,
}

impl fmt::Display for CaptureError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "Spanvisor capture: {self:?}")
    }
}

impl std::error::Error for CaptureError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Observer(error) => Some(error),
            _ => None,
        }
    }
}

/// Transparently observes reads already requested by the host.
///
/// Each `read` or `read_vectored` call delegates to the host-supplied reader
/// exactly once. Other `Read` helpers use the standard trait defaults.
/// Capture failure never alters the underlying read result.
/// The trusted host must retain its existing source, cancellation and archive
/// safety checks. Settle a normal prefix preview with [Self::finish_preview].
/// For a full integrity pass, settle with [Self::finish_checked] using the
/// outcome of the decoder or verifier already used by the host.
///
/// ```
/// use spanvisor::{CaptureReader, Goal, Limits, Need, Plan};
/// use std::io::{Cursor, Read};
/// # fn main() -> Result<(), Box<dyn std::error::Error>> {
/// let mut plan = Plan::new(1, 6, Goal::Prefix(6), Limits::default())?;
/// plan.member(0, 0..6)?;
/// let grant = plan.grant(0, 0..2, Need::Preview)?;
/// let ticket = plan.request(&[grant.window(0..2)?])?;
/// let mut source = Cursor::new(b"abcdef");
/// let mut observed = CaptureReader::new(&mut source, plan, 1);
/// let mut buffer = [0; 4];
/// observed.read_exact(&mut buffer)?;
/// // The primary job completed normally and source generation is unchanged.
/// let delivery = observed.finish_preview(1)?;
/// assert_eq!(delivery.open(ticket)?, [b"ab"]);
/// assert_eq!(source.position(), 4);
/// # Ok(()) }
/// ```
pub struct CaptureReader<R> {
    reader: R,
    capture: Option<Tap>,
    failure: Option<CaptureError>,
    revision: u64,
    expected_prefix: u64,
    position: u64,
}

impl<R: Read> CaptureReader<R> {
    /// Freeze the caller's preauthorized plan. A failed buffer reservation
    /// disables capture without failing the primary operation.
    pub fn new(reader: R, plan: Plan, revision: u64) -> Self {
        let expected_prefix = plan.cost().decoded;
        Self::from_capture(reader, revision, expected_prefix, plan.begin())
    }

    /// Like [`Self::new`], but reserve the plan's retained bytes against a
    /// shared budget before allocating the buffer. If the budget refuses the
    /// reservation, primary reads still work and finishing returns
    /// `CaptureError::Observer(Error::Limit(Budget::Retained))`.
    /// Use [`Plan::begin_with_budget`] directly if the host needs admission
    /// details before it starts reading.
    pub fn new_with_budget(reader: R, plan: Plan, revision: u64, budget: &CaptureBudget) -> Self {
        let expected_prefix = plan.cost().decoded;
        let capture = plan.begin_with_budget(budget).map_err(|error| match error {
            BudgetedBeginError::Capacity { .. } => Error::Limit(Budget::Retained),
            BudgetedBeginError::Capture(error) => error,
        });
        Self::from_capture(reader, revision, expected_prefix, capture)
    }

    fn from_capture(
        reader: R,
        revision: u64,
        expected_prefix: u64,
        capture: Result<Tap, Error>,
    ) -> Self {
        let (capture, failure) = match capture {
            Ok(tap) => (Some(tap), None),
            Err(error) => (None, Some(CaptureError::Observer(error))),
        };
        Self {
            reader,
            capture,
            failure,
            revision,
            expected_prefix,
            position: 0,
        }
    }

    /// Release views after the host confirms a successful, normal preview stop.
    ///
    /// On cancellation, primary error, or invalid source, drop this adapter
    /// instead. A successful prefix preview is never an integrity assertion.
    /// Observing an unexpected EOF invalidates capture. An intentional early
    /// stop need not read to EOF and does not prove the entire input is valid.
    pub fn finish_preview(self, current_revision: u64) -> Result<Delivery, CaptureError> {
        self.into_tap()?
            .stop_preview(current_revision)
            .map_err(CaptureError::Observer)
    }

    /// Release views from a [`crate::Goal::Check`] plan only after the host's
    /// existing verification of this exact stream has passed.
    ///
    /// Reading the declared extent, or reaching EOF, is *not* verification.
    /// If the decoder verifies its trailer only on an EOF read, complete that
    /// read as part of the primary job before passing [`Verdict::Passed`].
    /// This method never reads, probes the trailer, or calculates a checksum.
    /// Unchecked or failed verdicts, changes of revision, read errors and
    /// mismatches with the planned extent all withhold the entire delivery.
    /// On cancellation, drop this adapter.
    pub fn finish_checked(
        self,
        current_revision: u64,
        verdict: Verdict,
    ) -> Result<Delivery, CaptureError> {
        let tap = self.into_tap()?;
        if verdict != Verdict::Passed {
            return Err(CaptureError::Observer(Error::Integrity));
        }
        tap.finish(current_revision, verdict)
            .map_err(CaptureError::Observer)
    }

    fn into_tap(self) -> Result<Tap, CaptureError> {
        if let Some(error) = self.failure {
            return Err(error);
        }
        self.capture.ok_or(CaptureError::Observer(Error::Aborted))
    }

    fn invalidate(&mut self, error: CaptureError) {
        self.capture = None;
        if self.failure.is_none() {
            self.failure = Some(error);
        }
    }

    fn observe(&mut self, bytes: &[u8]) {
        let Some(next) = self.position.checked_add(bytes.len() as u64) else {
            self.invalidate(CaptureError::LengthOverflow);
            return;
        };
        if let Some(tap) = &mut self.capture
            && let Err(error) = tap.push(self.revision, self.position, bytes)
        {
            self.invalidate(CaptureError::Observer(error));
        }
        self.position = next;
    }

    fn check_count(&mut self, read: usize, capacity: usize) -> bool {
        if read > capacity {
            self.invalidate(CaptureError::InvalidReadCount);
            false
        } else if read == 0 {
            if capacity != 0 && self.position < self.expected_prefix {
                self.invalidate(CaptureError::UnexpectedEof);
            }
            false
        } else {
            true
        }
    }
}

impl<R: Read> Read for CaptureReader<R> {
    fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
        // Exactly one delegated call; do not resize, retry, seek, or prefetch.
        let read = match self.reader.read(buffer) {
            Ok(read) => read,
            Err(error) => {
                self.invalidate(CaptureError::ReadFailed);
                return Err(error);
            }
        };
        if self.check_count(read, buffer.len()) {
            self.observe(&buffer[..read]);
        }
        Ok(read)
    }

    fn read_vectored(&mut self, buffers: &mut [IoSliceMut<'_>]) -> io::Result<usize> {
        let read = match self.reader.read_vectored(buffers) {
            Ok(read) => read,
            Err(error) => {
                self.invalidate(CaptureError::ReadFailed);
                return Err(error);
            }
        };
        let capacity = buffers
            .iter()
            .fold(0usize, |total, buffer| total.saturating_add(buffer.len()));
        if self.check_count(read, capacity) {
            let mut remaining = read;
            for buffer in buffers {
                let len = remaining.min(buffer.len());
                if len > 0 {
                    self.observe(&buffer[..len]);
                    remaining -= len;
                }
                if remaining == 0 {
                    break;
                }
            }
        }
        Ok(read)
    }
}

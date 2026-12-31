//! Opt-in preview adapter for an existing, host-authorized pull-based decode loop.
//!
//! The host owns the reader, policy, source revision, and successful-stop
//! decision. No archive paths or additional reader calls are introduced.

use crate::{Delivery, Error, Plan, Tap};
use std::fmt;
use std::io::{self, Read};

/// Failure of optional capture never changes the primary reader's result.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CaptureError {
    /// Spanvisor refused or invalidated capture.
    Observer(Error),
    /// The underlying reader returned an error.
    ReadFailed,
    /// The reader reached EOF before the declared primary prefix.
    UnexpectedEof,
    /// The observed byte count exceeded the coordinate representation.
    LengthOverflow,
    /// The underlying reader violated its contract by reporting more bytes
    /// than fit in the supplied buffer.
    InvalidReadCount,
}

impl fmt::Display for CaptureError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "Spanvisor preview capture: {self:?}")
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
/// This adapter is for successful, unchecked prefix previews only. It has no
/// reader of its own: every call is delegated to the host-supplied reader
/// exactly once. Capture failure never alters the primary read result.
/// The trusted host must retain its existing source, cancellation and archive
/// safety checks and call [Self::finish_preview] only on a confirmed success.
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
        let (capture, failure) = match plan.begin() {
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
    /// A truncated reader cannot produce any delivery.
    pub fn finish_preview(self, current_revision: u64) -> Result<Delivery, CaptureError> {
        if let Some(error) = self.failure {
            return Err(error);
        }
        self.capture
            .ok_or(CaptureError::Observer(Error::Aborted))?
            .stop_preview(current_revision)
            .map_err(CaptureError::Observer)
    }

    fn invalidate(&mut self, error: CaptureError) {
        self.capture = None;
        if self.failure.is_none() {
            self.failure = Some(error);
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
        if read == 0 {
            if !buffer.is_empty() && self.position < self.expected_prefix {
                self.invalidate(CaptureError::UnexpectedEof);
            }
            return Ok(read);
        }
        if read > buffer.len() {
            // Preserve the original return value, even for a broken Read
            // implementation. Do not slice using an invalid count.
            self.invalidate(CaptureError::InvalidReadCount);
            return Ok(read);
        }
        let Some(next) = self.position.checked_add(read as u64) else {
            self.invalidate(CaptureError::LengthOverflow);
            return Ok(read);
        };
        if let Some(tap) = &mut self.capture
            && let Err(error) = tap.push(self.revision, self.position, &buffer[..read])
        {
            self.invalidate(CaptureError::Observer(error));
        }
        self.position = next;
        Ok(read)
    }
}

//! Passive, bounded views over a host-owned decode pass.
//!
//! A pass covers one contiguous decoded prefix of an independent stream.
//! The owner fixes that prefix **before** registering any consumers. There
//! is intentionally no source-opening capability or archive path in the
//! capture API. The optional [`CaptureReader`] adapter observes only reads
//! that the host already requested.
//!
//! ```
//! use spanvisor::{Plan, Goal, Need, Limits, Verdict};
//! # fn main() -> Result<(), spanvisor::Error> {
//! let mut plan = Plan::new(7, 12, Goal::Prefix(8), Limits::default())?;
//! plan.member(23, 4..12)?; // the first four stream bytes are not this member
//! let permit = plan.grant(23, 0..4, Need::Preview)?;
//! let ticket = plan.request(&[permit.window(1..3)?])?;
//! let mut tap = plan.begin()?;
//! tap.push(7, 0, b"----AB")?;
//! tap.push(7, 6, b"CD")?;
//! let out = tap.finish(7, Verdict::Unchecked)?;
//! assert_eq!(out.open(ticket)?[0], b"BC");
//! # Ok(()) }
//! ```
//!
//! The trusted owner supplies the source revision, member map, policy and
//! integrity verdict. Checksums do not authenticate an archive. Treat every
//! slice as untrusted input, even after a successful integrity check.
//! Once the pass is settled, the host may process independent tickets with
//! [Delivery::process_parallel] or [Delivery::process_parallel_indexed]
//! without issuing any new source read.
//!
//! # Guides
//! See [Getting started](guides::usage), [parallel processing](guides::parallel) and
//! [shared budgets and checked passes](guides::checked) for runnable examples.
#![forbid(unsafe_code)]
#![deny(missing_docs)]

use std::ops::Range;
use std::sync::Arc;

mod budget;
mod parallel;
mod plan;
mod reader;
mod tap;
pub use budget::{BudgetedBeginError, CaptureBudget};
pub use parallel::{ParallelError, ParallelJobError, ParallelLimits};
pub use plan::Plan;
pub use reader::{CaptureError, CaptureReader};
pub use tap::{Delivery, Tap};

/// Scope fixed by the primary job. All positions refer to decoded bytes.
#[derive(Debug, Copy, Clone, Eq, PartialEq)]
pub enum Goal {
    /// Stop at this exclusive offset. No integrity result is promised.
    Prefix(u64),
    /// Consume the entire stream and require a successful host check.
    Check,
}

/// Minimum integrity policy attached to a grant.
#[derive(Debug, Copy, Clone, Eq, PartialEq)]
pub enum Need {
    /// Internal preview. The host accepts data without a final check.
    Preview,
    /// Defer unless the primary job already includes a full check.
    Checked,
}

/// Supplied by the trusted host after the primary operation.
#[derive(Debug, Copy, Clone, Eq, PartialEq)]
pub enum Verdict {
    /// No end-to-end integrity read was completed.
    Unchecked,
    /// Integrity check over this entire stream passed.
    Passed,
    /// Discard every view, including previews.
    Failed,
}

/// Per-pass caps supplied by the trusted host. Counts exclude the host's
/// buffers, decoder, metadata, and any copies made by recipients.
#[derive(Debug, Copy, Clone, Eq, PartialEq)]
pub struct Limits {
    /// Maximum decoded prefix size, including all gaps.
    pub decoded: u64,
    /// Maximum bytes kept by the union of all windows.
    pub retained: usize,
    /// Total bytes authorized for delivery, counting overlaps repeatedly.
    pub disclosed: usize,
    /// Maximum count of admitted windows across all tickets.
    pub windows: usize,
    /// Maximum count of source extents registered by the owner.
    pub members: usize,
}

impl Default for Limits {
    fn default() -> Self {
        Self {
            decoded: 64 << 20,
            retained: 256 << 10,
            disclosed: 512 << 10,
            windows: 256,
            members: 4096,
        }
    }
}

/// Planned or successfully completed work. No content or paths.
#[derive(Debug, Default, Copy, Clone, Eq, PartialEq)]
pub struct Cost {
    /// Bytes the primary job feeds, including all uncaptured gaps.
    pub decoded: u64,
    /// Unique captured bytes.
    pub retained: usize,
    /// Bytes covered by all tickets, even dropped tickets.
    pub disclosed: usize,
    /// Number of authorized windows before coalescing.
    pub windows: usize,
    /// Number of planned contiguous regions after coalescing.
    pub regions: usize,
}

/// Reasons an operation could not proceed. An admission error never changes
/// the plan. A push error permanently invalidates the tap.
#[derive(Debug, Clone, Copy, Eq, PartialEq)]
pub enum Error {
    /// Empty, reversed, out-of-stream or out-of-member range.
    Range,
    /// Duplicate member ID or overlapping source extents.
    Ambiguous,
    /// No such member in this pass.
    UnknownMember,
    /// The consumer exceeded its member-relative grant.
    Denied,
    /// Ticket or window belongs to another plan.
    Foreign,
    /// Additional decoded bytes that the primary job did not request.
    WouldExtend {
        /// Exclusive requested end minus primary end.
        by: u64,
    },
    /// Normal early stop of the primary preview left a ticket incomplete.
    NotReached,
    /// A checked view cannot turn a preview job into a full check.
    WouldCheck,
    /// A configured cap was reached.
    Limit(Budget),
    /// Failed to reserve the capture buffer.
    Allocation,
    /// The host reported a changed source revision.
    Stale,
    /// Missing, replayed, out-of-order, or excess decoded bytes.
    Sequence,
    /// Missing or failed integrity check, or invalid prefix verdict.
    Integrity,
    /// An earlier push failed.
    Aborted,
}

/// Budget that refused a job or request.
#[derive(Debug, Clone, Copy, Eq, PartialEq)]
pub enum Budget {
    /// Full primary prefix.
    Decoded,
    /// Distinct captured bytes.
    Retained,
    /// Sum of windows, including repeats.
    Disclosed,
    /// Number of windows.
    Windows,
    /// Number of registered members.
    Members,
}

impl std::fmt::Display for Error {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Spanvisor {self:?}")
    }
}
impl std::error::Error for Error {}

// Pointer identity remains unique while an outstanding capability exists.
type Session = Arc<()>;

/// A host-issued capability for one interval of one member in one pass.
/// Keep the plan at the trusted side of an IPC boundary.
pub struct Grant {
    session: Session,
    base: u64,
    allowed: Range<u64>,
    need: Need,
}

impl Grant {
    /// Request a subset using member-relative, half-open coordinates.
    pub fn window(&self, range: Range<u64>) -> Result<Window, Error> {
        if range.is_empty() {
            return Err(Error::Range);
        }
        if range.start < self.allowed.start || range.end > self.allowed.end {
            return Err(Error::Denied);
        }
        // Both endpoints were bounded by the mapped extent on grant.
        Ok(Window {
            session: self.session.clone(),
            span: self.base + range.start..self.base + range.end,
            need: self.need,
        })
    }
}

/// A validated part of a request. Only grants can construct one.
pub struct Window {
    session: Session,
    span: Range<u64>,
    need: Need,
}

/// A non-cloneable, pass-local right to redeem an ordered group of windows.
/// Dropping it cancels delivery. It does not refund the reservation.
#[must_use = "keep this ticket to open its windows after the pass"]
pub struct Ticket {
    session: Session,
    spans: Vec<Range<u64>>,
}

/// Extended, executable Rustdoc guides.
pub mod guides {
    #[doc = include_str!("../docs/parallel.md")]
    pub mod parallel {}
    #[doc = include_str!("../docs/checked.md")]
    pub mod checked {}
    #[doc = include_str!("../docs/usage.md")]
    pub mod usage {}
}

//! Aggregate accounting for passive payload retained by concurrent captures.

use crate::Error;
use std::fmt;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

#[derive(Debug)]
struct Ledger {
    capacity: usize,
    reserved: AtomicUsize,
}

/// A host-owned limit shared by all captures that opt into this handle.
///
/// Create one budget at the boundary you want to protect (such as a host's
/// worker pool), then borrow it or clone the handle for each worker. Admission
/// charges the union of a plan's windows **before** allocation. It never waits
/// for capacity, starts a decoder, or invokes a callback. On refusal the host
/// can proceed with its primary operation without capturing optional views.
///
/// The charge stays with the backing buffer from [`Tap`](crate::Tap) through
/// [`Delivery`](crate::Delivery), even after an early successful preview stop.
/// It bounds planned capture payload, not process RSS: allocator rounding,
/// metadata, decoder buffers and consumer copies are outside this budget.
/// Independent handles constructed with `new` do not share a limit.
///
/// ```
/// use spanvisor::{CaptureBudget, Goal, Limits, Need, Plan};
/// # fn main() -> Result<(), Box<dyn std::error::Error>> {
/// let pool = CaptureBudget::new(8);
/// let mut plan = Plan::new(1, 16, Goal::Prefix(8), Limits::default())?;
/// plan.member(0, 0..16)?;
/// let grant = plan.grant(0, 0..8, Need::Preview)?;
/// let ticket = plan.request(&[grant.window(0..8)?])?;
/// let tap = plan.begin_with_budget(&pool)?;
/// assert_eq!(pool.reserved(), 8);
/// drop(tap); // Abandon optional capture; the host retains its decoder.
/// assert_eq!(pool.reserved(), 0);
/// # Ok(()) }
/// ```
#[derive(Clone, Debug)]
pub struct CaptureBudget(Arc<Ledger>);

impl CaptureBudget {
    /// Set the maximum sum of reserved payload bytes across this handle's clones.
    pub fn new(capacity: usize) -> Self {
        Self(Arc::new(Ledger {
            capacity,
            reserved: AtomicUsize::new(0),
        }))
    }

    /// Immutable maximum, in bytes.
    pub fn capacity(&self) -> usize {
        self.0.capacity
    }

    /// Snapshot of currently reserved bytes, not an admission guarantee.
    pub fn reserved(&self) -> usize {
        self.0.reserved.load(Ordering::Relaxed)
    }

    pub(crate) fn reserve(&self, bytes: usize) -> Result<Reservation, BudgetedBeginError> {
        // The counter governs only a quantity; no payload data is published
        // through it. One indivisible conditional increment prevents overbooking.
        let mut used = self.reserved();
        loop {
            let next = used
                .checked_add(bytes)
                .filter(|&sum| sum <= self.capacity())
                .ok_or(BudgetedBeginError::Capacity {
                    requested: bytes,
                    capacity: self.capacity(),
                })?;
            match self.0.reserved.compare_exchange_weak(
                used,
                next,
                Ordering::Relaxed,
                Ordering::Relaxed,
            ) {
                Ok(_) => break,
                Err(actual) => used = actual,
            }
        }
        Ok(Reservation {
            budget: self.clone(),
            bytes,
        })
    }
}

/// Admission failed before any input was read.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum BudgetedBeginError {
    /// Not enough free capacity for the complete capture reservation.
    Capacity {
        /// Unique payload bytes required by this plan (not the shortfall).
        requested: usize,
        /// Immutable total shared limit; not the amount currently free.
        capacity: usize,
    },
    /// The plan could not start even after it was admitted.
    Capture(Error),
}

impl fmt::Display for BudgetedBeginError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Capacity {
                requested,
                capacity,
            } => write!(
                f,
                "cannot reserve {requested} capture bytes within the shared limit of {capacity} bytes"
            ),
            Self::Capture(err) => err.fmt(f),
        }
    }
}

impl std::error::Error for BudgetedBeginError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Capture(err) => Some(err),
            Self::Capacity { .. } => None,
        }
    }
}

pub(crate) struct Reservation {
    budget: CaptureBudget,
    bytes: usize,
}

impl Drop for Reservation {
    fn drop(&mut self) {
        let prev = self
            .budget
            .0
            .reserved
            .fetch_sub(self.bytes, Ordering::Relaxed);
        debug_assert!(prev >= self.bytes);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn counter_never_wraps_at_maximum_capacity() {
        let budget = CaptureBudget::new(usize::MAX);
        let full = budget.reserve(usize::MAX).unwrap();
        assert!(budget.reserve(1).is_err());
        let empty = budget.reserve(0).unwrap();
        assert_eq!(budget.reserved(), usize::MAX);
        drop(full);
        drop(empty);
        assert_eq!(budget.reserved(), 0);
    }
}

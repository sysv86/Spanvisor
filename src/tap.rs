use super::budget::Reservation;
use super::{Cost, Error, Goal, Session, Ticket, Verdict};
use std::ops::Range;
use std::sync::Arc;

struct Region {
    span: Range<u64>,
    offset: usize,
}

/// Push-only receiver of the primary job's existing decoded chunks.
/// Drop the tap to abandon the pass. Incomplete tickets never yield data.
pub struct Tap {
    session: Session,
    revision: u64,
    goal: Goal,
    cost: Cost,
    regions: Vec<Region>,
    cursor: usize,
    position: u64,
    bytes: Vec<u8>,
    aborted: bool,
    // Drop after the capture buffer.
    reservation: Option<Reservation>,
}

impl Tap {
    pub(crate) fn new(
        session: Session,
        revision: u64,
        goal: Goal,
        cost: Cost,
        spans: Vec<Range<u64>>,
        reservation: Option<Reservation>,
    ) -> Result<Self, Error> {
        let mut bytes = Vec::new();
        bytes
            .try_reserve_exact(cost.retained)
            .map_err(|_| Error::Allocation)?;
        let mut offset = 0usize;
        let mut regions = Vec::new();
        regions
            .try_reserve_exact(spans.len())
            .map_err(|_| Error::Allocation)?;
        for span in spans {
            let len = usize::try_from(span.end - span.start).map_err(|_| Error::Allocation)?;
            regions.push(Region { span, offset });
            offset = offset.checked_add(len).ok_or(Error::Allocation)?;
        }
        debug_assert_eq!(offset, cost.retained);
        Ok(Self {
            session,
            revision,
            goal,
            cost,
            regions,
            cursor: 0,
            position: 0,
            bytes,
            aborted: false,
            reservation,
        })
    }

    /// Observe a contiguous chunk starting at the given absolute decoded
    /// offset. This does no I/O and never calls consumer code.
    pub fn push(&mut self, revision: u64, offset: u64, chunk: &[u8]) -> Result<(), Error> {
        if self.aborted {
            return Err(Error::Aborted);
        }
        if revision != self.revision {
            self.aborted = true;
            return Err(Error::Stale);
        }
        if offset != self.position || chunk.len() as u64 > self.cost.decoded - self.position {
            self.aborted = true;
            return Err(Error::Sequence);
        }
        let end = offset + chunk.len() as u64;
        while let Some(region) = self.regions.get(self.cursor) {
            if region.span.start >= end {
                break;
            }
            let lo = region.span.start.max(offset) - offset;
            let hi = region.span.end.min(end) - offset;
            self.bytes
                .extend_from_slice(&chunk[lo as usize..hi as usize]);
            if region.span.end > end {
                break;
            }
            self.cursor += 1;
        }
        self.position = end;
        Ok(())
    }

    /// Explicitly settle a successful preview that stopped early, for
    /// example when a search found its first match. Unreached tickets
    /// return [Error::NotReached] as a whole. Never use on cancellation,
    /// a decoder error or a truncated input. Drop the tap in those cases.
    pub fn stop_preview(mut self, revision: u64) -> Result<Delivery, Error> {
        if self.goal == Goal::Check {
            return Err(Error::Integrity);
        }
        self.cost.decoded = self.position;
        self.cost.retained = self.bytes.len();
        self.finish(revision, Verdict::Unchecked)
    }

    /// Release all authorized windows together or discard them together.
    /// For a prefix, pass only [Verdict::Unchecked]. A successful full
    /// check is accepted only under [Goal::Check].
    pub fn finish(self, revision: u64, verdict: Verdict) -> Result<Delivery, Error> {
        if self.aborted {
            return Err(Error::Aborted);
        }
        if revision != self.revision {
            return Err(Error::Stale);
        }
        if self.position != self.cost.decoded || self.bytes.len() != self.cost.retained {
            return Err(Error::Sequence);
        }
        if !matches!(
            (self.goal, verdict),
            (Goal::Prefix(_), Verdict::Unchecked) | (Goal::Check, Verdict::Passed)
        ) {
            return Err(Error::Integrity);
        }
        Ok(Delivery {
            session: self.session,
            cost: self.cost,
            verdict,
            regions: self.regions,
            bytes: self.bytes,
            _reservation: self.reservation,
        })
    }
}

/// Completed capture. The merged backing buffer stays private.
pub struct Delivery {
    session: Session,
    cost: Cost,
    verdict: Verdict,
    regions: Vec<Region>,
    bytes: Vec<u8>,
    // Early previews keep the original allocation, so keep the full reservation.
    _reservation: Option<Reservation>,
}

impl Delivery {
    /// Final accounting, including reservations for any unredeemed tickets.
    pub fn cost(&self) -> Cost {
        self.cost
    }

    /// The integrity result attested by the host.
    pub fn verdict(&self) -> Verdict {
        self.verdict
    }

    /// Consume one ticket and return exactly its slices, in request order.
    /// Each view borrows the delivery. Use an explicit copy of only this
    /// slice when crossing an IPC or JavaScript boundary.
    pub fn open(&self, ticket: Ticket) -> Result<Vec<&[u8]>, Error> {
        if !Arc::ptr_eq(&ticket.session, &self.session) {
            return Err(Error::Foreign);
        }
        if ticket.spans.iter().any(|span| span.end > self.cost.decoded) {
            return Err(Error::NotReached);
        }
        let mut slices = Vec::new();
        slices
            .try_reserve_exact(ticket.spans.len())
            .map_err(|_| Error::Allocation)?;
        for span in ticket.spans {
            let index = self.regions.partition_point(|r| r.span.end <= span.start);
            let region = self.regions.get(index).ok_or(Error::Sequence)?;
            if span.start < region.span.start || span.end > region.span.end {
                return Err(Error::Sequence);
            }
            let lo = region.offset + (span.start - region.span.start) as usize;
            let hi = region.offset + (span.end - region.span.start) as usize;
            slices.push(self.bytes.get(lo..hi).ok_or(Error::Sequence)?);
        }
        Ok(slices)
    }
}

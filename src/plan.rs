use super::{Budget, Cost, Error, Goal, Grant, Limits, Need, Session, Tap, Ticket, Window};
use super::{BudgetedBeginError, CaptureBudget};
use std::collections::BTreeMap;
use std::ops::Range;
use std::sync::Arc;

/// Host-owned immutable decode goal with a mutable set of passive requests.
pub struct Plan {
    session: Session,
    revision: u64,
    size: u64,
    goal: Goal,
    limits: Limits,
    members: BTreeMap<u64, Range<u64>>,
    extents: BTreeMap<u64, u64>,
    regions: Vec<Range<u64>>,
    cost: Cost,
}

impl Plan {
    /// Fix an opaque source generation and one stream's decoded length.
    /// A prefix may be much shorter than the stream. Zero is allowed.
    pub fn new(revision: u64, size: u64, goal: Goal, limits: Limits) -> Result<Self, Error> {
        let end = match goal {
            Goal::Prefix(end) if end > size => return Err(Error::Range),
            Goal::Prefix(end) => end,
            Goal::Check => size,
        };
        if end > limits.decoded {
            return Err(Error::Limit(Budget::Decoded));
        }
        Ok(Self {
            session: Arc::new(()),
            revision,
            size,
            goal,
            limits,
            members: BTreeMap::new(),
            extents: BTreeMap::new(),
            regions: Vec::new(),
            cost: Cost {
                decoded: end,
                ..Cost::default()
            },
        })
    }

    /// Register a nonempty regular member by ordinal and absolute decoded
    /// extent. Only members to be granted need to be registered. The host
    /// must validate the archive index, including all omitted members.
    pub fn member(&mut self, ordinal: u64, span: Range<u64>) -> Result<(), Error> {
        if span.is_empty() || span.end > self.size {
            return Err(Error::Range);
        }
        if self.members.contains_key(&ordinal)
            || self
                .extents
                .range(..span.end)
                .next_back()
                .is_some_and(|(_, &end)| end > span.start)
        {
            return Err(Error::Ambiguous);
        }
        if self.members.len() >= self.limits.members {
            return Err(Error::Limit(Budget::Members));
        }
        self.extents.insert(span.start, span.end);
        self.members.insert(ordinal, span);
        Ok(())
    }

    /// Issue a bearer grant. The range is relative to the member.
    pub fn grant(&self, ordinal: u64, allowed: Range<u64>, need: Need) -> Result<Grant, Error> {
        let span = self.members.get(&ordinal).ok_or(Error::UnknownMember)?;
        if allowed.is_empty() || allowed.end > span.end - span.start {
            return Err(Error::Range);
        }
        Ok(Grant {
            session: self.session.clone(),
            base: span.start,
            allowed,
            need,
        })
    }

    /// Admit all supplied windows or none. The decoded prefix never changes.
    /// Callers should keep the primary operation running on refusal.
    pub fn request(&mut self, windows: &[Window]) -> Result<Ticket, Error> {
        if windows.is_empty() {
            return Err(Error::Range);
        }
        let mut next = self.cost;
        if windows.len() > self.limits.windows - next.windows {
            return Err(Error::Limit(Budget::Windows));
        }
        next.windows += windows.len();
        let mut furthest = 0;
        for w in windows {
            if !Arc::ptr_eq(&w.session, &self.session) {
                return Err(Error::Foreign);
            }
            if w.need == Need::Checked && self.goal != Goal::Check {
                return Err(Error::WouldCheck);
            }
            furthest = furthest.max(w.span.end);
        }
        if furthest > next.decoded {
            return Err(Error::WouldExtend {
                by: furthest - next.decoded,
            });
        }
        for w in windows {
            let len = usize::try_from(w.span.end - w.span.start)
                .map_err(|_| Error::Limit(Budget::Disclosed))?;
            if len > self.limits.disclosed - next.disclosed {
                return Err(Error::Limit(Budget::Disclosed));
            }
            next.disclosed += len;
        }
        // Keep the original order in the ticket. Only private storage is merged.
        let mut spans = Vec::new();
        spans
            .try_reserve_exact(windows.len())
            .map_err(|_| Error::Allocation)?;
        spans.extend(windows.iter().map(|w| w.span.clone()));
        let mut regions = Vec::new();
        let capacity = self
            .regions
            .len()
            .checked_add(spans.len())
            .ok_or(Error::Allocation)?;
        regions
            .try_reserve_exact(capacity)
            .map_err(|_| Error::Allocation)?;
        regions.extend_from_slice(&self.regions);
        regions.extend_from_slice(&spans);
        regions.sort_unstable_by_key(|s| s.start);
        regions.dedup_by(|later, earlier| {
            if later.start <= earlier.end {
                earlier.end = earlier.end.max(later.end);
                true
            } else {
                false
            }
        });
        next.regions = regions.len();
        // The union is bounded by the checked sum of disclosed bytes.
        next.retained = regions.iter().map(|r| (r.end - r.start) as usize).sum();
        if next.retained > self.limits.retained {
            return Err(Error::Limit(Budget::Retained));
        }
        self.regions = regions;
        self.cost = next;
        Ok(Ticket {
            session: self.session.clone(),
            spans,
        })
    }

    /// Read the current plan without starting a decoder.
    pub fn cost(&self) -> Cost {
        self.cost
    }

    /// Freeze admissions, discard the directory and allocate capture storage.
    pub fn begin(self) -> Result<Tap, Error> {
        self.start(None)
    }

    /// Reserve this plan's unique captured bytes against a shared host limit
    /// before allocating the payload. A refusal performs no source I/O.
    /// The reservation is released when the tap or resulting delivery is dropped.
    pub fn begin_with_budget(self, budget: &CaptureBudget) -> Result<Tap, BudgetedBeginError> {
        let reservation = budget.reserve(self.cost.retained)?;
        self.start(Some(reservation))
            .map_err(BudgetedBeginError::Capture)
    }

    fn start(self, reservation: Option<crate::budget::Reservation>) -> Result<Tap, Error> {
        Tap::new(
            self.session,
            self.revision,
            self.goal,
            self.cost,
            self.regions,
            reservation,
        )
    }
}

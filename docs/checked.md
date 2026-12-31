# Shared budgets and verified passes

Use one `CaptureBudget` per host workload that needs an aggregate limit. Each
opted-in plan reserves its union of payload windows before allocation. The
reservation moves from `Tap` to `Delivery` and remains charged until the last
owner drops that buffer; an early preview does not retroactively release its
unused allocation. This is accounting for capture payload, not process memory.

A checked pass is distinct from a preview. The host's original verification
loop remains the authority. In this small example the host already knows the
expected bytes and verifies equality; a real archive decoder would perform
its existing integrity verification, including any required trailer handling.

```rust
use spanvisor::{CaptureBudget, CaptureReader, Goal, Limits, Need, Plan, Verdict};
use std::io::{Cursor, Read};

# fn main() -> Result<(), Box<dyn std::error::Error>> {
let budget = CaptureBudget::new(8);
let mut plan = Plan::new(1, 8, Goal::Check, Limits::default())?;
plan.member(42, 0..8)?;
let permit = plan.grant(42, 2..6, Need::Checked)?;
let ticket = plan.request(&[permit.window(2..6)?])?;

let expected = b"abcdefgh";
let mut source = Cursor::new(expected);
let mut reader = CaptureReader::new_with_budget(&mut source, plan, 1, &budget);
let mut actual = [0; 8];
reader.read_exact(&mut actual)?; // The host's original full verification read.
let verdict = if &actual == expected { Verdict::Passed } else { Verdict::Failed };
let delivery = reader.finish_checked(1, verdict)?;
assert_eq!(delivery.open(ticket)?[0], b"cdef");
assert_eq!(budget.reserved(), 4);
drop(delivery);
assert_eq!(budget.reserved(), 0);
# Ok(())
# }
```

If optional admission fails, the wrapper preserves the primary reader's
original result. Its finishing call reports the observation failure; the host
may keep its original verified result. Do not retry a source to satisfy a
consumer. If the primary operation is cancelled or fails, drop the observer.

`Plan::begin_with_budget` exposes the detailed admission error for hosts that
prefer to handle shared quota before entering their read loop. For independent
workers, clone the same budget handle; creating another budget does not add
capacity to the first one. Consumer allocations, metadata, decoder buffers,
thread stacks and application caches must have their own host limits.

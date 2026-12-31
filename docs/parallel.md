# Parallel delivery

Capture is deliberately single-owner and sequential because primary decompression and offset validation establish a strict order. After settling a pass, independent consumers can process immutable borrowed slices using scoped worker threads. Work is scheduled across a bounded number of workers, not one thread per request. Parallel execution cannot increase the bytes read by the decoder.

`Delivery::process_parallel` accepts a `Vec<Ticket>`, a `ParallelLimits` configuration and a shared processing function. It returns per-ticket outcomes in original input order. Each invocation receives only the slices authorized by the associated ticket. A job that cannot be opened or whose processing function panics (with unwinding enabled) is reported as an individual error. Invalid batch limits or a failure to initialize the batch are outer errors. All supplied tickets are consumed even if the batch fails. `process_parallel_indexed` also passes the input ticket index to the callback, allowing the host to dispatch different operations. The default limits are four workers and 256 jobs; the hard ceilings are 64 workers and 65,536 jobs. User-provided callbacks must be thread-safe (`Sync`) and owned results must be sendable (`Send`). Scoped worker threads do not require consumers to leak their inputs or hold `'static` references.

```rust
use spanvisor::{Goal, Limits, Need, ParallelLimits, Plan, Verdict};

# fn main() -> Result<(), Box<dyn std::error::Error>> {
let mut plan = Plan::new(1, 8, Goal::Prefix(8), Limits::default())?;
plan.member(10, 0..8)?;
let grant = plan.grant(10, 0..8, Need::Preview)?;
let a = plan.request(&[grant.window(0..4)?])?;
let b = plan.request(&[grant.window(2..8)?])?;
let mut tap = plan.begin()?;
tap.push(1, 0, b"abcdefgh")?;
let delivery = tap.finish(1, Verdict::Unchecked)?;
let results = delivery.process_parallel(vec![a, b], ParallelLimits::default(), |windows| {
    windows.iter().map(|window| window.len()).sum::<usize>()
})?;
assert!(matches!(results[0], Ok(4)));
assert!(matches!(results[1], Ok(6)));
# Ok(())
# }
```

Parallel results are not included in the retained-byte budget: the caller supplies the processing function and owns its allocations. Use short CPU-bound functions, avoid external side effects, and decide application-wide concurrency separately. Thread support depends on the target; a browser WebAssembly build can use the sequential API or a single-worker batch without relying on native threads. A multi-worker batch returns `ParallelError::Unsupported` on WebAssembly.

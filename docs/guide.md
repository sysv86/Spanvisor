# Integration guide

## Lifecycle

1. The host identifies a decoded stream, assigns an opaque generation number and computes its maximum primary read extent. Offsets refer to the bytes after decompression, not archive offsets on disk.
2. Create a `Plan` with `Goal::Prefix(end)` or `Goal::Check`. A checked plan covers the entire declared stream. A prefix may be empty. Choose `Limits` for this operation; each counter is separate.
3. Register regular members as disjoint, non-empty absolute decoded extents using `Plan::member`. A standalone member can occupy a whole independent stream. The host must validate the actual archive index and omitted entries.
4. The trusted owner creates member-relative `Grant`s and derives `Window`s. `request` admits a bundle atomically; on error it leaves the plan unchanged. Retain each returned one-shot `Ticket`.
5. `begin` freezes admissions. Feed chunks from the primary operation to `Tap::push`, with the same generation and contiguous absolute offset beginning at zero. Do not perform reads on behalf of a refused or unfulfilled request.
6. `finish(revision, Verdict::Unchecked)` settles a complete prefix; `finish(revision, Verdict::Passed)` settles a complete checked pass only after the actual host check succeeds. A normal early preview stop can use `stop_preview`. Drop the tap on cancellation, a source or decoder error, a truncated stream, or authorization revocation.
7. `Delivery::open` consumes a ticket and returns borrowed views in its original order. For independent CPU-bound consumers, use the [parallel API](parallel.md). Do not expose the delivery object to an untrusted IPC peer or reuse a ticket from another operation.

## Accounting example

Windows `0..32` and `16..64` retain 64 bytes (the union), disclose 80 bytes (the sum) and consume two window admissions. The primary decoded budget is independent of these counts. A request that needs an additional byte beyond the fixed primary extent is denied with `WouldExtend`. A checked window in a prefix plan is denied with `WouldCheck`. `Cost` is not a measurement of process RSS, CPU time or bytes read from disk.

## Preview and check

A checked grant is not evidence of an authentication mechanism: the application must verify the correct bytes through its own archive decoder/integrity policy. Failed checks prevent delivery, including previews. A successful normal early stop can deliver reached preview bundles, but a single unreached window denies the whole ticket. Treat refused optional requests as deferred; the primary operation does not need to fail because a consumer wants more data.

## Existing reader loops

For a host-owned `std::io::Read` loop, `CaptureReader` wraps the existing reader and plan. For scalar and vectored reads, the wrapper observes the bytes already returned by the underlying reader; it does not open a file, prefetch, resize the read window, retry or require additional underlying calls. Capture failure does not change the primary reader's result. Other standard `Read` helpers use the trait defaults, not specialized implementations of the wrapped reader. The host still decides when to read, stop, or drop the adapter.

The adapter supports both prefix previews and host-verified full passes. Call `finish_preview` only after a valid successful primary stop; call `finish_checked` only for an exact `Goal::Check` pass with the existing host verification outcome. The result requires the same source revision; a read error or unexpected EOF invalidates optional capture. See [shared budgets and checked passes](checked.md).

## Interoperability

The `integration/` directory in the source repository contains the KArchiver scanner adapter and test harness. It consumes the production scanner's own chunks and preserves the scanner's read/stop decisions. The host still owns all archive selection, credentials, path resolution and access permissions; integration neither grants new access nor changes Android storage policy. The standalone crate excludes application-specific integration and sample archives.

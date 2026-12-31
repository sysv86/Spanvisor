# Spanvisor

A Rust library for bounded, passive sharing of byte ranges from an existing decoded stream.

The host fixes its read goal and authorizes requests before decoding. Spanvisor captures only the union of requested ranges, never asks a source to read more, and delivers each consumer only its authorized windows. Consumers process completed views concurrently without re-decoding or copying the underlying byte buffers. A shared payload budget bounds opted-in captures across concurrent passes; `CaptureReader` integrates preview and full verification loops.

**0.2.0-beta.1** · Apache-2.0 · Rust 1.88+ (developed on 1.101) · Edition 2024 · Standard library only · No unsafe code.

## Use

```toml
[dependencies]
spanvisor = "=0.2.0-beta.1"
```

For an unpublished checkout, replace the version dependency with a local path. Example:

```rust
use spanvisor::{Error, Goal, Limits, Need, Plan, Verdict};

fn main() -> Result<(), Error> {
    let mut plan = Plan::new(7, 12, Goal::Prefix(8), Limits::default())?;
    plan.member(23, 4..12)?;
    let permit = plan.grant(23, 0..4, Need::Preview)?;
    let ticket = plan.request(&[permit.window(1..3)?])?;

    let mut tap = plan.begin()?;
    tap.push(7, 0, b"----AB")?;
    tap.push(7, 6, b"CD")?;
    let delivery = tap.finish(7, Verdict::Unchecked)?;
    assert_eq!(delivery.open(ticket)?[0], b"BC");
    Ok(())
}
```

See the [guide](docs/guide.md), [API documentation](https://docs.rs/spanvisor), [security model](docs/security.md), [parallel processing](docs/parallel.md), [shared budgets and checked passes](docs/checked.md), [wiki](wiki/Home.md), [release policy](docs/releases.md), and [validation](docs/validation.md). The `.crate` is the library, not an archive decoder, Android bridge, or standalone application.

## Develop

```sh
cargo test --locked --offline
cargo run --example pass --locked --offline
cargo run --example parallel --locked --offline
cargo doc --no-deps --offline
```

Core checks work without network access once the toolchain is installed. Optional lab examples demonstrate concurrent format, image dimension, text encoding, and integrity-protected range probes. They have separate dependencies and are not part of the published crate. See [CONTRIBUTING.md](CONTRIBUTING.md) for full checks and interoperability testing.

The host owns the source, validated member map, authorization and integrity check. The library cannot authenticate the source or replace archive extraction security. This beta does not promise a stable API or production performance on any specific device.

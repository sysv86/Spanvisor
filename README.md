# Spanvisor

[![crates.io](https://img.shields.io/crates/v/spanvisor)](https://crates.io/crates/spanvisor) [![docs.rs](https://img.shields.io/docsrs/spanvisor)](https://docs.rs/spanvisor) [![CI](https://github.com/sysv86/Spanvisor/actions/workflows/check.yml/badge.svg)](https://github.com/sysv86/Spanvisor/actions/workflows/check.yml)

Bounded, passive sharing of byte ranges from an existing decoded stream. Useful for archive previews, search, metadata inspection, verification, and applications processing local or network-provided data.

Spanvisor captures only authorized windows from a host-defined primary read, without requesting additional decoder work. Completed views support bounded parallel processing; a shared budget limits capture payload across passes.

**0.2.0-beta.1** · Apache-2.0 · Rust 1.88+ (developed on 1.101) · Edition 2024 · No runtime dependencies or unsafe code.

## Install

```sh
cargo add spanvisor@=0.2.0-beta.1
```

```toml
[dependencies]
spanvisor = "=0.2.0-beta.1"
```

## Quick example

```rust
use spanvisor::{CaptureReader, Goal, Limits, Need, Plan};
use std::io::Read;

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let mut plan = Plan::new(1, 6, Goal::Prefix(6), Limits::default())?;
    plan.member(0, 0..6)?;
    let grant = plan.grant(0, 0..2, Need::Preview)?;
    let ticket = plan.request(&[grant.window(0..2)?])?;

    // Replace this input with the host's file or decoded response reader.
    let mut reader = CaptureReader::new(&b"abcdef"[..], plan, 1);
    let mut primary = [0; 6];
    reader.read_exact(&mut primary)?;
    let delivery = reader.finish_preview(1)?;
    assert_eq!(delivery.open(ticket)?[0], b"ab");
    Ok(())
}
```

## Run examples from source

```sh
git clone https://github.com/sysv86/Spanvisor.git
cd Spanvisor
cargo run --example pass
cargo run --example parallel
curl --fail --silent --show-error --max-time 15 https://example.com/ \
  | cargo run --example stream_preview -- 64
```

The stream example also accepts a local file through stdin. See [Getting started](https://github.com/sysv86/Spanvisor/blob/main/docs/usage.md) for real reader integration and network limitations.

## Documentation

- [API reference](https://docs.rs/spanvisor)
- [Integration guide](https://github.com/sysv86/Spanvisor/blob/main/docs/guide.md)
- [Parallel processing](https://github.com/sysv86/Spanvisor/blob/main/docs/parallel.md) · [Shared budgets and checked passes](https://github.com/sysv86/Spanvisor/blob/main/docs/checked.md)
- [Security model](https://github.com/sysv86/Spanvisor/blob/main/docs/security.md) · [Validation](https://github.com/sysv86/Spanvisor/blob/main/docs/validation.md)
- [Contributing](https://github.com/sysv86/Spanvisor/blob/main/CONTRIBUTING.md) · [Wiki](https://github.com/sysv86/Spanvisor/tree/main/wiki) · [Release policy](https://github.com/sysv86/Spanvisor/blob/main/docs/releases.md)

The host owns source access, member mapping, cancellation, decoding and integrity checks. Spanvisor is not a decoder, network client or process sandbox. This is a beta; production performance and a stable API are not promised.

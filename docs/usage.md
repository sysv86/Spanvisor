# Getting started

## Install from crates.io

Install this beta in any Rust application (Rust 1.88 or
newer):

```sh
cargo add spanvisor@=0.2.0-beta.1
```

Or add the following to your manifest:

```toml
[dependencies]
spanvisor = "=0.2.0-beta.1"
```

Cargo downloads the package normally. The library has no runtime dependencies,
network client or decoder. It observes the decoded bytes a host application is
already reading, whether the original source is a local file, HTTP response,
archive member or browser-provided stream. For a local checkout before publication,
use a path dependency instead.

## Observe a real input stream

A host first chooses a primary read extent and authorizes a smaller window. The
example below integrates with any synchronous `Read` implementation. For this
small example the logical stream is exactly the requested prefix, not the entire
underlying source. The host owns that decision and the source identity.

```rust
use spanvisor::{CaptureReader, Goal, Limits, Need, Plan};
use std::io::{self, Read};

fn capture_prefix<R: Read>(source: R, length: u64) -> Result<Vec<u8>, Box<dyn std::error::Error>> {
    if length == 0 { return Err("empty primary prefix".into()); }
    let mut plan = Plan::new(1, length, Goal::Prefix(length), Limits::default())?;
    plan.member(0, 0..length)?;
    let end = length.min(8);
    let grant = plan.grant(0, 0..end, Need::Preview)?;
    let ticket = plan.request(&[grant.window(0..end)?])?;
    let mut reader = CaptureReader::new(source.take(length), plan, 1);

    // The host's primary job reads the chosen prefix.
    let read = io::copy(&mut reader, &mut io::sink())?;
    if read != length { return Err(io::Error::from(io::ErrorKind::UnexpectedEof).into()); }
    let delivery = reader.finish_preview(1)?;
    Ok(delivery.open(ticket)?[0].to_vec())
}

# fn main() -> Result<(), Box<dyn std::error::Error>> {
assert_eq!(capture_prefix(&b"abcdefghijkl"[..], 12)?, b"abcdefgh");
# Ok(())
# }
```

The sink stands in for the host's existing processing. Do not introduce a read
merely to satisfy a ticket. This example copies only the authorized output when
returning it; in-process consumers may borrow directly from the delivery.

For a file already selected by the user, pass `std::fs::File::open(path)?` to
this function. For an HTTP client with a synchronous response body implementing
`Read`, pass that body. For compressed input, the host supplies the decoded
reader from its chosen archive library. Do not treat a successful preview as
verification of the entire response or archive.

## Run the source examples

Clone the published repository and run the examples with ordinary Cargo:

```sh
git clone https://github.com/sysv86/Spanvisor.git
cd Spanvisor
cargo run --example pass
cargo run --example parallel
```

The stream example reads a bounded prefix from standard input:

```sh
# An existing local file containing at least 64 bytes.
cargo run --example stream_preview -- 64 < sample.bin

# An ordinary HTTPS response, using curl as the host's input producer.
curl --fail --silent --show-error --max-time 15 https://example.com/ \
  | cargo run --example stream_preview -- 64
```

The network example demonstrates the actual reader interface, not an HTTP
implementation inside Spanvisor. The producer may buffer or fetch additional
wire bytes; Spanvisor never requests another decoder read. The example is an
unchecked prefix preview, not a complete content, TLS or archive verification.
For real applications retain the host's network authorization, cancellation,
source revision checks, byte caps, timeouts, and integrity policy. Asynchronous
hosts can feed already-read chunks using `Tap::push` without a synchronous
adapter. Browser WebAssembly uses the serial consumer path.

## Archive and parallel integration

- [Integration lifecycle](https://github.com/sysv86/Spanvisor/blob/main/docs/guide.md): member maps, grants and tickets.
- [Shared budgets and checked passes](https://github.com/sysv86/Spanvisor/blob/main/docs/checked.md): host-owned full verification
  and aggregate capture limits.
- [Parallel delivery](https://github.com/sysv86/Spanvisor/blob/main/docs/parallel.md): bounded processing of immutable views.
- [KArchiver interoperability](https://github.com/sysv86/Spanvisor/tree/main/integration):
  real scanner tests over Deflate ZIP and TAR.GZ in the source repository.
- [Security model](https://github.com/sysv86/Spanvisor/blob/main/docs/security.md): scope of the trust and resource guarantees.

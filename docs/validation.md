# Validation for 0.2.0-beta.1

The following checks were run on Linux on 2026-12-31 using Rust 1.101.0,
with the core independently tested on Rust 1.88.0. Re-run for each release.
The optional lab and KArchiver interoperability suite are not part of the
published library package.

| Check | Result |
| --- | --- |
| Core tests (14 contracts, 6 quota tests, 7 parallel, 15 reader) | 42 passed |
| Rustdoc examples | 7 passed |
| Deterministic differential range cases | 2,048, part of the contract tests |
| Lab: compressed fixtures, quota refusal, native/serial equivalence | 10 passed |
| Exact KArchiver Scanner + ZIP/TAR.GZ host suite | 28 passed (17 upstream, 11 integration cases) |
| Python release version policy tests | 5 passed |
| Local and HTTPS stream examples | primary 64 bytes, only 16 retained; short input refused |
| Minimum Rust 1.88.0 | core suite and Rustdoc passed |
| Formatting, Clippy and local Rustdoc | passed |
| Core on Android aarch64, Android x86_64, and wasm32 | cross-built |
| WASM fixture runtime | Node.js and offline Chromium 151.0.7922.34 at 360px and 1024px |
| GitHub workflows | Actionlint static validation passed |
| Cargo crate | packaged, checked against allowlist, tested in isolation; publish dry-run passed |

KArchiver revision: `ca4c3dae058e0b6696e16533ad5a37178a3ecdc8`.
The integration suite uses the scanner directly from that Git commit and does
not vend or modify its source. The compressed 128 KiB text fixture compares the
baseline, admitted capture and quota refusal: read-call transcripts, search
results and decoded/compressed positions match. Early search consumes 20
decoded bytes in all three modes with the test's short-read reader.

The shared quota test starts 12 workers racing for space for three captures;
exactly three are admitted, no capacity is exceeded, and every reservation is
released. Early previews retain the original reservation while the allocation
is still owned. The browser probe independently verifies the unavailable native
worker pool, single-worker dispatch, reached/unreached tickets and quota release.

## Decoder-boundary measurements

Run `cargo run --manifest-path lab/Cargo.toml --locked --example compare`.
The comparison deliberately uses independent cold reads versus sharing an
existing primary decode pass on a synthetic archive. Figures count decoded
bytes, not elapsed time, network bytes or physical disk I/O.

| Scenario | Decoded bytes |
| --- | ---: |
| Primary check | 22,528 |
| Primary check plus four independent cold reads | 66,400 |
| Primary check plus four passive requests | 22,528 |

The shared pass retains 333 unique payload bytes and authorizes 365 bytes
when overlaps are counted again. Results depend on formats, decoder buffering,
access patterns, consumer computation and existing cache policy. No device
throughput or process memory saving is claimed.

## Limits

GitHub-hosted runners on other operating systems, remote docs.rs, Android/JNI
application integration, and physical-device operation have not been exercised.
Cross-build and offline Chromium tests do not establish device compatibility,
production reliability or a particular throughput. The maintainer must review
these gates before release promotion. The beta is not a stable 1.0 API.

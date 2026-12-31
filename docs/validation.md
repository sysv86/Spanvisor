# Validation for 0.1.0-beta.1

The following checks were run on Linux with Rust 1.101.0 on 2026-12-31.
Re-run these checks for each release. The optional lab and KArchiver
interoperability suite are not part of the published library package.

| Check | Result |
| --- | --- |
| Core tests (14 contracts, 7 parallel, 9 reader) | 30 passed in debug and release |
| Rustdoc examples | 4 passed in debug and release |
| Deterministic differential range cases | 2,048, part of the contract tests |
| Lab: real compressed fixtures and native/serial equivalence | 8 passed in debug and release |
| Exact KArchiver Scanner + ZIP/TAR.GZ host tests | 28 passed (17 upstream tests, 11 interoperability cases) |
| Formatting, Clippy and local Rustdoc | passed |
| Core library on Android aarch64, Android x86_64, and wasm32 | cross-built |
| Lab WASM runtime | built and exercised in Node.js |
| GitHub workflow static validation | Actionlint passed |

KArchiver revision: `ca4c3dae058e0b6696e16533ad5a37178a3ecdc8`.
The integration suite uses the scanner directly from this Git commit and does
not vend or modify its source. The compressed 128 KiB text test compares the
baseline and observed read trace and decoded/compressed positions. The early
match consumes 20 decoded bytes in both paths with the test's short-read
reader. This is not an Android UI or device throughput benchmark.

## Decoder-boundary measurements

Run `cargo run --manifest-path lab/Cargo.toml --locked --example compare`.
This deliberately compares independent cold reads against sharing the same
existing primary decode pass on a small synthetic archive. The figures count
decoded bytes, not time, network bytes, or physical disk I/O.

| Scenario | Decoded bytes |
| --- | ---: |
| Primary check | 22,528 |
| Primary check plus four separate cold reads | 66,400 |
| Primary check plus four passive requests | 22,528 |

The shared pass retains 333 unique payload bytes and authorizes 365 bytes
when overlaps are counted again. Real-world gains depend on formats, decoder
buffering, access patterns, costs of consumer computation, and cache policy.
No specific speedup, RSS saving or device performance is claimed.

## Limits of validation

Hosted GitHub runners, the remote docs.rs builder, Android/JNI integration,
and physical-device operation have not been exercised. The WASM fixture was
executed in Node.js; browser UI validation was blocked by the unavailable
local Chromium executable. These are separate checks, not passed gates.

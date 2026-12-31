# Contributing

Keep changes small and explain the observed issue, expected behavior, and verification in the pull request. Use focused tests for range boundaries, atomic refusal, integrity, concurrency and platform-specific behavior. Changes must preserve the passive-read contract: no optional consumer may extend the primary read extent. Avoid adding a runtime dependency to the core without a design review.

## Toolchain and checks

Install Rust using `rustup`; the repository pins the supported baseline in `rust-toolchain.toml`. From the repository root:

```sh
cargo fmt --all --check
cargo clippy --all-targets --locked --offline -- -D warnings
cargo test --locked --offline
cargo test --release --locked --offline
cargo doc --no-deps --locked --offline
cargo run --example pass --locked --offline
cargo run --example parallel --locked --offline
```

On Unix, `bash scripts/check.sh --core` runs the same core checks; omit `--core` to exercise the independent lab (which downloads its locked dependencies on a fresh machine). Run `bash scripts/karchiver.sh /path/to/KArchiver` for the local integration harness against a checkout you are authorized to use. Set `SPANVISOR_TEST_ARCHIVES=1` to include the optional laboratory ZIP and TAR.GZ integration cases via its `karchiver-interop` feature. The manually triggered integration workflow also accepts an exact upstream commit. This is not a physical-device test. Do not include output logs containing paths or other personal data in public patches.

See [the versioning policy](docs/releases.md) for the release train and run `python3 scripts/release_version.py check` before proposing a version. The core is tested against MSRV 1.88 and the pinned development toolchain.

For packaging, make sure the working tree is clean, then run:

```sh
cargo package --locked
python3 scripts/check-package.py
```

The package file allowlist excludes laboratory binaries, application code, private release handovers and generated assets. Cargo must verify the packaged source, not only the checkout. CI tests the core on Linux, macOS and Windows, and checks Android and WebAssembly compilation separately. Cross-compilation checks do not imply device or browser runtime tests.

## Submissions and licensing

Original contributions are submitted under Apache-2.0. By submitting, confirm that you have the right to license your contribution under these terms. Do not copy incompatible code or omit existing attribution. Keep comments, docs and commits in English. Report vulnerabilities privately as described in [SECURITY.md](SECURITY.md).

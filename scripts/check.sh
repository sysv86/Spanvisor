#!/usr/bin/env bash
set -euo pipefail
cd "$(dirname "$0")/.."
export RUSTDOCFLAGS="-D warnings"
python3 scripts/release_version.py check
python3 -m unittest discover -s scripts -p 'test_release_version.py'
rustc -Vv
cargo fmt --all --check
rustfmt --edition 2024 --check integration/*.rs
cargo test --offline --locked
cargo test --release --offline --locked
cargo run --offline --locked --example pass
cargo run --offline --locked --example parallel
printf 'abcdefghijklmnop' | cargo run --locked --offline --example stream_preview -- 16
cargo clippy --locked --offline --all-targets -- -D warnings
cargo doc --locked --offline --no-deps
if [ "${1:-}" = "--core" ]; then exit 0; fi
(
    cd lab
    cargo fmt --all --check
    cargo test --workspace --locked
    cargo clippy --workspace --all-targets --locked -- -D warnings
    cargo doc --workspace --locked --no-deps
    cargo run --locked --example compare
    cargo run --locked --bin inspect -- fixtures/sample.zip 0
)

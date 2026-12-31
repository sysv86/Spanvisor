#!/usr/bin/env bash
set -euo pipefail

# Work from an actual local Git commit, not edited worktree content.
checkout="$(cd "${1:?Usage: scripts/karchiver.sh <KArchiver checkout> [commit]}" && pwd)"
revision="$(git -C "$checkout" rev-parse --verify --end-of-options "${2:-HEAD}^{commit}")"
root="$(cd "$(dirname "$0")/.." && pwd)"
scratch="$(mktemp -d)"
trap 'rm -rf -- "$scratch"' EXIT

export KARCHIVER_SCANNER="$scratch/content_search.rs"
git -C "$checkout" show "$revision:rust/src/content_search.rs" > "$KARCHIVER_SCANNER"
echo "Testing KArchiver Scanner from commit $revision"
cd "$root"
rustc --edition=2024 --crate-type=lib --crate-name=spanvisor src/lib.rs \
    -o "$scratch/libspanvisor.rlib"
rustc --edition=2024 --test integration/karchiver.rs \
    --extern spanvisor="$scratch/libspanvisor.rlib" \
    -o "$scratch/ka-scan"
"$scratch/ka-scan"
if [[ "${SPANVISOR_TEST_ARCHIVES:-0}" == 1 ]]; then
    cargo test --manifest-path lab/Cargo.toml --locked \
        --features karchiver-interop --test karchiver
fi

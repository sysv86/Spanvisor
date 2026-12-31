#!/usr/bin/env bash
set -euo pipefail
cd "$(dirname "$0")/.."
# Isolate test tooling from the host and from the published crate.
venv="$(mktemp -d)"
trap 'rm -rf -- "$venv"' EXIT
python3 -m venv "$venv"
"$venv/bin/python" -m pip install --disable-pip-version-check --require-hashes --only-binary=:all: -r scripts/requirements-browser.txt
export PLAYWRIGHT_BROWSERS_PATH="${PLAYWRIGHT_BROWSERS_PATH:-$venv/browsers}"
if [[ -z "${CHROMIUM:-}" ]]; then
    # Only a disposable GitHub runner receives automatic system dependencies.
    if [[ "${GITHUB_ACTIONS:-}" == true ]]; then
        "$venv/bin/python" -m playwright install --with-deps chromium --only-shell
    else
        "$venv/bin/python" -m playwright install chromium --only-shell
    fi
fi
"$venv/bin/python" scripts/check-web.py

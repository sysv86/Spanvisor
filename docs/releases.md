# Versioning and release policy

Spanvisor uses [Semantic Versioning 2.0](https://semver.org/) with a conservative
pre-1.0 release train. Cargo's [compatibility rules](https://doc.rust-lang.org/cargo/reference/semver.html)
treat the first nonzero component as significant. Keep release versions
machine-readable; do not invent date suffixes or use build metadata as a patch
counter. A prerelease is always opt-in in Cargo.

| Transition | Example | Meaning |
| --- | --- | --- |
| New experimental API line | `0.1.0-beta.1` → `0.2.0-beta.1` | New coherent capabilities or API changes before 1.0 |
| Beta revision | `0.2.0-beta.1` → `0.2.0-beta.2` | Fixes and compatible polish within the same train |
| Release candidate | `0.2.0-beta.2` → `0.2.0-rc.1` | API freeze; no planned feature additions |
| Candidate revision | `0.2.0-rc.1` → `0.2.0-rc.2` | Release-blocking fixes only |
| Stable train | `0.2.0-rc.2` → `0.2.0` | Maintainer has evidence that all release gates passed |
| Maintenance train | `0.2.0` → `0.2.1-beta.1` | Compatible maintenance; no hidden breaking changes |

A pre-1.0 minor change may be incompatible. Once 1.0 is released, use standard
SemVer for compatible minor/patch changes and breaking major releases. Any
promised compatibility must be reviewed before publication. The tool proposes
versions but does not change code, create tags, or publish.

```sh
python3 scripts/release_version.py check
python3 scripts/release_version.py next beta
python3 scripts/release_version.py next rc
python3 scripts/release_version.py check --tag v0.2.0-beta.1
```

The manifest is the source of truth. CI checks that the root, private lab/web
manifests, both lockfiles, changelog, README's exact dependency pin and optional
tag agree. The private lab and web packages must remain `publish = false`.
A beta consumer should pin `=0.2.0-beta.1` when reproducing results; a normal
`0.2` requirement does not select a prerelease.

## Gates

- Formatting, Clippy, tests and executable Rustdoc examples pass on pinned
  Rust 1.101.0. The core also passes on its declared minimum Rust 1.88.0.
- The lab's real archive tests, cross-target core builds and WASM runtime pass.
- The KArchiver interop harness checks the explicitly pinned, reviewed scanner
  revision and actual ZIP/TAR.GZ members; optional refusal preserves the read
  transcript and result.
- Package the clean, reviewed commit. Inspect the actual `.crate` allowlist,
  test the unpacked package, and run `cargo publish --dry-run --locked` locally.
  The manual release workflow tests and fingerprints the package before the
  protected publish job authenticates. It refuses a mismatched rebuild.
- Hosted CI, browser runtime and Android device results must be recorded
  separately. A successful cross-build is not device verification. Promotion
  to a non-prerelease requires maintainer approval and the relevant platform
  checks; the version proposal alone cannot authorize it.

There is no automatic publication on a commit or pull request. First-time
registry setup uses the registry's approved owner flow. Later manual publishes
use short-lived trusted publishing credentials within a protected environment.

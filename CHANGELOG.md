# Changelog

## 0.2.0-beta.1

- Add shared `CaptureBudget` with RAII reservations across concurrent passes.
- Add `CaptureReader::new_with_budget` and `finish_checked` for existing host verification loops. Refused optional capture preserves primary reads.
- Exercise checked TAR.GZ/ZIP passes, KArchiver Scanner with quota refusal, and native/WASM portability.
- Verify Rust 1.88 minimum while retaining Rust 1.101 for development.
- Synchronize versioning, enforce the beta/RC/stable release train and fingerprint tested crate bytes before publishing.

## 0.1.0-beta.1

- Dependency-free passive range planning, capture and one-shot ticket delivery.
- Atomic range admission, disjoint extents, checked/prefix modes and explicit resource limits.
- Bounded parallel processing over authorized immutable views, including index-based dispatch for different consumers. Native laboratory probes use parallel processing; WebAssembly uses a single worker.
- Public passive `CaptureReader` adapter for host-owned preview loops, with a host-side interoperability harness against the KArchiver scanner.
- Crate metadata, Rustdoc, contribution guides, cross-platform checks and release preparation.

This was the first prerelease. The API and behavior may change before `0.1.0`; device-specific performance or production suitability is not implied.

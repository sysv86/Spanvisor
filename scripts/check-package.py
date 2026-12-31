#!/usr/bin/env python3
"""Check the actual Cargo-generated archive, not the checkout or an upload."""
from pathlib import Path, PurePosixPath
import os
import tarfile
import tomllib

ROOT = Path(__file__).resolve().parents[1]
manifest = tomllib.loads((ROOT / "Cargo.toml").read_text(encoding="utf-8"))
package = manifest["package"]
name = f"{package['name']}-{package['version']}"
target = Path(os.environ.get("CARGO_TARGET_DIR", ROOT / "target"))
archive = target / "package" / f"{name}.crate"
required = {"Cargo.toml", "Cargo.lock", "README.md", "LICENSE", "NOTICE", "src/lib.rs", "docs/guide.md"}
permitted = required | {"Cargo.toml.orig", ".cargo_vcs_info.json", "CHANGELOG.md", "CONTRIBUTING.md", "SECURITY.md"}
prefixes = {"src", "tests", "examples", "docs", "wiki"}
seen = set()
with tarfile.open(archive, mode="r:gz") as bundle:
    for entry in bundle:
        path = PurePosixPath(entry.name)
        if path.is_absolute() or not path.parts or path.parts[0] != name or ".." in path.parts:
            raise SystemExit(f"unexpected archive path: {entry.name}")
        if entry.isdir():
            continue
        if not entry.isfile() or len(path.parts) < 2:
            raise SystemExit(f"unexpected archive entry: {entry.name}")
        relative = PurePosixPath(*path.parts[1:])
        key = str(relative)
        if key in seen:
            raise SystemExit(f"duplicate archive entry: {key}")
        if key not in permitted and (
            relative.parts[0] not in prefixes
            or relative.suffix not in {".rs", ".md"}
            or any(part.startswith(".") or "not public" in part.lower() for part in relative.parts)
        ):
            raise SystemExit(f"archive entry not on public source allowlist: {key}")
        seen.add(key)
if required - seen:
    raise SystemExit(f"missing package paths: {sorted(required - seen)}")
if archive.stat().st_size > 10 * 1024 * 1024:
    raise SystemExit("package exceeds 10 MiB")
print(f"Verified {archive.name}: {len(seen)} files, {archive.stat().st_size} bytes")

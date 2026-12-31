#!/usr/bin/env python3
"""Validate the release train or propose the next SemVer version; never publish."""
from __future__ import annotations

import argparse
from dataclasses import dataclass
from pathlib import Path
import re
import tomllib

ROOT = Path(__file__).resolve().parents[1]
NUMBER = r"(?:0|[1-9][0-9]*)"
VERSION = re.compile(rf"({NUMBER})\.({NUMBER})\.({NUMBER})(?:-(beta|rc)\.([1-9][0-9]*))?\Z")


@dataclass(frozen=True)
class Version:
    major: int
    minor: int
    patch: int
    stage: str | None = None
    iteration: int = 0

    @classmethod
    def parse(cls, value: str) -> Version:
        match = VERSION.fullmatch(value)
        if not match:
            raise ValueError(f"invalid release train version: {value!r}")
        major, minor, patch, stage, iteration = match.groups()
        return cls(int(major), int(minor), int(patch), stage, int(iteration or 0))

    def __str__(self) -> str:
        core = f"{self.major}.{self.minor}.{self.patch}"
        return f"{core}-{self.stage}.{self.iteration}" if self.stage else core

    def next(self, transition: str) -> Version:
        m, n, p = self.major, self.minor, self.patch
        if transition == "beta" and self.stage == "beta":
            return Version(m, n, p, "beta", self.iteration + 1)
        if transition == "rc" and self.stage in {"beta", "rc"}:
            return Version(m, n, p, "rc", self.iteration + 1 if self.stage == "rc" else 1)
        if transition == "stable" and self.stage == "rc":
            return Version(m, n, p)
        if transition == "patch" and self.stage is None:
            return Version(m, n, p + 1, "beta", 1)
        if transition == "minor":
            return Version(m, n + 1, 0, "beta", 1)
        if transition == "major":
            return Version(m + 1, 0, 0, "beta", 1)
        raise ValueError(f"transition {transition!r} is not allowed from {self}")


def read_toml(path: Path) -> dict:
    with path.open("rb") as source:
        return tomllib.load(source)


def check_repo(root: Path, tag: str | None = None) -> Version:
    manifest = read_toml(root / "Cargo.toml")["package"]
    if manifest["name"] != "spanvisor":
        raise ValueError("unexpected public crate name")
    if manifest.get("repository") != "https://github.com/sysv86/Spanvisor":
        raise ValueError("unexpected public repository; use the sysv86 organization")
    version = Version.parse(manifest["version"])
    expected = str(version)
    for relative, name in [("lab/Cargo.toml", "spanvisor-lab"), ("lab/web/Cargo.toml", "spanvisor-web")]:
        package = read_toml(root / relative)["package"]
        if package["name"] != name or package["version"] != expected or package.get("publish") is not False:
            raise ValueError(f"private manifest is inconsistent or publishable: {relative}")
    for relative, names in [("Cargo.lock", {"spanvisor"}), ("lab/Cargo.lock", {"spanvisor", "spanvisor-lab", "spanvisor-web"})]:
        entries = [pkg for pkg in read_toml(root / relative)["package"] if pkg["name"] in names]
        if len(entries) != len(names) or {pkg["name"] for pkg in entries} != names or any(pkg["version"] != expected or "source" in pkg for pkg in entries):
            raise ValueError(f"local package versions are inconsistent: {relative}")
    if f"## {expected}" not in (root / "CHANGELOG.md").read_text(encoding="utf-8").splitlines():
        raise ValueError("current version lacks a changelog section")
    if f'spanvisor = "={expected}"' not in (root / "README.md").read_text(encoding="utf-8"):
        raise ValueError("README must pin the exact released version")
    if tag is not None and tag != f"v{expected}":
        raise ValueError(f"tag {tag!r} does not match v{expected}")
    return version


def main() -> None:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--root", type=Path, default=ROOT)
    commands = parser.add_subparsers(dest="command", required=True)
    check = commands.add_parser("check", help="validate manifests, locks, docs and optional release tag")
    check.add_argument("--tag")
    plan = commands.add_parser("next", help="propose a transition without editing files")
    plan.add_argument("transition", choices=["beta", "rc", "stable", "patch", "minor", "major"])
    args = parser.parse_args()
    try:
        current = check_repo(args.root, getattr(args, "tag", None))
        print(str(current.next(args.transition)) if args.command == "next" else f"Version verified: {current}")
    except (ValueError, KeyError, OSError, tomllib.TOMLDecodeError) as error:
        parser.exit(1, f"Version check failed: {error}\n")


if __name__ == "__main__":
    main()

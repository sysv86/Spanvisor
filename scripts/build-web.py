#!/usr/bin/env python3
"""Package the lab fixture as one offline page. Needs the wasm32-unknown-unknown std target."""
from pathlib import Path
from subprocess import check_call, check_output
import base64
import html
import json
import os
import tomllib

root = Path(__file__).resolve().parents[1]
os.chdir(root / "lab")
target = "wasm32-unknown-unknown"
check_call(["cargo", "build", "--locked", "-p", "spanvisor-web", "--profile", "web", "--target", target])
meta = json.loads(check_output(["cargo", "metadata", "--format-version", "1", "--locked", "--filter-platform", target]))
binary = Path(meta["target_directory"]) / target / "web" / "spanvisor_web.wasm"
version = tomllib.loads((root / "Cargo.toml").read_text())["package"]["version"]
notices = [f"Spanvisor {version}", (root / "LICENSE").read_text(),
           "Rust standard library · The Rust Project Developers · Apache-2.0 OR MIT",
           "https://doc.rust-lang.org/std/ · https://github.com/rust-lang/rust/blob/master/COPYRIGHT"]
for pkg in sorted(meta["packages"], key=lambda p: p["name"]):
    if not pkg["source"]:
        continue
    folder = Path(pkg["manifest_path"]).parent
    notices.append(f"{pkg['name']} {pkg['version']}   {pkg['license']}")
    for filename in sorted(folder.iterdir()):
        if filename.is_file() and filename.name.startswith(("LICENSE", "COPYRIGHT", "NOTICE", "COPYING")):
            notices.append(filename.name + "\n" + filename.read_text())
text = "\n\n".join(notices)
template = Path("web/template.html").read_text()
output = template.replace("@@MODULE@@", base64.b64encode(binary.read_bytes()).decode())
(root / "Spanvisor.html").write_text(output.replace("@@LICENSES@@", html.escape(text)))

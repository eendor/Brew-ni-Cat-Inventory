"""Fills the service worker's build id and the list of files to keep offline.

Usage: python3 scripts/stamp_sw.py <built web folder> <build id>
"""
import json
import pathlib
import sys

out = pathlib.Path(sys.argv[1])
build = sys.argv[2]
skip = {"index.html", "sw.js", "_headers", "_redirects"}
files = ["/"] + sorted(
    "/" + p.relative_to(out).as_posix()
    for p in out.rglob("*")
    if p.is_file() and p.name not in skip
)
sw = out / "sw.js"
text = sw.read_text()
for old, new in (
    ("const BUILD = 'dev';", f"const BUILD = {json.dumps(build)};"),
    ("const PRECACHE = [];", f"const PRECACHE = {json.dumps(files)};"),
):
    if old not in text:
        sys.exit(f"sw.js no longer has: {old}")
    text = text.replace(old, new)
sw.write_text(text)
print(f"sw.js: build {build}, {len(files)} files kept offline")

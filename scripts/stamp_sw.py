"""Puts the build id and the list of files to keep offline in front of the built service worker.

The bundler minifies sw.js, so this adds one line at the top instead of editing it. sw.js
reads self.__BUILD and self.__PRECACHE, and the new bytes make browsers fetch the new worker.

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
if "__BUILD" not in text or "__PRECACHE" not in text:
    sys.exit("sw.js doesn't read self.__BUILD and self.__PRECACHE")
if text.startswith("self.__BUILD="):
    sys.exit("sw.js is already stamped")
head = f"self.__BUILD={json.dumps(build)};self.__PRECACHE={json.dumps(files)};\n"
sw.write_text(head + text)
print(f"sw.js: build {build}, {len(files)} files kept offline")

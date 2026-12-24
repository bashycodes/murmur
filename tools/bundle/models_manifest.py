#!/usr/bin/env python3
"""Pinned model list for tools/colleague-bundle.sh, checked against the apps.

    models_manifest.py LIST CATALOG_RS

LIST is docs/air-gapped-models.txt (server library layout: one line per
file, `folder kind engine file bytes sha256 url title`). CATALOG_RS is
apps/murmur-windows/src/model_download.rs, the apps' catalogue with the pins
(Android pins the same; murmur_protocol's test keeps them in step). Both are
read from the bundle's source commit.

Prints one tab-separated line per file:
    folder kind engine file bytes sha256 url title
Every LIST line must name a file the catalogue pins with the same size,
SHA-256 and URL, or this exits 1. A catalogue file missing from LIST is an
error too, so the list cannot fall behind the apps unnoticed.
"""
import re
import sys

MACRO = re.compile(r'macro_rules!\s*(\w+)\s*\{\s*\(\)\s*=>\s*\{\s*"([^"]+)"')
FILE = re.compile(r'model_file!\(\s*(\w+)!\(\)\s*,\s*"([^"]+)"\s*,\s*([\d_]+)\s*,\s*"([0-9a-f]{64})"\s*\)')


def die(msg):
    print(f"models_manifest.py: {msg}", file=sys.stderr)
    sys.exit(1)


def catalogue(rs):
    bases = dict(MACRO.findall(rs))
    files = {}
    for base, name, size, sha in FILE.findall(rs):
        if base not in bases:
            die(f"unknown URL base {base}!()")
        # One file can be pinned by two entries under different URLs (two
        # models sharing a tokens.txt): keep every pin.
        pin = (name, int(size.replace("_", "")), bases[base] + name)
        if pin not in files.setdefault(sha, []):
            files[sha].append(pin)
    return files


def main(argv):
    if len(argv) != 3:
        die("usage: models_manifest.py LIST CATALOG_RS")
    with open(argv[1], encoding="utf-8") as f:
        lines = f.read().splitlines()
    with open(argv[2], encoding="utf-8") as f:
        rs = f.read()
    files = catalogue(rs)
    out, seen = [], set()
    for ln in lines:
        if not ln.strip() or ln.lstrip().startswith("#"):
            continue
        parts = ln.split(None, 7)
        if len(parts) != 8:
            die(f"bad list line: {ln}")
        folder, kind, engine, name, size, sha, url, title = parts
        pins = files.get(sha)
        if pins is None:
            die(f"{folder}/{name}: SHA-256 {sha} is not in the catalogue")
        if (name, int(size), url) not in pins:
            die(f"{folder}/{name}: list says {name} {size} {url}, catalogue {pins}")
        seen.add((sha, url))
        out.append((folder, kind, engine, name, size, sha, url, title))
    missing = sorted(p[0] for s, ps in files.items() for p in ps if (s, p[2]) not in seen)
    if missing:
        die("catalogue files missing from the list: " + ", ".join(missing))
    for row in out:
        print("\t".join(row))


if __name__ == "__main__":
    main(sys.argv)

#!/usr/bin/env python3
"""Write a release's signed update.json (D232, docs/versioning.md §8).

    MURMUR_UPDATE_KEY="$(cat key.pem)" python3 -I tools/update-manifest.py \\
        2.7.0 --out update.json windows-x64=Murmur_2.7.0_x64-setup_hybrid.exe \\
        android-arm64=murmur-android-2.7.0-debug.apk

The manifest has the version, its CHANGELOG section and each file's name, size
and SHA-256; openssl signs its bytes with the Ed25519 private key in
MURMUR_UPDATE_KEY (PEM). Called by .github/workflows/windows-build.yml.

Without the key nothing is written and it exits 0: a fork, or a release from
before the key was made. A key that isn't the one built into the apps
(crates/murmur-remote/update-key.pem) is an error: no app would take the file.
The format is crates/murmur-protocol/src/updates.rs; the test is
crates/murmur-remote/tests/updates.rs.
"""
import argparse
import base64
import hashlib
import json
import os
import pathlib
import subprocess
import sys
import tempfile

ROOT = pathlib.Path(__file__).resolve().parent.parent
sys.path.insert(0, str(ROOT / "tools" / "versioning"))
from versioning import changelog_section  # noqa: E402

MAX_BYTES = 256 * 1024  # updates.rs MAX_UPDATE_BYTES


def openssl(*args):
    return subprocess.run(["openssl", *args], check=True, stdout=subprocess.PIPE).stdout


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("version")
    ap.add_argument("files", nargs="+", metavar="PLATFORM=FILE")
    ap.add_argument("--out", required=True, type=pathlib.Path)
    ap.add_argument("--changelog", type=pathlib.Path, default=ROOT / "CHANGELOG.md")
    ap.add_argument("--public-key", type=pathlib.Path, default=ROOT / "crates/murmur-remote/update-key.pem")
    a = ap.parse_args()

    key = os.environ.get("MURMUR_UPDATE_KEY", "")
    if not key.strip():
        print(f"update manifest: no MURMUR_UPDATE_KEY, so no {a.out.name}: apps can't update to {a.version} by themselves")
        return
    notes = changelog_section(a.changelog.read_text(encoding="utf-8"), a.version)
    if not notes:
        sys.exit(f"update manifest: {a.changelog.name} has no section for {a.version}")
    files = []
    for arg in a.files:
        platform, _, path = arg.partition("=")
        data = pathlib.Path(path).read_bytes()
        files.append({
            "platform": platform,
            "name": pathlib.Path(path).name,
            "size": len(data),
            "sha256": hashlib.sha256(data).hexdigest(),
        })
    manifest = json.dumps({"version": a.version, "notes": notes, "files": files}, ensure_ascii=False)

    with tempfile.TemporaryDirectory() as d:  # only this user can read it
        key_file, text_file = pathlib.Path(d, "key"), pathlib.Path(d, "manifest")
        key_file.write_text(key.strip() + "\n")
        text_file.write_bytes(manifest.encode())
        public = openssl("pkey", "-in", str(key_file), "-pubout").decode()
        if public.split() != a.public_key.read_text().split():
            sys.exit(f"update manifest: MURMUR_UPDATE_KEY is not the key in {a.public_key.name}, so no app would take this release")
        signature = openssl("pkeyutl", "-sign", "-rawin", "-inkey", str(key_file), "-in", str(text_file))
    out = json.dumps({"manifest": manifest, "signature": base64.b64encode(signature).decode()})
    if len(out) > MAX_BYTES:
        sys.exit(f"update manifest: {len(out)} bytes, the server takes {MAX_BYTES}: shorten the release notes")
    a.out.write_text(out + "\n")
    print(f"update manifest: {a.out.name} for {a.version}, {len(files)} file(s), signed")


if __name__ == "__main__":
    main()

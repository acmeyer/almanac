#!/usr/bin/env python3
"""Writes latest.json, the feed the desktop app's updater reads, for a release's files.

    latest_json.py DIST --version 0.2.0 --base-url URL [--notes-file FILE] [--all]

DIST holds the files .github/scripts/package.sh gathered, with their updater signatures
(`.sig`). A single build checks the key ID and version. Use --verify to check the signed bytes too. For publication, --all requires every
platform's files and verifies each file and signed comment with the minisign command and the
app's public key. The feed goes to standard output.
"""

import argparse
import base64
import datetime
import json
import pathlib
import subprocess
import sys
import tempfile

# Release file → the updater targets it serves ({os}-{arch}, and {os}-{arch}-{installer}).
TARGETS = {
    "Almanac-macOS-arm64.app.tar.gz": ["darwin-aarch64", "darwin-aarch64-app"],
    "Almanac-macOS-x86_64.app.tar.gz": ["darwin-x86_64", "darwin-x86_64-app"],
    "Almanac-Windows-x64-setup.exe": ["windows-x86_64", "windows-x86_64-nsis"],
    "Almanac-Linux-x86_64.AppImage": ["linux-x86_64", "linux-x86_64-appimage"],
    "Almanac-Linux-amd64.deb": ["linux-x86_64-deb"],
}

CONFIG = pathlib.Path(__file__).resolve().parents[2] / "app" / "src-tauri" / "tauri.conf.json"


def minisign_lines(b64: str) -> list[str]:
    """The lines of a minisign key or signature file, from the base64 Tauri stores it as."""
    return base64.b64decode(b64.strip(), validate=True).decode().splitlines()


def key_id(b64: str) -> bytes:
    """The 8-byte key id in a minisign public key or signature."""
    blob = base64.b64decode(minisign_lines(b64)[1])
    return blob[2:10]


def verify(file: pathlib.Path, signature: str, pubkey: str) -> str:
    """Return the trusted comment only after checking both signatures against the file."""
    with tempfile.TemporaryDirectory() as tmp:
        sig = pathlib.Path(tmp) / "update.minisig"
        sig.write_bytes(base64.b64decode(signature, validate=True))
        result = subprocess.run(
            ["minisign", "-V", "-Q", "-P", minisign_lines(pubkey)[1], "-x", str(sig), "-m", str(file)],
            check=True, capture_output=True, text=True,
        )
        return result.stdout.rstrip("\r\n")


def main() -> int:
    ap = argparse.ArgumentParser(description=__doc__.split("\n\n")[0])
    ap.add_argument("dist", type=pathlib.Path)
    ap.add_argument("--version", required=True)
    ap.add_argument("--base-url", required=True, help="where the release's files are downloaded from")
    ap.add_argument("--notes-file", type=pathlib.Path, help="what's new, shown in the app")
    ap.add_argument("--pubkey", help="the updater's public key (default: the one in tauri.conf.json)")
    ap.add_argument("--verify", action="store_true", help="verify available files with minisign")
    ap.add_argument("--all", action="store_true", help="require and verify all platforms with minisign")
    args = ap.parse_args()

    pubkey = args.pubkey or json.loads(CONFIG.read_text())["plugins"]["updater"]["pubkey"]
    want_key = key_id(pubkey)
    platforms = {}
    problems = []
    for name, targets in TARGETS.items():
        f = args.dist / name
        sig_file = args.dist / (name + ".sig")
        if not f.is_file() or not sig_file.is_file():
            if args.all:
                problems.append(f"{name} or its signature is missing")
            continue
        sig = sig_file.read_text().strip()
        try:
            if args.all or args.verify:
                trusted = verify(f, sig, pubkey)
            else:
                if key_id(sig) != want_key:
                    raise ValueError("unexpected signing key ID")
                trusted = minisign_lines(sig)[2].removeprefix("trusted comment: ")
        except (ValueError, IndexError, OSError, subprocess.CalledProcessError) as e:
            problems.append(f"{name} failed signature verification ({e})")
            continue
        # Tauri reads tab-separated fields. Reject ambiguous or missing versions.
        versions = [field for field in trusted.split("\t") if field.startswith("version:")]
        if versions != [f"version:{args.version}"]:
            problems.append(f"{name}'s signature must name version {args.version} exactly once")
        entry = {"signature": sig, "url": f"{args.base_url.rstrip('/')}/{name}"}
        for t in targets:
            platforms[t] = entry
    if not platforms:
        problems.append(f"no release files in {args.dist}")
    if problems:
        for p in problems:
            print(f"latest_json: {p}", file=sys.stderr)
        return 1

    notes = args.notes_file.read_text().strip() if args.notes_file else ""
    feed = {
        "version": args.version,
        "notes": notes,
        "pub_date": datetime.datetime.now(datetime.timezone.utc).strftime("%Y-%m-%dT%H:%M:%SZ"),
        "platforms": platforms,
    }
    json.dump(feed, sys.stdout, indent=2)
    print()
    return 0


if __name__ == "__main__":
    sys.exit(main())

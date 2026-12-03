#!/usr/bin/env python3
"""Verify binary web assets survive embed_web.py byte-identically.

Runs tools/embed_web.py into a temporary header, extracts the emitted
byte arrays, and compares each binary asset's SHA-256 against the source
file in server/web/. A single flipped byte in a font would corrupt it
silently, so this is a hard failure (exit 1), not a warning.

Usage: python3 tools/test_web_assets.py [--web DIR]
Defaults resolve relative to the repository root. Stdlib only.
"""

from __future__ import annotations

import argparse
import hashlib
import re
import subprocess
import sys
import tempfile
from pathlib import Path

REPO_ROOT = Path(__file__).resolve().parent.parent
DEFAULT_WEB_DIR = REPO_ROOT / "server" / "web"
EMBED_WEB = REPO_ROOT / "tools" / "embed_web.py"


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--web", type=Path, default=DEFAULT_WEB_DIR)
    args = parser.parse_args()
    web_dir: Path = args.web

    binaries = sorted(
        p for p in web_dir.rglob("*") if p.is_file() and p.suffix in (".woff2", ".png")
    )
    if not binaries:
        print("test_web_assets: no binary assets found — nothing to verify", file=sys.stderr)
        return 1

    with tempfile.TemporaryDirectory() as tmp:
        header = Path(tmp) / "web_assets.hpp"
        proc = subprocess.run(
            [sys.executable, str(EMBED_WEB), "--web", str(web_dir), "--out", str(header)],
            capture_output=True,
            text=True,
        )
        if proc.returncode != 0:
            print(proc.stdout, end="")
            print(proc.stderr, end="", file=sys.stderr)
            return proc.returncode
        text = header.read_text(encoding="utf-8")

    failures = 0
    for path in binaries:
        rel = path.relative_to(web_dir).as_posix()
        ident = "kBin_" + re.sub(r"[^A-Za-z0-9]", "_", rel)
        m = re.search(
            rf"std::array<unsigned char, \d+> {re.escape(ident)} = \{{(.*?)\}};",
            text,
            re.DOTALL,
        )
        if not m:
            print(f"test_web_assets: {rel}: byte array {ident} not found in header")
            failures += 1
            continue
        emitted = bytes(int(b, 16) for b in re.findall(r"0x([0-9a-f]{2})", m.group(1)))
        source = path.read_bytes()
        if hashlib.sha256(emitted).digest() != hashlib.sha256(source).digest():
            print(
                f"test_web_assets: {rel}: HASH MISMATCH "
                f"(source {len(source)} bytes, emitted {len(emitted)} bytes)"
            )
            failures += 1
        else:
            print(f"test_web_assets: {rel}: OK ({len(source)} bytes, sha256 match)")

    if failures:
        print(f"test_web_assets: {failures} failure(s)", file=sys.stderr)
        return 1
    print(f"test_web_assets: all {len(binaries)} binary assets byte-identical")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())

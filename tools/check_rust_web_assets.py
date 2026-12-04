#!/usr/bin/env python3
"""Guard against drift between web/ and the Rust server's embed registry.

The Rust server embeds the web UI with include_bytes! from
server-rs/src/assets.rs. This check fails if:
  * any file present in web/ is not registered in assets.rs, or
  * any file registered in assets.rs is missing from web/.

(It replaces tools/check_web_assets.py, which guarded the legacy C++
embed registry in tools/embed_web.py.)
"""

import re
import sys
from pathlib import Path

REPO = Path(__file__).resolve().parent.parent
WEB_DIR = REPO / "web"
ASSETS_RS = REPO / "server-rs" / "src" / "assets.rs"


def main() -> int:
    on_disk = {
        str(p.relative_to(WEB_DIR))
        for p in WEB_DIR.rglob("*")
        if p.is_file()
    }
    registered = set(
        re.findall(r'include_bytes!\("\.\./\.\./web/([^"]+)"\)', ASSETS_RS.read_text())
    )
    missing = sorted(on_disk - registered)
    extra = sorted(registered - on_disk)
    if missing:
        print("check_rust_web_assets: files in web/ NOT embedded by server-rs:", file=sys.stderr)
        for name in missing:
            print(f"  {name}", file=sys.stderr)
    if extra:
        print("check_rust_web_assets: embedded in server-rs but MISSING from web/:", file=sys.stderr)
        for name in extra:
            print(f"  {name}", file=sys.stderr)
    if missing or extra:
        return 1
    print(f"check_rust_web_assets: OK ({len(on_disk)} web assets, all embedded)")
    return 0


if __name__ == "__main__":
    sys.exit(main())

#!/usr/bin/env python3
"""Guard against drift between server/web/ and the embed_web ASSETS registry.

tools/embed_web.py embeds only the files listed in its ASSETS dict, so a
new file dropped into server/web/ would be silently dropped from the built
binary, and a registered file deleted from disk would only fail later at
embed time. This check fails (exit 1, listing every offender) if:

  * any file present in server/web/ is not registered in ASSETS, or
  * any file registered in ASSETS is missing from server/web/.

The ASSETS literal is parsed with `ast` rather than by importing
embed_web.py, so this check has no import side effects and works from any
working directory. No dependencies beyond the Python standard library.

Usage: python3 tools/check_web_assets.py [--web DIR] [--embed-web FILE]
Defaults resolve relative to the repository root (this file's parent's
parent), not the current working directory.
"""

from __future__ import annotations

import argparse
import ast
import sys
from pathlib import Path

REPO_ROOT = Path(__file__).resolve().parent.parent
DEFAULT_WEB_DIR = REPO_ROOT / "server" / "web"
DEFAULT_EMBED_WEB = REPO_ROOT / "tools" / "embed_web.py"


def load_registered_assets(embed_web_path: Path) -> list[str]:
    """Return the keys of the ASSETS dict literal in embed_web.py."""
    try:
        source = embed_web_path.read_text(encoding="utf-8")
    except OSError as exc:
        print(f"check_web_assets: cannot read {embed_web_path}: {exc}", file=sys.stderr)
        raise SystemExit(2) from exc

    try:
        tree = ast.parse(source, filename=str(embed_web_path))
    except SyntaxError as exc:
        print(f"check_web_assets: cannot parse {embed_web_path}: {exc}", file=sys.stderr)
        raise SystemExit(2) from exc

    for node in tree.body:
        # Match a top-level `ASSETS ... = { ... }` assignment/ann-assign.
        value: ast.expr | None = None
        if isinstance(node, ast.Assign) and any(
            isinstance(target, ast.Name) and target.id == "ASSETS"
            for target in node.targets
        ):
            value = node.value
        elif (
            isinstance(node, ast.AnnAssign)
            and isinstance(node.target, ast.Name)
            and node.target.id == "ASSETS"
        ):
            value = node.value
        if value is None:
            continue
        if not isinstance(value, ast.Dict):
            print(
                f"check_web_assets: ASSETS in {embed_web_path} is not a dict literal",
                file=sys.stderr,
            )
            raise SystemExit(2)
        keys: list[str] = []
        for key in value.keys:
            if not (isinstance(key, ast.Constant) and isinstance(key.value, str)):
                print(
                    "check_web_assets: ASSETS contains a non-string-literal key",
                    file=sys.stderr,
                )
                raise SystemExit(2)
            keys.append(key.value)
        return keys

    print(f"check_web_assets: no ASSETS dict found in {embed_web_path}", file=sys.stderr)
    raise SystemExit(2)


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument(
        "--web",
        type=Path,
        default=DEFAULT_WEB_DIR,
        help="web asset directory (default: server/web/ in this repo)",
    )
    parser.add_argument(
        "--embed-web",
        type=Path,
        default=DEFAULT_EMBED_WEB,
        help="path to embed_web.py holding the ASSETS registry",
    )
    args = parser.parse_args()

    web_dir: Path = args.web
    if not web_dir.is_dir():
        print(f"check_web_assets: web directory not found: {web_dir}", file=sys.stderr)
        return 1

    registered = load_registered_assets(args.embed_web)
    registered_set = set(registered)

    # Files on disk: regular files only, recursively, as POSIX-style
    # relative paths so nested assets are compared like-for-like.
    on_disk = {
        path.relative_to(web_dir).as_posix()
        for path in web_dir.rglob("*")
        if path.is_file()
    }

    unregistered = sorted(on_disk - registered_set)
    missing = sorted(registered_set - on_disk)

    if unregistered or missing:
        if unregistered:
            print(
                "check_web_assets: files in server/web/ NOT registered in "
                "embed_web.py ASSETS (they would be silently dropped from "
                "the binary):",
                file=sys.stderr,
            )
            for name in unregistered:
                print(f"  - {name}", file=sys.stderr)
        if missing:
            print(
                "check_web_assets: files registered in embed_web.py ASSETS "
                "but MISSING from server/web/:",
                file=sys.stderr,
            )
            for name in missing:
                print(f"  - {name}", file=sys.stderr)
        return 1

    print(
        f"check_web_assets: OK — {len(registered)} assets registered, "
        f"{len(on_disk)} files in {web_dir}, all in sync."
    )
    return 0


if __name__ == "__main__":
    raise SystemExit(main())

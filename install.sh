#!/usr/bin/env bash
# AegisLAN one-command installer for Linux x86_64.
#
#   curl -fsSL https://raw.githubusercontent.com/turjaun985123/aegislan/refs/heads/main/install.sh | bash
#
# Environment overrides:
#   AEGISLAN_VERSION       Release tag to install (default: latest)
#   AEGISLAN_INSTALL_DIR   Destination directory (default: ~/.local/bin)
#   AEGISLAN_REPO          GitHub repository (default: turjaun985123/aegislan)
#
# The script downloads the release tarball, verifies it against the published
# SHA-256 checksum, and installs the single self-contained binary.
set -euo pipefail

REPO="${AEGISLAN_REPO:-turjaun985123/aegislan}"
VERSION="${AEGISLAN_VERSION:-latest}"
INSTALL_DIR="${AEGISLAN_INSTALL_DIR:-${HOME}/.local/bin}"
ASSET="aegislan-linux-x86_64.tar.gz"
BINARY="aegislan"

if [[ -t 1 ]]; then
    BOLD=$'\033[1m'; DIM=$'\033[2m'; TEAL=$'\033[38;5;80m'; RED=$'\033[31m'; RESET=$'\033[0m'
else
    BOLD=""; DIM=""; TEAL=""; RED=""; RESET=""
fi

say()  { printf '%s›%s %s\n' "$TEAL" "$RESET" "$*"; }
ok()   { printf '%s✓%s %s\n' "$TEAL" "$RESET" "$*"; }
die()  { printf '%serror:%s %s\n' "$RED" "$RESET" "$*" >&2; exit 1; }

need() {
    command -v "$1" >/dev/null 2>&1 || die "required tool not found: $1"
}

download() {
    local url="$1" out="$2"
    if command -v curl >/dev/null 2>&1; then
        curl -fsSL --retry 3 --connect-timeout 15 -o "$out" "$url"
    elif command -v wget >/dev/null 2>&1; then
        wget -q -O "$out" "$url"
    else
        die "curl or wget is required to download AegisLAN"
    fi
}

case "$(uname -s)" in
    Linux) ;;
    *) die "AegisLAN prebuilt binaries are Linux-only; build from source on this platform" ;;
esac

case "$(uname -m)" in
    x86_64|amd64) ;;
    *) die "no prebuilt binary for $(uname -m); only linux-x86_64 is published" ;;
esac

need tar
need sha256sum

if [[ "$VERSION" == "latest" ]]; then
    BASE_URL="https://github.com/${REPO}/releases/latest/download"
else
    BASE_URL="https://github.com/${REPO}/releases/download/${VERSION}"
fi

WORK="$(mktemp -d "${TMPDIR:-/tmp}/aegislan-install.XXXXXX")"
trap 'rm -rf "$WORK"' EXIT

say "Downloading ${BOLD}AegisLAN${RESET} ${DIM}(${VERSION})${RESET}"
download "${BASE_URL}/${ASSET}" "${WORK}/${ASSET}"
download "${BASE_URL}/SHA256SUMS" "${WORK}/SHA256SUMS"

expected="$(awk -v asset="$ASSET" '$2 ~ ("(^|/)" asset "$") { print $1; exit }' "${WORK}/SHA256SUMS")"
[[ -n "$expected" ]] || die "SHA256SUMS does not list ${ASSET}"

actual="$(sha256sum "${WORK}/${ASSET}" | awk '{ print $1 }')"
if [[ "$actual" != "$expected" ]]; then
    die "checksum mismatch for ${ASSET} (expected ${expected}, got ${actual})"
fi
ok "SHA-256 verified"

tar -xzf "${WORK}/${ASSET}" -C "$WORK"
EXTRACTED="${WORK}/aegislan-linux-x86_64"
[[ -f "$EXTRACTED" ]] || EXTRACTED="${WORK}/${BINARY}"
[[ -f "$EXTRACTED" ]] || die "release archive did not contain the aegislan binary"

mkdir -p "$INSTALL_DIR"
install -m 0755 "$EXTRACTED" "${INSTALL_DIR}/${BINARY}.new"
mv -f "${INSTALL_DIR}/${BINARY}.new" "${INSTALL_DIR}/${BINARY}"
ok "Installed ${BOLD}${INSTALL_DIR}/${BINARY}${RESET}"

case ":${PATH}:" in
    *":${INSTALL_DIR}:"*) ;;
    *)
        printf '\n%sAdd it to your PATH:%s\n' "$DIM" "$RESET"
        printf '  export PATH="%s:$PATH"\n' "$INSTALL_DIR"
        ;;
esac

printf '\n%sStart serving a folder:%s\n' "$DIM" "$RESET"
printf '  cd /path/to/the/folder/you/want/to/share\n'
printf '  %s\n' "$BINARY"
printf '\n%sThe terminal prints the LAN URL, a pairing PIN and a QR code.%s\n' "$DIM" "$RESET"

#!/usr/bin/env bash
# AegisLAN one-command installer.
#
#   curl -fsSL https://raw.githubusercontent.com/turjaun985123/aegislan/refs/heads/main/install.sh | bash
#
# Published prebuilt binaries (one is selected automatically):
#   Linux x86_64            aegislan-linux-x86_64.tar.gz
#   Linux aarch64/arm64     aegislan-linux-arm64.tar.gz
#   macOS arm64             aegislan-macos-arm64.tar.gz
#   Android/Termux aarch64  aegislan-android-server-arm64.tar.gz
#   Windows x86_64          aegislan-windows-x86_64.zip (manual install; not handled by this script)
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

sha256_of() {
    if command -v sha256sum >/dev/null 2>&1; then
        sha256sum "$1" | awk '{ print $1 }'
    elif command -v shasum >/dev/null 2>&1; then
        shasum -a 256 "$1" | awk '{ print $1 }'
    else
        die "sha256sum or shasum is required to verify the download"
    fi
}

published_list() {
    cat >&2 <<'EOF'
Published prebuilt binaries:
  aegislan-linux-x86_64.tar.gz          Linux, Intel/AMD 64-bit
  aegislan-linux-arm64.tar.gz           Linux, ARM 64-bit
  aegislan-macos-arm64.tar.gz           macOS, Apple Silicon
  aegislan-android-server-arm64.tar.gz  Android/Termux, ARM 64-bit (standalone server)
  aegislan-windows-x86_64.zip           Windows, 64-bit (unzip and run aegislan.exe)
EOF
}

# --- Platform detection -----------------------------------------------------
OS="$(uname -s)"
MACHINE="$(uname -m)"
UNAME_O="$(uname -o 2>/dev/null || true)"

IS_TERMUX=0
if [[ -n "${TERMUX_VERSION:-}" || "$UNAME_O" == "Android" || "${PREFIX:-}" == *"com.termux"* ]]; then
    IS_TERMUX=1
fi

ASSET=""
EXTRACT_NAME=""
if [[ "$IS_TERMUX" == "1" || "$UNAME_O" == "Android" ]]; then
    # Termux/Android: the glibc linux-arm64 build cannot run here; the NDK
    # standalone binary (linked against /system/bin/linker64) is the right one.
    case "$MACHINE" in
        aarch64|arm64)
            ASSET="aegislan-android-server-arm64.tar.gz"
            EXTRACT_NAME="aegislan-android-arm64"
            ;;
    esac
elif [[ "$OS" == "Linux" ]]; then
    case "$MACHINE" in
        x86_64|amd64)
            ASSET="aegislan-linux-x86_64.tar.gz"
            EXTRACT_NAME="aegislan-linux-x86_64"
            ;;
        aarch64|arm64)
            ASSET="aegislan-linux-arm64.tar.gz"
            EXTRACT_NAME="aegislan-linux-arm64"
            ;;
    esac
elif [[ "$OS" == "Darwin" ]]; then
    case "$MACHINE" in
        arm64)
            ASSET="aegislan-macos-arm64.tar.gz"
            EXTRACT_NAME="aegislan-macos-arm64"
            ;;
    esac
fi

if [[ -z "$ASSET" ]]; then
    printf '%serror:%s no prebuilt binary for %s/%s\n' "$RED" "$RESET" "$OS" "$MACHINE" >&2
    published_list
    exit 1
fi

if [[ "$IS_TERMUX" == "1" ]] && ! command -v tar >/dev/null 2>&1; then
    die "tar not found — in Termux run: pkg install tar"
fi
need tar

if [[ "$VERSION" == "latest" ]]; then
    BASE_URL="https://github.com/${REPO}/releases/latest/download"
else
    BASE_URL="https://github.com/${REPO}/releases/download/${VERSION}"
fi

WORK="$(mktemp -d "${TMPDIR:-/tmp}/aegislan-install.XXXXXX")"
trap 'rm -rf "$WORK"' EXIT

say "Downloading ${BOLD}AegisLAN${RESET} ${DIM}(${VERSION}, ${ASSET})${RESET}"
download "${BASE_URL}/${ASSET}" "${WORK}/${ASSET}"
download "${BASE_URL}/SHA256SUMS" "${WORK}/SHA256SUMS"

expected="$(awk -v asset="$ASSET" '$2 ~ ("(^|/)" asset "$") { print $1; exit }' "${WORK}/SHA256SUMS")"
[[ -n "$expected" ]] || die "SHA256SUMS does not list ${ASSET}"

actual="$(sha256_of "${WORK}/${ASSET}")"
if [[ "$actual" != "$expected" ]]; then
    die "checksum mismatch for ${ASSET} (expected ${expected}, got ${actual})"
fi
ok "SHA-256 verified"

tar -xzf "${WORK}/${ASSET}" -C "$WORK"
EXTRACTED="${WORK}/${EXTRACT_NAME}"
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
if [[ "$IS_TERMUX" == "1" ]]; then
    printf '  %s --root .\n' "$BINARY"
    printf '\n%sTermux can only share folders it can read; run termux-setup-storage\n' "$DIM"
    printf 'once to also reach shared storage, and keep the Termux session alive\n'
    printf '(a wake-lock helps) while serving. See docs/README-ANDROID-SERVER.md.%s\n' "$RESET"
else
    printf '  %s\n' "$BINARY"
fi
printf '\n%sThe terminal prints the LAN URL, a pairing PIN and a QR code.%s\n' "$DIM" "$RESET"

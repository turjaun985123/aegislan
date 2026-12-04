# AegisLAN

**A private file vault for your local network.** One hardened Rust binary serves the folder it is launched from, and a native Android client gives you the same vault from your phone. No cloud, no account, no telemetry — just your LAN.

[![CI](https://github.com/turjaun985123/aegislan/actions/workflows/ci.yml/badge.svg)](https://github.com/turjaun985123/aegislan/actions/workflows/ci.yml)
[![License: MIT](https://img.shields.io/badge/license-MIT-5EEAD4.svg)](LICENSE)
[![Rust](https://img.shields.io/badge/Rust-stable-38BDF8.svg)](#build-from-source)
[![Android](https://img.shields.io/badge/Android-8.0%2B-A78BFA.svg)](#android-client)

![AegisLAN web vault — the file manager in the light theme](docs/web-vault.png)

## What it is

Start the binary **inside** the directory you want to share:

```bash
cd ~/Vault
aegislan
```

The server binds `0.0.0.0`, prints its LAN URLs, a pairing PIN and a terminal QR code, and serves a polished web file manager. There is deliberately no `--root` flag: the working directory at launch **is** the vault. Every path is resolved with `openat()` and `O_NOFOLLOW` below a pinned root descriptor, so `..`, symlinks and encoded traversal cannot escape it.

The Android app pairs over the same Wi-Fi, stores its session token in the Android Keystore, and exposes browse, search, upload, rename, delete, preview, downloads and a live activity log.

| Vault — dark theme | Gallery |
| --- | --- |
| ![Vault in the dark theme](docs/web-vault-dark.png) | ![Gallery view with image thumbnails](docs/web-gallery.png) |

| Activity console | Mobile |
| --- | --- |
| ![Activity console with the live request log](docs/web-activity.png) | ![Vault on a phone, dark theme](docs/web-mobile.png) |

## Highlights

### Server

- **Single static-ish binary** — Rust, no runtime dependencies beyond libc and pthreads. (Up to v2.2.3 the server was C++23; v2.3.0 switched to the Rust implementation after a full-parity verification and an even benchmark — see `server-rs/BENCHMARK.md`. The C++ sources are archived under `legacy-cpp/`.)
- **Pinned-root filesystem jail** — `openat`/`O_NOFOLLOW`/`O_DIRECTORY` chain; no string-prefix checks.
- **Atomic uploads** — random `O_EXCL` staging file, `fsync`, `renameat`; partial uploads never appear in listings.
- **Hardened HTTP layer** — bounded request lines/headers/bodies, strict Host allow-list, CSRF gate, per-IP rate limiting, Range/ETag, CSP with no inline script or style.
- **Security-first defaults** — symlinks, FIFOs, devices and dotfiles are refused; PINs are compared in constant time and attempts are rate-limited.
- **Fail-closed CSPRNG** — session tokens, PINs, pairing tickets and the server identity are minted only from the OS CSPRNG; on entropy failure the server refuses to start and auth returns `503` — there is no time-derived fallback.
- **Pairing tickets + hash-keyed sessions** — terminal and in-app QR codes carry a single-use, 5-minute pairing ticket (never the PIN or a session token); sessions and tickets are stored only as SHA-256 hashes, so a memory dump does not reveal live credentials.
- **Live audit log** — every request, auth failure, blocked traversal and upload is visible in the web UI and terminal.
- **Embedded web UI** — the entire front end is compiled into the binary; no asset directory to deploy.
- **UDP discovery** — the Android app finds servers automatically on the same subnet.

### Web UI

- Aegis Workstation design system: opaque surfaces, one blue accent, border-first elevation, light and dark themes, responsive layout — no gradients, glass, blur or glows.
- List and gallery views, breadcrumbs, instant search, drag-and-drop uploads, upload progress.
- Inline previews for images and text/code, PDFs and media via the browser.
- PIN unlock, QR connect sheet, live activity console, vault statistics.
- Strict CSP: external fonts, CDNs and inline styles are not used.

### Android

- Jetpack Compose + Material 3, Aegis Workstation tokens shared with the web UI (same names, light/dark).
- QR pairing (CameraX + ZXing): scanning the server's QR redeems its single-use pairing ticket and authenticates automatically — no PIN typing; a bare-URL QR falls back to the manual PIN flow. Automatic LAN discovery via UDP.
- Browse, breadcrumbs, search, uploads with progress, rename, delete, previews.
- Downloads persist to the public `Download/AegisLan` folder (MediaStore on Android 10+, legacy Downloads path on 8–9) with progress, cancel and retry — they survive the app and are never left as partial files.
- Token encrypted with AES-256-GCM in the Android Keystore; no plaintext token on disk.
- Explicit `X-AegisLAN: 1` header on every mutation, matching the server's CSRF gate.

## Quick start

### One-command install

Install the latest AegisLAN server on any Linux x86_64 machine:

```bash
curl -fsSL https://raw.githubusercontent.com/turjaun985123/aegislan/refs/heads/main/install.sh | bash
```

The installer detects your platform (Linux x86_64 or ARM64, macOS Apple Silicon, and Android/Termux on ARM64 — where it installs the standalone Android server binary), downloads the matching latest release, verifies its SHA-256 checksum, and places the `aegislan` binary in `~/.local/bin`. Then serve any folder:

```bash
cd ~/Vault
aegislan
```

Pin a version or choose another destination with environment variables:

```bash
AEGISLAN_VERSION=v1.0.0 AEGISLAN_INSTALL_DIR=/usr/local/bin \
  bash -c "$(curl -fsSL https://raw.githubusercontent.com/turjaun985123/aegislan/refs/heads/main/install.sh)"
```

### Which release file do I need? (v2.1.0+)

| Your device | Download |
|---|---|
| Android phone, modern 64-bit (almost all phones since ~2017) | `aegislan-android-arm64-v8a.apk` |
| Android phone, older 32-bit only | `aegislan-android-armeabi-v7a.apk` |
| Android phone, not sure | `aegislan-android-universal.apk` (works on both, slightly larger) |
| Linux PC (Intel/AMD 64-bit) | `aegislan-linux-x86_64.tar.gz` |
| Linux ARM64 (Raspberry Pi 4/5, ARM servers, Asahi) | `aegislan-linux-arm64.tar.gz` |
| macOS (Apple Silicon, M1 or newer) | `aegislan-macos-arm64.tar.gz` |
| Run the **server itself on an Android phone** (Termux or adb shell, arm64) | `aegislan-android-server-arm64.tar.gz` — see `docs/README-ANDROID-SERVER.md` |
| Windows PC (64-bit) | `aegislan-windows-x86_64.zip` — unzip and run `aegislan.exe` (v2.2.0+) |

### Manual install

Download the tarball for your platform from the table above (from [Releases](https://github.com/turjaun985123/aegislan/releases)), then:

```bash
tar -xzf aegislan-<platform>.tar.gz
cd /path/to/the/folder/you/want/to/share
/path/to/aegislan-<platform>
```

Open the printed URL from another device on the same Wi-Fi. The terminal QR code carries a versioned pairing payload (server address + a single-use, 5-minute pairing ticket), so the Android app connects and authenticates automatically on scan; the printed PIN remains as a manual fallback.

### Build from source

Requirements: a stable Rust toolchain (rustup), Linux or macOS.

```bash
git clone https://github.com/turjaun985123/aegislan.git
cd aegislan/server-rs
cargo build --release
cd ~/Vault
/path/to/aegislan
```

The release profile enables LTO and a single codegen unit. Tests:
`cargo test --release`, plus the black-box HTTP probe
`AEGISLAN_BIN=$PWD/target/release/aegislan bash ../legacy-cpp/tests/integration.sh`.

## CLI

```text
aegislan [options]

  -H, --host <address>       Bind address (default 0.0.0.0)
  -p, --port <1..65535>      HTTP port (default 8080)
      --threads <1..64>      Worker threads (default 8)
      --pin <4..32 chars>    Fixed pairing PIN (otherwise generated)
      --read-only, --ro      Read-only mode: write endpoints disabled
      --lock                 Locked mode: PIN required for reads and writes
      --open-rw              Open read/write mode (default is balanced)
      --max-upload <size>    Per-file upload cap, e.g. 512M or 2G (default 512M)
      --allow-host <host>    Extra Host header allowed (repeatable)
      --show-hidden          Allow dotfiles and dot-directories
      --no-discovery         Disable UDP discovery (port 53539)
      --no-qr                Do not render a terminal QR code
      --no-banner            Suppress the ASCII banner
      --no-color             Disable ANSI colour (also honours NO_COLOR)
      --log-level <level>    trace | debug | info | warn | error | security
      --json-logs            Machine-readable JSON log lines
  -q, --quiet                No banner, card or live logs; print only the URL
  -h, --help                 Show help
  -v, --version              Show version
```

There is no `--bind` or `--mode` flag: the bind address is `--host`, and the security mode is selected with `--read-only` / `--lock` / `--open-rw` (balanced is the default). The parser also accepts `--no-scan`, but nothing reads that setting, so it has no effect and is not documented here.

Security modes:

| Mode | Read | Write |
| --- | --- | --- |
| `balanced` (default) | open on the LAN | PIN required |
| `read-only` | open on the LAN | disabled |
| `locked` | PIN required | PIN required |
| `open-rw` | open | open — only for a trusted isolated network |

## Security model

AegisLAN is built to be **safe by construction**. The server is written in Rust: file descriptors are RAII-owned, parsing is bounds-checked, errors flow through `Result` types, and the filesystem jail is enforced at syscall level exactly as in the C++ original. The `unsafe` surface is the thin syscall layer (`openat`/`sendfile`/`poll`), wrapped behind the same confinement invariants.

- **Path jail:** the vault root is opened once and pinned. Each path segment is opened relative to its parent with `O_NOFOLLOW`; `.`/`..`, control bytes, backslashes, null bytes and overlong segments are rejected.
- **Symlink and special-file refusal:** listings skip anything that is not a regular file or directory; reads and writes never follow symlinks.
- **Atomic writes:** uploads go to a random staging file in the destination directory and are committed with `renameat`. A failed or truncated upload leaves no visible file.
- **CSRF and Host checks:** state-changing requests require `X-AegisLAN: 1` plus a valid session (when the mode requires it). Unknown `Host` headers get `421`.
- **Rate limiting:** per-IP token bucket on requests and PIN attempts; failed PINs return `429` with `Retry-After`.
- **Browser hardening:** strict CSP (`script-src 'self'; style-src 'self'`), `X-Content-Type-Options: nosniff`, same-origin framing only, no inline handlers, no third-party assets.
- **Active-content handling:** HTML/SVG/JS files are served as attachments with `Content-Disposition`, so a malicious file cannot execute in the vault origin.
- **Audit trail:** security events (auth failures, traversal attempts, CSRF blocks, uploads, deletes) are kept in a bounded in-memory ring and shown in the UI.

### Honest limitations

- **HTTP, not HTTPS.** Traffic is encrypted only by your Wi-Fi. Use a trusted network, or put AegisLAN behind a TLS-terminating reverse proxy if you need transport encryption.
- **LAN trust model.** Anyone who can reach the port and knows the PIN can read/write according to the mode. There is no multi-user account system.
- **Memory safety.** The server is Rust, which removes the C++ era's memory-safety bug class outside the small `unsafe` syscall layer; no formal proof is claimed.
- **In-memory sessions and logs.** Restarting the server invalidates sessions and clears the audit ring.

See [SECURITY.md](SECURITY.md) for the full threat model and reporting process.

## HTTP API

All JSON endpoints live under `/api`. Reads use the session cookie or `Authorization: Bearer <token>` when the mode requires auth. Mutations require the token (if configured) **and** `X-AegisLAN: 1`.

| Method | Path | Purpose |
| --- | --- | --- |
| `GET` | `/api/health` | Liveness and version |
| `GET` | `/api/info` | Server, mode, summary, URLs |
| `POST` | `/api/auth` | Exchange PIN for a token |
| `POST` | `/api/logout` | Revoke the current token |
| `GET` | `/api/list?path=/` | List a directory |
| `GET` | `/api/search?q=...&path=/` | Recursive name search |
| `GET` | `/api/file?path=/x` | Download/preview with Range + ETag |
| `GET` | `/api/preview?path=/x` | UTF-8 text preview |
| `PUT` | `/api/file?path=/dir&name=x` | Atomic upload |
| `POST` | `/api/mkdir` | Create a folder |
| `POST` | `/api/rename` | Rename an entry |
| `DELETE` | `/api/entry?path=/x&confirm=1` | Delete a file or folder |
| `GET` | `/api/logs?limit=100` | Recent audit entries |
| `POST` | `/api/pair` | Redeem a single-use QR pairing ticket for a session |
| `POST` | `/api/pair/ticket` | Mint a pairing payload (authenticated) |
| `GET` | `/api/qr.svg` | QR as SVG: pairing code for authenticated viewers, server-address (URL only) otherwise |

Full request/response examples are in [API.md](API.md).

## Android client

The app targets Android 8.0+ (API 26) and uses:

- Kotlin 2.0, Jetpack Compose, Material 3, Navigation-free single-activity UI.
- OkHttp for the API, Coil for authenticated image previews.
- CameraX + ZXing for QR pairing; UDP broadcast discovery on port `53539`.
- AES-256-GCM token storage backed by the Android Keystore.
- Downloads save persistently to `Download/AegisLan` (see Highlights); the in-app Downloads tab tracks progress, cancel, retry, open and share for the current session.

Build:

```bash
cd android
./gradlew assembleDebug
# APK: app/build/outputs/apk/debug/app-debug.apk
```

Release builds read signing material from environment variables:

```bash
export RELEASE_STORE_FILE=/secure/aegislan-release.jks
export RELEASE_STORE_PASSWORD=...
export RELEASE_KEY_ALIAS=aegislan
export RELEASE_KEY_PASSWORD=...
./gradlew assembleRelease
```

CI publishes a signed APK when the `ANDROID_KEYSTORE_BASE64`, `ANDROID_KEYSTORE_PASSWORD`, `ANDROID_KEY_ALIAS` and `ANDROID_KEY_PASSWORD` repository secrets are configured; otherwise it publishes a debug-signed APK for sideloading.

## Development

```bash
cd server-rs
cargo test --release   # Rust suites: auth, HTTP, VFS (incl. escape cases)
AEGISLAN_BIN=$PWD/target/release/aegislan bash ../legacy-cpp/tests/integration.sh
                       # black-box probe: boots a real server, probes the HTTP API
```

Android unit tests (pairing-payload parsing, connectivity classification/backoff, download naming):

```bash
cd android
./gradlew testDebugUnitTest
```

CI (GitHub Actions) builds the Rust server for Linux x86_64 and arm64, macOS arm64, Windows x86_64 and Android (NDK, arm64) — each with the Rust test suite where the platform supports it, and the Linux job additionally runs the black-box integration probe — plus the **android** app job (debug APK, `testDebugUnitTest`, signed release APK when signing secrets are configured). Release assets are published on `v*` tags.

The web/Android feature-parity matrix — every cell verified against the source, with accepted gaps — lives in [docs/FEATURE-PARITY.md](docs/FEATURE-PARITY.md). Architecture is described in [docs/ARCHITECTURE.md](docs/ARCHITECTURE.md).

Project layout:

```text
server-rs/         Rust server (the server since v2.3.0)
  src/             HTTP engine, router, VFS, auth, QR, discovery
  tests/           Rust test suites (auth, HTTP, VFS)
web/               embedded HTML/CSS/JS (compiled into the server binary)
android/           Kotlin/Compose client
legacy-cpp/        archived C++23 server (v2.2.3 and earlier; not built)
docs/              screenshots
```

## License

MIT — see [LICENSE](LICENSE).

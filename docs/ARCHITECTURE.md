# AegisLAN — Architecture

How the system is put together, as the code stands today. For the threat
model and security properties see [SECURITY.md](../SECURITY.md); for the
HTTP API see [API.md](../API.md); for web/Android feature parity see
[FEATURE-PARITY.md](FEATURE-PARITY.md).

## Components

### Server (`server-rs/`, Rust, single binary)

The server was C++23 up to v2.2.3 and is Rust since v2.3.0 — a
behaviour-identical port, verified at full parity (43/43) against the
C++ server with the C++ project's own black-box harness, and benchmarked
even with it (`server-rs/BENCHMARK.md`). The C++ sources are archived
under `legacy-cpp/`; the last buildable C++ state is the `cpp-final`
branch (and tag `v2.2.3`). See `docs/MIGRATION-v2.3.0.md`.

| File | Responsibility |
| --- | --- |
| `src/main.rs` | Entry point: CLI, startup CSPRNG self-test (fail-closed), banner/startup card, terminal QR, signal handling |
| `src/config.rs` | `ServerConfig`, CLI parsing (`parse_cli_args`), security modes, size/port parsing |
| `src/http.rs` | Listening socket, poll-based accept loop, worker-thread pool, bounded HTTP request parsing |
| `src/router.rs` | Routing, `/api/*` handlers, auth gates, rate limiting, server identity (`instance_id`/`sid`), pairing-payload construction |
| `src/auth.rs` | `AuthManager`: PIN auth, hash-keyed sessions, pairing tickets, per-IP rate limiters, CSPRNG seam |
| `src/vfs.rs` | `SafeVfs`: pinned-root filesystem jail (`openat`/`O_NOFOLLOW`), atomic uploads, staging sweep |
| `src/qr.rs` | QR matrix (`qrcode` crate; versions 1–6, ECL L) with hand-ported terminal/SVG rendering |
| `src/discovery.rs` | UDP discovery responder (port 53539) |
| `src/logger.rs`, `src/netutil.rs`, `src/util.rs`, `src/assets.rs` | Audit/security logging, LAN interface enumeration, shared helpers incl. SHA-256, embedded web assets |

The web UI (`web/`: `index.html`, `app.css`, `app.js`, plus SVG /
manifest assets) is embedded into the binary at build time with
`include_bytes!` (registry in `src/assets.rs`, drift-guarded by
`tools/check_rust_web_assets.py`); there is no asset directory to
deploy and no runtime dependency beyond libc/pthreads.

The vault root is not configurable: the process's working directory at
launch is the vault, pinned once via a root file descriptor.

### Web client (`web/app.js`)

Single-page file manager served by the binary: list/grid browsing, search,
drag-and-drop upload, previews, PIN unlock, QR display sheet, activity
console, and a health monitor (see Connectivity). It talks only to `/api`
on its own origin under a strict CSP (no external fonts, CDNs, or inline
script/style).

### Android client (`android/`, Kotlin / Jetpack Compose)

Single-activity Compose app. Key pieces:

- `AegisViewModel.kt` / `AppUiState.kt` — UI state and the `HealthMonitor`.
- `data/ApiClient.kt` — OkHttp API client; bearer token in the
  `Authorization` header only, never in a URL; `X-AegisLAN: 1` on mutations.
- `data/Pairing.kt` — pure-Kotlin parsing of scanned QR payloads.
- `data/Downloads.kt` — `DownloadStore`, the persistent-download writer.
- `data/Connectivity.kt` — pure connectivity primitives (failure
  classification, states, backoff).
- `data/LanDiscovery.kt` — UDP broadcast discovery.
- `data/TokenStore.kt` — AES-256-GCM token storage in the Android Keystore.
- `ui/theme/Theme.kt` — Aegis Workstation tokens mapped onto Material 3.
- `ui/screens/` — Connect/scanner, vault (Files/Activity/Downloads/Settings tabs).

## Pairing protocol (v1)

### Payload format

```
aegislan://pair?v=1&url=<pct-encoded base URL>&t=<ticket>&sid=<sid>[&n=<name ≤20B>]
```

- `v=1` is required; an unknown version is rejected ("update the app") and
  never partially interpreted.
- `t` is 22 base64url characters encoding 16 CSPRNG bytes. It is never the
  PIN and never a session token.
- `sid` is the first 8 lowercase hex characters of the server's
  `instance_id` (16 CSPRNG bytes, hex, generated per startup, exposed
  unmasked in `GET /api/info` and in the UDP discovery response).
- `n` is an optional, untrusted display name, dropped first if the payload
  would exceed the QR encoder's 134-byte budget. If it still does not fit
  (e.g. an IPv6 URL), the server emits the legacy URL-only QR instead —
  never a truncated v1 payload, never a silent failure.

### Endpoints

| Endpoint | Role |
| --- | --- |
| `POST /api/pair/ticket` | Authenticated only. Mints a ticket and returns the full payload + `expires_in: 300`. The only HTTP mint path. |
| `POST /api/pair` | Redeems `{ticket, sid}` (with `X-AegisLAN: 1`) for a normal session token + cookie. Errors: `PAIR_TICKET_INVALID` (unknown/expired/consumed — indistinguishable), `SERVER_MISMATCH`, `RATE_LIMITED` (429), `AUTH_UNAVAILABLE` (503, CSPRNG failure). |
| `GET /api/qr.svg` | Authenticated viewers get a pairing-payload QR (v2.2.2); unauthenticated viewers get a URL-only QR. Ticket QRs are never served unauthenticated. |
| Terminal QR | Minted by the server itself in `main.cpp` via `Router::build_pair_payload()`; reprinted with a fresh ticket every 240 s while the server runs (v2.2.2), since a ticket dies after 300 s and one use. |

### Lifecycle

Mint (server display surface or authenticated endpoint) → scan → client
pre-checks `sid` against `GET /api/info` and aborts without sending the
ticket on mismatch → `POST /api/pair` → session issued through the same
code path as PIN auth → client re-checks `instance_id` after auth.
Tickets live 300 s, at most 4 are live (oldest evicted), the first
redemption attempt that matches consumes the ticket, and storage is
hash-only: `SHA-256(server_secret ‖ ticket)`, where `server_secret` is 32
in-memory-only CSPRNG bytes. Redemption has a dedicated per-IP rate
limiter (5 failures / 60 s → 60 s lockout), independent of the PIN limiter.
The client never persists the ticket.

### Legacy fallback

A bare `http(s)://…` payload (old QRs, `/api/qr.svg`) keeps the original
flow: the scanner fills the URL field and the user enters the PIN, which
is exchanged via `POST /api/auth`. PIN fallback also remains the recovery
path for any ticket failure (expired, consumed, mismatched): the Connect
screen returns with the URL pre-filled and the PIN field focused.

## Download architecture

### Android — persistent, in-app

Downloads are an explicit save operation, separate from preview/open:

- Destination is the public `Download/AegisLan` folder. On API 29+ the
  file is inserted into the MediaStore Downloads collection with
  `RELATIVE_PATH="Download/AegisLan"` and `IS_PENDING=1` while streaming;
  the flag is cleared on success and the row is deleted on any failure or
  cancel, so no partial file is ever visible. On API 26–28 a legacy path
  under the public Downloads directory is used (with
  `WRITE_EXTERNAL_STORAGE` capped at `maxSdkVersion=28`).
- Transfer stays in-app through `ApiClient.downloadTo(sink, onProgress)` —
  deliberately **not** Android DownloadManager, which would persist bearer
  headers in the system downloads database.
- Each download is a cancellable job tracked as a `DownloadItem` (id, name,
  progress, status, content Uri, error) in the Downloads tab, with
  cancel/retry and open/share acting on the persisted content Uri.
  Duplicate names get an app-level `(n)` suffix / MediaStore dedup — never
  a silent overwrite.
- Preview/open is a different path (`openExternally()`): it also goes
  through the persistent download, then hands the content Uri to Android;
  the old cacheDir/FileProvider download flow is removed.

### Web — browser-managed

The web client downloads via a plain anchor to
`GET /api/file?…&download=1`. The browser's download manager owns the
destination, progress and history; nothing persists in-app by design
(a browser page cannot write to a managed folder). See the accepted gaps
in FEATURE-PARITY.md.

Server side, both clients use the same endpoint with single-Range and
ETag/conditional support.

## Connectivity model

Ground truth on both platforms is a real `GET /api/info` health probe —
never `navigator.onLine` / OS connectivity alone (those only trigger a
sooner probe).

### Android

Single owner: the ViewModel's `HealthMonitor`. Every network result is
classified before any UI string exists: `Ok / Http401 / Http5xx / Timeout /
Unreachable / NoNetwork` (implemented as `FailureKind` in
`data/Connectivity.kt`). Resting states (`ConnectionState`): `Disconnected,
Connecting, Restoring, Connected, Checking, Reconnecting,
ServerUnavailable, NetworkUnavailable, AuthExpired, AuthRequired`.
`ServerRestarted` is a transient one-shot notice, emitted when a probe
sees `instance_id` change, not a resting state. Reconnect probes back off
1 s → 2 s → 4 s → 8 s → 15 s → 30 s (capped) plus deterministic jitter.

### Web

`probeHealth()` in `app.js` drives `setConnection()` through
`online / checking / offline`, with the same backoff-style re-probing,
an offline banner, and stale marking of the file area.

### Invariants (both platforms)

- The session token is cleared **only** on a confirmed
  `AuthExpired`/`AuthRequired` (HTTP 401) — never on a transport failure.
- The current listing is never blanked on failure: it is kept on screen
  and flagged stale.
- Mutations are blocked, with a reason, while not Connected.
- A 401 means the server is reachable; it never marks the client offline.

## Security model (summary)

Full detail in [SECURITY.md](../SECURITY.md). In one paragraph: pinned-root
`openat`/`O_NOFOLLOW` filesystem jail; Host allow-list, `X-AegisLAN: 1`
CSRF gate plus Origin/`Sec-Fetch-Site` checks, per-IP rate limiting, and
strict CSP; fail-closed CSPRNG everywhere (server refuses to start, auth
returns 503 — no fallback); hash-keyed sessions and pairing tickets;
atomic staged uploads with a 409-on-existing overwrite policy and a
background staging sweep; active content served as attachments. Transport is
plain HTTP by design — the trust boundary is the LAN.

Startup never walks the vault (v2.2.2): `SafeVfs::create()` only opens the
root, and both whole-vault walks — the staging sweep and the `/api/info`
census — run on background threads once the listener is up (the sweep also
skips staging files younger than a minute, so it cannot delete a live
upload's staging file). `/api/info` reports `summary_pending` until the
first census lands instead of blocking on the walk.

## Windows port

The Rust server builds and runs natively on Windows (MSVC, CI job
**server-windows**) from the same sources — no fork. It reproduces
the design of the C++ server's v2.2.0 Windows backend (archived under
`legacy-cpp/`) behind the same two seams:

* `server-rs/src/plat.rs` — the platform seam (the counterpart of
  `legacy-cpp/src/plat_compat.hpp`): a unified handle word (`RawFd`),
  sockets (`SOCKET` vs fd, `closesocket`, WSAStartup, WSA error →
  errno mapping), `WSAPoll` vs `poll(2)`, a pollable wake channel
  (POSIX pipe vs a loopback TCP socket pair, since Win32 pipes cannot
  be polled with sockets), `pread` vs `ReadFile`+`OVERLAPPED`, and
  `sendfile` vs a 64 KiB read+send streaming loop on Windows (same
  offset/partial-send contract; `TransmitFile` was deliberately not
  used — the loop is simpler to prove correct).
* Per-module backends behind cfg gates: `vfs/backend_unix.rs`
  (openat/O_NOFOLLOW chain) / `vfs/backend_win.rs` (NT
  handle-relative chain), and `netutil.rs` (getifaddrs vs
  GetAdaptersAddresses, same primary-interface selection). Shared VFS
  logic (validation, decoding, MIME, census) lives once in
  `vfs.rs`. The NT entry points are declared locally and linked
  against ntdll, exactly as the C++ backend declared them;
  `windows-sys` covers the Win32 surface (Winsock, IpHelper,
  console, file IO).

### Windows VFS invariants

The Windows VFS backend (`vfs/backend_win.rs`) reproduces the
pinned-root jail with the NT handle model instead of dirfd/openat:

* the vault root is held open as a `HANDLE` for the object's lifetime;
* every component is opened with `NtCreateFile` whose
  `OBJECT_ATTRIBUTES.RootDirectory` is the parent directory's HANDLE and
  whose name is a single validated component — the kernel resolves the
  name inside the already-open directory, the exact dirfd guarantee;
* every open passes `FILE_OPEN_REPARSE_POINT` and the opened handle's
  `FileAttributeTagInformation` is checked, so symlinks and junctions are
  opened as themselves and refused (`SymlinkBlocked`), never followed —
  the `O_NOFOLLOW` + `fstat` race profile, verified by the Windows
  tests in `server-rs/tests/vfs_windows_tests.rs` (outside-file
  symlink, directory symlink, `mklink /J` junction — including as an
  intermediate path component — delete-tree-with-junction, upload
  onto a symlink target, and Bengali/Unicode filename round-trips,
  all created for real and refused on the Windows CI runner);
* rename is `NtSetInformationFile(FileRenameInformation)` relative to
  the parent handle with `ReplaceIfExists` carrying the caller's choice,
  so NOREPLACE stays atomic like `renameat2(RENAME_NOREPLACE)`; deletes
  open relative with `DELETE` access and set
  `FileDispositionInformation` on the handle;
* enumeration is `NtQueryDirectoryFile` on the directory HANDLE (no path
  globs), and every name is classified by a handle-relative open;
* filenames cross the boundary as UTF-8 ↔ UTF-16 through the W/NT APIs
  only — the ANSI codepage is never involved, so Bengali/Unicode names
  survive intact.

CSPRNG on Windows is `BCryptGenRandom` (via the `getrandom` crate),
fail-closed exactly like the POSIX contract (any failure aborts
PIN/token generation and startup). Shutdown is
`SetConsoleCtrlHandler` → the wake channel → the accept loop, so
Ctrl+C stops the server as cleanly as SIGINT/SIGTERM via signalfd do
on POSIX. One documented semantic delta: name matching follows the
volume's case rules (NTFS is normally case-insensitive), where Linux
is case-sensitive; escape behaviour is identical.

**Documented delta vs POSIX:** name matching follows the volume's case
rules (NTFS is normally case-insensitive), where Linux is case-sensitive.
Nothing in the escape class differs: `..`, absolute paths and
symlink/junction escapes are rejected identically (validation first, the
handle chain second).

## Testing overview

| Suite | What it covers | How to run |
| --- | --- | --- |
| Rust server suites (`server-rs/tests/`: auth, HTTP, VFS) | PIN/session/ticket logic incl. the CSPRNG seam, HTTP parser/ranges, VFS confinement incl. symlink-escape cases | `cargo test --release` in `server-rs/` |
| Server integration probe (`legacy-cpp/tests/integration.sh`) | Boots a real server and probes the HTTP API end to end (written for the C++; run against the Rust binary via `AEGISLAN_BIN`) | `AEGISLAN_BIN=<binary> bash legacy-cpp/tests/integration.sh` |
| Android unit tests (`android/app/src/test/`) | `PairingParseTest`, `ConnectivityTest`, `DownloadNameTest` | `cd android && ./gradlew testDebugUnitTest` |

CI (`.github/workflows/ci.yml`) jobs: **server** (Rust release build,
Rust test suite, web-asset registry guard, the black-box integration
probe against the Rust binary), **android** (debug APK, unit tests,
signed release APK when signing secrets are configured; otherwise a
debug-signed APK is staged), **server-linux-arm64**, **server-macos**,
**server-android-ndk** (all Rust builds of the same `server-rs/`
sources) and **server-windows**. Tags matching `v*` additionally run
the **publish** job. There are no local-only gates: what CI runs is
exactly the table above. (The archived C++ suites under
`legacy-cpp/tests/` still run on the `cpp-final` branch's history;
they are not part of this pipeline.)

## Design system — "Shelf" (v2.2.0)

One design language, two implementations, shipped in v2.2.0 (replacing
"Aegis Workstation" v1):

- **Web:** CSS custom properties at the top of `web/app.css` —
  warm paper light theme (`--bg #F6F0E4`, rail `#EFE4C9`) and warm
  charcoal-brown dark theme (`--bg #1D140D`, rail `#150E08`), designed
  separately rather than inverted. Kiln-clay accent (`#A84A12` light /
  `#F0924C` dark) is reserved for **actions only** (buttons, active-nav
  indicator, selection, progress, focus rings).
- **Android:** `ui/theme/Theme.kt` — the only place hex values live —
  the same tokens mapped onto Material 3 roles, plus a `ShelfPalette`
  composition local for the plank/ledge/docked-bar tokens.

Binding rules (both platforms):

- **Status is typography, never colour.** Connection and transfer
  states are shown as neutral wording ("Ready · Session secure",
  "Out of reach · Last seen …", "Done · 240 MB"). There are no coloured
  status dots, pills or status words anywhere in either client.
- **No gradients, glass, backdrop-filter or glows in chrome**; every
  surface fully opaque (the modal scrim is the only translucency, with
  no blur behind it).
- **Folders are covers on a ledge**, with a fan of preview plates;
  files live in one continuous list with hairline dividers (never
  per-row cards); multi-select actions dock to the bottom edge.
- Radii and spacing follow the prototype token set; motion respects
  reduced-motion settings; touch targets ≥ 44 px web / ≥ 48 dp Android.

### Logo (v2.2.3)

One mark everywhere: the three book spines on a plank (the in-app
`BrandMark`). The master vector is **`docs/logo.svg`** — change it
there first. Derivatives: `web/logo.svg` + `favicon.svg`
(same file, plus PNG fallbacks `favicon-32.png`,
`apple-touch-icon.png`, `icon-192.png`, all embedded through
`tools/embed_web.py` and byte-verified in CI), and the Android
adaptive icon (`res/drawable/ic_launcher_foreground.xml`, same
geometry on `@color/ic_launcher_background` `#1D140D`, with
`ic_launcher_foreground_mono.xml` for themed icons and the transfer
notification small icon). Presentation colours are the Shelf dark
header's: clay `#F0924C`, cream `#F7EBD8`, tan `#BFA27C`, plank
`#7A4E24` on `#1D140D`.

### Embedded fonts (both clients, no external requests)

Custom fonts are embedded locally — nothing is fetched from a font
CDN, and the CSP (`font-src 'self'`) is unchanged:

| Role | Family | Web | Android |
| --- | --- | --- | --- |
| Display / serif | Fraunces (OFL) | WOFF2 in `web/fonts/` | static TTFs in `res/font/` |
| UI / body | Instrument Sans (OFL) | WOFF2 | static TTFs |
| Mono (addresses, PIN) | IBM Plex Mono (OFL) | WOFF2 | static TTF |
| Bengali fallback | Hind Siliguri (OFL) | WOFF2, `unicode-range: U+0980–09FE` | static TTFs |

- **Serif contract:** Fraunces is used only for screen titles,
  folder/cover names, the server/vault name, and connect/empty-state
  headlines. Everything else is Instrument Sans; figures are tabular.
- **Web embedding:** `tools/embed_web.py` embeds text assets as raw
  strings and binary assets (the WOFF2s) as byte arrays behind the same
  `web::Asset` string_view interface, served same-origin under
  `/assets/fonts/` by a prefix route in `router.cpp`.
  `tools/test_web_assets.py` proves in CI that every embedded font is
  byte-identical to its source file (SHA-256). Web total: 309,888 B.
- **Android embedding:** the ten static TTFs live in
  `android/app/src/main/res/font/` with family XMLs, wired into
  `AegisTypography` in `Theme.kt`. Bengali runs are routed to Hind
  Siliguri by the `ShelfText` wrapper in `ui/theme/Fonts.kt`
  (Compose `FontFamily` is weight-keyed, not script-keyed), unit-tested
  in `ShelfTextTest`. Android total: 500,540 B.
- **Licences:** each family's OFL text ships with the fonts —
  `web/fonts/licenses/` on the web (also served by the binary)
  and `android/app/src/main/assets/licenses/` in the app. See
  `docs/FONTS.md` for sources and versions.

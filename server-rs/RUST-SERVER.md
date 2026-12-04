# AegisLAN server — Rust (the main server since v2.3.0)

A complete Rust reimplementation of the C++ AegisLAN server at v2.2.3,
developed on the `rust-server` branch and promoted to the main server
in v2.3.0 (the C++ tree is archived under `legacy-cpp/`; see
`docs/MIGRATION-v2.3.0.md`). The parity bar: the existing Android app
and the embedded web UI work against this server unchanged. The
contract is `API.md` plus the C++ behaviour at `d84d322`; where API.md
and the code disagreed, the code won (see "Known deltas").

Build (CI only, per project rule): `cargo build --release` in the main
GitHub Actions CI (`.github/workflows/ci.yml`). Tests:
`cargo test --release` plus the C++ black-box harness
(`legacy-cpp/tests/integration.sh`, parameterised by `AEGISLAN_BIN`)
run against the Rust binary in the same job.

## Architecture

Mirrors the C++ design deliberately, so the benchmark compares
implementations, not frameworks:

- std threads + a hand-rolled HTTP/1.x layer on raw sockets
  (`src/http.rs`): poll-based accept loop, fixed worker pool
  (default 8), connection queue cap 256 with the verbatim 503
  QUEUE_FULL response, keep-alive (max 100 requests/connection), no
  chunked encoding, no pipelining.
- Pinned-root fd + `O_NOFOLLOW` openat chain for every filesystem
  operation (`src/vfs.rs`) — the same confinement invariant as the C++:
  neither `..` segments nor symlinks in any component can escape.
- Downloads stream with `sendfile(2)`; uploads stage to
  `.aegislan_tmp_<32 hex>` in the target directory and commit via
  fdatasync + `renameat2(RENAME_NOREPLACE)`.
- Auth (`src/auth.rs`): plaintext PIN compared in constant time
  (exactly like the C++ — no KDF by design), session tokens and pairing
  tickets stored only as SHA-256 keys, two independent per-IP lockout
  limiters (5 failures / 60 s → 60 s lockout).
- All randomness is fail-closed CSPRNG (`getrandom`); there is no time
  or weak fallback anywhere. Startup refuses to run without entropy.

## Crates (complete list — everything else is std/hand-rolled)

| Crate | Why |
|---|---|
| `getrandom` 0.3 | The fail-closed CSPRNG. Hand-rolling getrandom(2) retry/partial-read semantics across platforms is exactly the kind of code that must not be improvised in a security-critical path. |
| `sha2` 0.10 | SHA-256 for session-token and pairing-ticket storage keys. A hand-rolled SHA-256 would be reckless. |
| `libc` 0.2 | syscall surface the port genuinely needs: openat/fstatat/sendfile/signalfd/getifaddrs/poll. The C++ uses the same syscalls directly. |
| `qrcode` 0.14 | QR module matrix generation (byte mode, EC level L, versions 1–6 — the same envelope as the hand-rolled C++ encoder). Terminal and SVG rendering are hand-ported to match `qr.cpp` byte-for-byte given the matrix. |
| `jni` 0.21 (Android targets only) | The JNI bridge for in-app hosting (v2.4.0). Hand-declaring the JNIEnv vtable would be exactly the reckless kind of FFI this table exists to avoid; the crate is compiled only for `cfg(target_os = "android")` and never reaches the desktop/Termux binaries. |
| `windows-sys` 0.59 (Windows only) | Winsock2 / IP Helper / console bindings for the Windows backend; the NT VFS calls are hand-declared in `vfs/backend_win.rs`. |
| `eframe`/`egui` 0.29 (`gui` feature, desktop only) | The desktop GUI window (v2.5.0). Chosen over any webview stack (Tauri/wry/WebKit) because it is pure Rust with an OpenGL (glow) backend: the deliverable stays ONE portable binary with no system webview dependency. Pinned to the `glow` + `x11` features; egui's bundled fonts remain only as a glyph fallback behind the embedded Shelf fonts. |
| `rfd` 0.15 (`gui` feature, desktop only) | The native folder picker in the Host tab (GTK3 on Linux, AppKit on macOS, common dialogs on Windows). Hand-rolling three platform pickers would be exactly the kind of platform FFI this table exists to avoid. |

No web framework (no axum/actix/tokio), no async runtime, no serde —
JSON is built and parsed by hand exactly as the C++ does, so field
order and error strings match byte-for-byte.

## In-app hosting (v2.4.0): the server as a library

The same server also ships as `libaegislan_server.so` inside the
Android APK, so the phone can host a vault with no Termux involved.
Three thin layers, no forked logic:

- `src/host.rs` — `HostedServer`: the binary's wiring (VFS, auth,
  router, HTTP server, background census, UDP discovery) minus the
  terminal UI and process signals. Shutdown goes through the server's
  own stop handle — the same path the Windows console handler uses.
- `src/ffi.rs` — a small C ABI (`aegis_start` / `aegis_status` /
  `aegis_pair_payload` / `aegis_stop` / `aegis_free_string`),
  panic-guarded and null-tolerant. Status crosses the boundary as
  the flat JSON object the Kotlin parser expects.
- `src/jni_api.rs` — Android-only JNI bridge
  (`com.aegislan.app.hosting.NativeServer`) holding the single live
  handle in a process-global slot; the app hosts one vault at a time.

The crate builds as `rlib + cdylib`; CI cross-builds the .so for
arm64-v8a and armeabi-v7a with the NDK r27 toolchain, verifies the
exported JNI/C-ABI symbols, and the Android job verifies the right
.so lands in each split APK. `tests/host_tests.rs` drives the C ABI
end-to-end on desktop CI (health, status, full pairing redemption,
embedded web UI, port-conflict contract).

## Desktop GUI (v2.5.0): one binary, two faces

`aegislan --gui` (or `aegislan gui`, only as the first argument)
opens a desktop window; every other invocation is the headless
server, byte-for-byte the behaviour scripts and Termux rely on. The
GUI lives in `src/gui/` behind the `gui` cargo feature and a
`not(target_os = "android")` gate: the desktop release jobs build
with `--features gui`, the Android .so and the Termux/android-server
binary never compile it (their `--gui` answers with a clear
"headless build" line instead).

- **Host tab** — folder field + native picker (`rfd`), port field,
  Start/Stop driving the SAME `HostedServer` (`src/host.rs`) the
  Android app embeds; while hosting it shows the LAN addresses, the
  PIN (grouped, copyable), the pairing QR rendered in-window from
  the server's own pair payload on the shared 240 s refresh cadence,
  and a log pane fed from the server's audit ring (the hosted
  logger is stdout-quiet, so the ring — via the additive
  `HostedServer::recent_audit` — is where its lines live).
- **Connect tab** — address + PIN sign-in against the real
  `/api/info` + `/api/auth` endpoints over a small hand-rolled HTTP
  client (two calls do not justify an HTTP client crate), a LAN
  search that speaks the server's own UDP discovery protocol as a
  client (broadcast to 255.255.255.255 and each interface's
  broadcast address; replies parsed with the server's flat-JSON
  parser, deduped by sid), and an "Open in browser" hand-off —
  the full file manager stays the embedded web UI; no file browser
  is rebuilt in egui.
- **Design** — the Shelf language: warm paper `#F6F0E4`, charcoal
  `#1D140D`, clay `#A84A12` for actions only, status by wording and
  typography (no coloured dots or status words). Fonts are the
  app's own embedded TTFs, `include_bytes!` from the Android res
  tree (Fraunces 600 display, Instrument Sans UI, IBM Plex Mono for
  PIN/addresses, Hind Siliguri as Bengali fallback). The window
  icon is rasterised procedurally from the master logo geometry in
  `docs/logo.svg`; the QR is a texture built from the `crate::qr`
  module matrix.
- **Robustness** — on Linux with neither DISPLAY nor
  WAYLAND_DISPLAY set, `--gui` prints a plain "GUI unavailable"
  line to stderr and exits 1 (CI asserts this against the release
  binary); on Windows the GUI detaches from its console
  (`FreeConsole`) so installer shortcuts open a window, not a
  console; closing the window stops the hosted server in-process.

Installers (CI-built, additive to the portable archives):
`aegislan_2.5.0_amd64.deb` / `_arm64.deb` (dpkg-deb staging in the
Linux jobs; `/usr/bin/aegislan`, a `.desktop` entry launching
`aegislan --gui`, hicolor icons; `Depends` derived in CI from the
binary's direct NEEDED sonames mapped to their owning packages),
`aegislan-windows-x86_64-setup.exe` (Inno Setup,
`packaging/windows/aegislan.iss`; Program Files, Start Menu +
optional desktop shortcut to the GUI, uninstaller), and
`aegislan-macos-arm64.dmg` (a real `AegisLAN.app`: the binary plus
a thin launcher — `packaging/macos/launcher.c` — as
CFBundleExecutable that execs it with `--gui`, so the CLI's
no-args-in-a-terminal behaviour is untouched; `.icns` generated in
CI from the web PNGs via sips/iconutil; drag-to-Applications DMG
via hdiutil). Both the Windows installer and the macOS bundle are
UNSIGNED — no certificate exists; SmartScreen/Gatekeeper warnings
are stated in the release notes.

## Feature-parity checklist

Every endpoint/behaviour from API.md + the C++ router, with its test
coverage. Tests: **[RS]** = Rust suite (`cargo test`), **[BB]** = the
C++ black-box harness run against the Rust binary in CI.

### Endpoints

| # | Endpoint / behaviour | Implemented | Tested |
|---|---|---|---|
| 1 | `GET /healthz` (any method) | ✅ | [BB] via /api/health flow |
| 2 | `GET /api/health` (+ uptime_sec) | ✅ | [RS][BB] |
| 3 | `GET /api/info` — full field order, instance_id/sid, locked-view masking, urls | ✅ | [RS][BB] |
| 4 | `GET /api/info` census — background worker, 60 s cache, `summary_pending` + `summary:null`, exact counts | ✅ | [RS][BB] (18k-file case) |
| 5 | `GET /api/session` | ✅ | [BB] |
| 6 | `POST /api/auth` — PIN, Set-Cookie verbatim, 401 BAD_PIN / 429 + Retry-After / 503 AUTH_UNAVAILABLE | ✅ | [RS][BB] |
| 7 | `POST /api/logout` — revoke + cookie clear, always `{"ok":true}` | ✅ | [BB] |
| 8 | `POST /api/pair/ticket` — authenticated-only mint in every mode, `expires_in:300` | ✅ | [RS][BB] |
| 9 | `POST /api/pair` — sid check FIRST (SERVER_MISMATCH, ticket not consumed), single-use redeem, replay → PAIR_TICKET_INVALID | ✅ | [RS][BB] |
| 10 | Pair payload v1 — `aegislan://pair?v=1&url=&t=&sid=`, 20-byte name truncation, 130-byte cap, legacy URL fallback | ✅ | [BB] |
| 11 | `GET /api/list` — dirs-first + case-insensitive sort, 10000 cap + truncated flag, parent path | ✅ | [RS][BB] |
| 12 | `GET /api/search` — BFS, depth 8, 8000 visited / 200 results caps | ✅ | [BB] |
| 13 | `GET /api/file` — sendfile download, ETag `"<hex size>-<hex mtime>"`, If-None-Match (list/weak/*), If-Modified-Since precedence, If-Range | ✅ | [RS][BB] |
| 14 | Range — valid → 206 + Content-Range; unsatisfiable → 416; garbage/multi-range → 200 full body | ✅ | [RS][BB] |
| 15 | Content-Disposition — active-content always attachment, RFC 5987 filename* | ✅ | [BB] |
| 16 | `GET /api/preview` — 256 KiB cap, textual-MIME gate (415 NOT_TEXT), NUL → 415 BINARY_FILE, sanitize_utf8 | ✅ | [BB] |
| 17 | `PUT /api/file` — 411 without Content-Length, 413 over limit, staging + commit, 409 ALREADY_EXISTS, overwrite=1 replace, deadline + streaming errors, 201 (incl. the root `"//name"` path quirk) | ✅ | [RS][BB] |
| 18 | `POST /api/mkdir` — 201 + created path | ✅ | [BB] |
| 19 | `POST /api/rename` — no-replace, 409 on existing destination | ✅ | [BB] |
| 20 | `DELETE /api/entry` — confirm=1 required, recursive two-phase delete | ✅ | [RS][BB] |
| 21 | `GET /api/logs` — authenticated-or-open-rw gate, limit parsing (stoi semantics, ≤200), oldest-first ring order | ✅ | [BB] |
| 22 | `GET /api/qr.svg` — authenticated → fresh pairing payload; anonymous → bare URL only; SVG format identical | ✅ | [BB] |
| 23 | Static assets — all 21 embedded assets, byte-identical served bytes (same `server/web/` files + the embedder's trailing-newline rule), FNV-1a ETag + exact-match 304 | ✅ | [BB] (shell + fonts load) |
| 24 | 404 handling — HTML 404 page for web paths, JSON for unknown API (`Unknown API endpoint`) | ✅ | [RS][BB] |
| 25 | Method rules — per-endpoint 405 messages, OPTIONS/TRACE/CONNECT fall-through | ✅ | [BB] |

### Cross-cutting behaviour

| # | Behaviour | Implemented | Tested |
|---|---|---|---|
| 26 | Global pipeline order: Host gate (421 BAD_HOST) → global rate limit (300/400 bucket, 100/s) → CSRF gate (403) → route | ✅ | [RS][BB] |
| 27 | CSRF: `X-AegisLAN: 1`, Origin-vs-Host, Sec-Fetch-Site | ✅ | [RS][BB] |
| 28 | Security modes: balanced / read-only / locked / open-rw predicates (read/write auth matrix) | ✅ | [RS][BB] |
| 29 | Token extraction: Bearer (case-insensitive, trimmed) before `aegislan_token` cookie | ✅ | [BB] |
| 30 | Sessions: 64-hex tokens, SHA-256-keyed, 86400 s TTL, 64-session cap with earliest-expiry eviction, no sliding renewal | ✅ | [RS] |
| 31 | PIN: 6-digit CSPRNG with rejection sampling; custom `--pin` 4..32 chars; lockout semantics incl. blocked-attempts-not-counted | ✅ | [RS] |
| 32 | Tickets: 16 bytes → 22-char base64url, SHA-256(secret‖ticket) storage, 300 s TTL, max 4 live (oldest evicted), consume-before-session-issuance | ✅ | [RS] |
| 33 | VFS confinement: dot-segment/backslash/control rejection, hidden + staging-prefix rules, symlink refusal in every op (open/list/upload/rename/delete incl. tree delete) | ✅ | [RS][BB] |
| 34 | Upload staging sweep (stale > 60 s only) on a background thread after listen; census off the boot path (v2.2.2 frozen behaviour) | ✅ | [RS][BB] |
| 35 | HTTP parser: 16 KiB head cap, 4096 request line, 48 headers, duplicate merge, conflicting Content-Length rejected, any Transfer-Encoding rejected, HTTP/1.0+1.1 only | ✅ | [RS] |
| 36 | Response writing: header order, both CSP variants, default security headers, `Server: AegisLAN/2.2.3`, download deadline max(120 s, len/32 KiB/s) | ✅ | [BB] |
| 37 | Stats counters (requests/bytes/uploads/downloads/errors/auth_failures/blocked) + audit ring (200 entries, sequential ids) feeding /api/logs | ✅ | [BB] |
| 38 | Logger: human + JSON formats, padded level labels, ANSI colour palettes, sanitize caps | ✅ | manual diff vs C++ formats |
| 39 | UDP discovery: port 53539, exact magic, 40/s token bucket, fixed response JSON | ✅ | code-parity (no automated probe in either suite) |
| 40 | Terminal: banner, startup card, PIN print, pairing QR + 240 s reprint thread, quiet mode prints only the URL, JSON-logs mode | ✅ | manual run |
| 41 | CLI: every flag from `--help` (port/host/threads/max-upload/allow-host/no-discovery/no-scan/show-hidden/pin/read-only/lock/open-rw/no-banner/no-qr/no-color/quiet/log-level/json-logs), exit 2 on parse error, `--version` | ✅ | [BB] (harness boots with flags) |
| 42 | Graceful shutdown via signalfd; stop line with uptime/requests/bytes/uploads/errors | ✅ | [BB] (harness restarts the server) |
| 43 | Fail-closed CSPRNG: startup self-test + AuthManager entropy latch + Router identity check; refusal exits 1 | ✅ | [RS] (seam test) |

**Totals: 43 items — 43 implemented, 0 missing.** Test coverage:
every item is covered by the Rust suite, the black-box harness, or both,
except #38/#39/#40 which are verified by format-level parity review
(the same coverage the C++ side has for them).

## Known deltas (deliberate, documented)

1. **QR mask selection** — the C++ encoder implements penalty rules
   1/2/4 only; the `qrcode` crate implements the full standard rule
   set. For some payloads the chosen mask (and thus the module matrix)
   can differ from the C++ output. The encoded payload is identical and
   both renderings scan identically; the SVG/terminal formats match.
2. **Non-UTF-8 file names** — the C++ passes name bytes through
   opaquely; the Rust port lossy-converts non-UTF-8 names for display
   (the underlying file operations still address the real entries via
   the directory walk in listings generated by the server itself).
   Vaults with non-UTF-8 names are an edge the Android/web clients
   cannot round-trip either.
3. **Platform scope** — the port was written for Linux (the benchmark
   platform). For v2.3.0 the handful of Linux-only spellings gained
   cfg-gated macOS/Android equivalents (errno cell, renameatx_np,
   F_FULLFSYNC, accept/pipe/socket flag shims, BSD sendfile, sigwait
   self-pipe), so the same sources build for Linux x86_64/arm64,
   macOS arm64 and Android-NDK arm64. **Windows backend (v2.3.0):**
   `src/plat.rs` carries the Winsock seam (WSAPoll, loopback wake
   pair, ReadFile+send streaming, BCryptGenRandom via `getrandom`),
   `src/vfs/backend_win.rs` reproduces the archived C++ backend's NT
   handle-relative confinement (per-component reparse checks —
   symlink and junction escapes are created for real and refused by
   `tests/vfs_windows_tests.rs` on the Windows CI runner), and
   `netutil.rs` enumerates interfaces via GetAdaptersAddresses. The
   one carried-over semantic delta: NTFS name matching follows the
   volume's case rules instead of POSIX case sensitivity.
4. API.md discrepancies resolved in the code's favour (same as C++):
   preview cap 256 KiB (not 512), pair-payload cap 130 bytes (not 134),
   /api/logs oldest-first (not newest-first), version 2.3.0.

## Benchmark

`BENCHMARK.md` (this directory) is produced by the `rust-benchmark`
workflow: both servers built from source in one job on one runner
(the C++ side from the `cpp-final` branch), fixtures created there,
full protocol with alternating order. See that file for the table,
methods, and verdict.

# Security Policy

AegisLAN is a local-network file server. It is designed for a trusted LAN and a small number of known users, not for exposure to the public internet.

## Reporting a vulnerability

Please **do not open a public issue** for a security problem. Use GitHub's private vulnerability reporting on the repository (Security → Advisories → Report a vulnerability), or contact the maintainer listed on the repository profile. Include:

- affected version or commit,
- a minimal reproduction (command, request, file layout),
- impact and any suggested fix.

You can expect an acknowledgement within a few days. Once a fix is available, the advisory will describe the issue and the fixed version.

## Supported versions

| Version | Supported |
| --- | --- |
| `1.x` | Yes |
| older / unversioned builds | No |

## Threat model

### In scope

- A remote attacker on the same L2/L3 network who can reach the HTTP port.
- Malicious files or filenames placed inside the vault (including symlinks, FIFOs, HTML/SVG/JS, oversized uploads).
- A malicious web origin attempting CSRF or DNS-rebinding style attacks against the server.
- Path traversal through plain, encoded or Unicode-confusable path input.
- PIN brute force and request flooding from a single address.
- Memory-safety bugs in the HTTP parser, router and VFS layer.

### Out of scope

- An attacker with local root/administrator access to the host.
- An attacker who can read the PIN or session token from the terminal, browser, or network.
- A compromised Android device or a malicious app with Keystore access.
- Denial of service by exhausting host resources beyond the server's own bounded buffers.
- Confidentiality of traffic on the LAN: AegisLAN speaks HTTP by design.

## Security properties

### Filesystem confinement

`SafeVfs` opens the vault root once at startup and keeps a directory file descriptor. Every operation resolves one segment at a time with `openat(parent, segment, O_NOFOLLOW | O_DIRECTORY | O_CLOEXEC)`. There is no `chroot`, no path-prefix comparison and no `realpath`-based check.

- `.` and `..` segments are rejected.
- Null bytes, backslashes, control characters and percent-encoded variants of them are rejected.
- Symlinks, FIFOs, sockets and device nodes are skipped in listings and refused on open.
- Hidden dotfiles are blocked unless `--show-hidden` is explicitly set.
- Upload names are validated as a single segment; staging files use a reserved prefix that clients cannot address.
- Deletions are recursive only below the pinned root and refuse symlinked directories.

### Uploads

Uploads are streamed to a random `O_EXCL | O_NOFOLLOW` staging file in the destination directory, limited by `--max-upload`, then `fsync`ed and committed with `renameat`. A disconnect or write error leaves no visible target file. Existing files are never partially overwritten.

**Overwrite policy:** an upload (or rename) whose target already exists is refused with `409 ALREADY_EXISTS` unless the client explicitly passes `overwrite=1` on the upload; the check is enforced atomically at commit time in the VFS (no check-then-rename window). **Staging sweep:** at startup the VFS recursively sweeps orphaned staging files left behind by crashed uploads — only regular files with the reserved staging prefix are unlinked, through the same `O_NOFOLLOW` `openat` chain, so confinement is unchanged; listings never expose the staging prefix.

### HTTP

- Request line ≤ 4096 bytes, headers ≤ 16 KiB and ≤ 48 fields, bodies bounded per endpoint.
- Header names are lowercased; duplicate/ambiguous framing is rejected.
- `Host` must match a bound interface address, `localhost`, the machine hostname, or an explicit `--allow-host` value. Otherwise the server returns `421 Misdirected Request`.
- State-changing requests require `X-AegisLAN: 1`; browser requests also pass an Origin / `Sec-Fetch-Site` same-origin check.
- The server sets a strict CSP without `unsafe-inline` for scripts or styles, plus `nosniff`, same-origin-only framing, referrer policy and a restrictive permissions policy.
- HTML, SVG and JavaScript files are served as attachments, not rendered in the vault origin.
- Range requests are single-range only; invalid ranges return `416`.
- PIN attempts and requests are rate-limited per client IP with a token bucket. Failed auth returns `429` with `Retry-After`.

### Sessions, CSPRNG and pairing tickets

- **Fail-closed CSPRNG.** Session tokens, the generated PIN, pairing tickets, the ticket-keying secret and the server `instance_id` are minted only from the OS CSPRNG (`csprng_bytes`). There is **no fallback** — no time-derived or otherwise predictable substitute exists in the code. A startup self-test plus the `AuthManager` entropy check run before any socket is opened: on failure the server refuses to start. If entropy fails later while issuing a session, auth fails closed with `503 AUTH_UNAVAILABLE` and no session is stored.
- **Hash-keyed session storage.** Session tokens are 256-bit random values with a 24-hour TTL. The server stores only `SHA-256(token)` as the session-map key; the raw token exists only in the client's cookie / `Authorization` header and in transit. Lookups compare hashes in constant time. The cookie is `HttpOnly` and `SameSite=Strict`.
- **Pairing tickets (QR auto-pairing).** The QR payload is `aegislan://pair?v=1&url=<pct-encoded base URL>&t=<ticket>&sid=<sid>[&n=<name>]`, where the ticket is 22 base64url characters encoding 16 CSPRNG bytes and `sid` is the first 8 hex characters of the server's per-startup `instance_id`. Tickets are **single-use** (the first redemption attempt that matches a live ticket consumes it, success or failure), live for **300 seconds**, are capped at **4 live tickets** (minting beyond the cap evicts the oldest), and are stored only as `SHA-256(server_secret ‖ ticket)` — the raw ticket is never stored or logged. Tickets are minted only by the server itself for display (terminal QR, reprinted fresh every 240 s since v2.2.2) or by authenticated requests (`POST /api/pair/ticket`, and `GET /api/qr.svg` when the request carries a valid session) — never by an unauthenticated request; an anonymous `/api/qr.svg` request still receives only the legacy URL-only payload. Redemption is `POST /api/pair` behind the same `X-AegisLAN: 1` CSRF gate as PIN auth: the client first checks `sid` against `GET /api/info` and does not send the ticket to a mismatched server (`SERVER_MISMATCH`, ticket not consumed by the foreign server); unknown, expired and consumed tickets are indistinguishable (`PAIR_TICKET_INVALID`). Ticket redemption has its own per-IP rate limiter (5 failures / 60 s → 60 s lockout), independent of the PIN limiter. The ticket is never accepted via a URL query parameter and is never persisted by the Android client.

### Android

- The session token is encrypted with AES-256-GCM using a non-exportable Android Keystore key.
- Cleartext HTTP is allowed only because the server is LAN-only; the network security config is explicit about it.
- The app sends `X-AegisLAN: 1` on every mutation and never logs tokens.
- QR pairing accepts the versioned `aegislan://pair?v=1` payload (unknown versions are rejected, never partially interpreted) or a legacy bare `http(s)` URL with a host; credentials embedded in URLs are rejected. The pairing ticket is held only in memory and redeemed once over `POST /api/pair`.
- File uploads are staged in the app cache and deleted after transfer. Downloads are a separate path: they stream to the public `Download/AegisLan` folder (MediaStore `IS_PENDING` on Android 10+, so no partial file is ever visible) and are deleted from MediaStore on any failure or cancel.

## Operational guidance

1. Run AegisLAN only on a Wi-Fi network you trust. Treat the PIN like a house key.
2. Prefer `balanced` or `locked` mode; reserve `open-rw` for isolated lab networks.
3. Use a long, random PIN. A 6-digit PIN is convenient but only has 10^6 combinations; rate limiting makes online guessing slow, not impossible.
4. Do not port-forward the server to the internet. If remote access is required, put it behind a VPN or an authenticated TLS reverse proxy.
5. Keep the binary and APK updated from the official Releases page.
6. Review the Activity console for unexpected auth failures or traversal attempts.
7. Back up the vault independently. Deletions are immediate and permanent.

## Hardening checklist for builders

```bash
cd server
make release        # LTO, FORTIFY_SOURCE=3, PIE, RELRO, stack protector
make test
make integration
make sanitize       # ASan + UBSan; run the integration probe against this build
make sanitize-test  # ASan + UBSan build of the server and both unit-test binaries
```

The CI workflow builds with GCC 14, runs the unit and integration suites, runs a dedicated sanitizers job (`make sanitize-test`, then the unit suites and integration probe under ASan + UBSan), runs the Android unit tests, and produces the release artifacts. No build claims to be formally verified; please report anything that contradicts the properties above.

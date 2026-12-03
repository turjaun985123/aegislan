# AegisLAN HTTP API

Base URL: `http://<server>:8080`. All API responses are JSON unless noted. Errors use:

```json
{ "ok": false, "error": "Human readable message", "code": "MACHINE_CODE" }
```

## Authentication

`POST /api/auth` with the pairing PIN. The response sets an `HttpOnly` cookie and returns a bearer token:

```bash
curl -sS -X POST http://192.168.1.20:8080/api/auth \
  -H 'Content-Type: application/json' \
  -H 'X-AegisLAN: 1' \
  -d '{"pin":"123456"}'
```

```json
{
  "ok": true,
  "token": "…64 hex characters…",
  "expires_in": 86400
}
```

Send the token as `Authorization: Bearer <token>` or rely on the cookie. Mutating requests also require `X-AegisLAN: 1`. In `balanced` mode reads are open and writes require a token; in `locked` mode both require a token.

Alternatively, a device can pair without the PIN by redeeming a single-use pairing ticket from a QR code — see [Pairing tickets](#pairing-tickets-qr-pairing) (`POST /api/pair`, minted via `POST /api/pair/ticket`).

```bash
TOKEN=...
AUTH="Authorization: Bearer $TOKEN"
```

## Endpoints

### `GET /api/health`

```json
{ "ok": true, "service": "aegislan", "version": "1.0.0", "uptime_sec": 42 }
```

### `GET /api/info`

Returns mode, URLs, limits and a cached vault summary. `instance_id` is the server's per-startup identity (32 lowercase hex characters, regenerated on every start, never masked — even for unauthenticated callers in `locked` mode); `sid` is its first 8 characters and identifies this server in pairing payloads and the UDP discovery response. Clients use `sid` for wrong-server detection before redeeming a pairing ticket, and an `instance_id` change between probes means the server restarted.

Since v2.2.2 the vault summary is computed in the background (at startup and on first request) and never blocks this endpoint: while the first census is still walking, the response carries `"summary_pending": true` and `"summary": null`; once it lands, `summary_pending` is `false` and `summary` holds the counts. A stale census is served while a refresh runs in the background. Clients should render a placeholder — not `0` — while `summary_pending` is true, and re-read `/api/info` to pick up the finished census.

```json
{
  "ok": true,
  "app": "AegisLAN",
  "version": "1.0.0",
  "instance_id": "3f9a1c04b7e54d2a8c61f0e9b35a47d2",
  "sid": "3f9a1c04",
  "hostname": "studio",
  "root_name": "Vault",
  "mode": "balanced",
  "port": 8080,
  "read_requires_auth": false,
  "write_requires_auth": true,
  "writes_enabled": true,
  "requires_pin": true,
  "authenticated": true,
  "can_write": true,
  "upload_limit": 536870912,
  "session_ttl_sec": 86400,
  "summary": { "files": 12, "dirs": 3, "bytes": 912345, "truncated": false },
  "urls": ["http://192.168.1.20:8080"]
}
```

### `POST /api/auth` / `POST /api/logout`

Auth is described above. Logout revokes the current token and clears the cookie:

```bash
curl -sS -X POST http://192.168.1.20:8080/api/logout \
  -H "$AUTH" -H 'X-AegisLAN: 1'
```

### Pairing tickets (QR pairing)

A pairing ticket is a single-use, short-lived (300 s) credential carried in a QR code. Scanning it pairs a device without typing the PIN. The manual PIN flow (`POST /api/auth`) always remains as a fallback.

#### QR payload format (v1)

```text
aegislan://pair?v=1&url=<pct-encoded base URL>&t=<ticket>&sid=<sid>[&n=<name>]
```

- `v=1` is required. An unknown `v` must be rejected ("update the app"), never partially interpreted.
- `t` is the ticket: 22-character base64url (no padding) encoding 16 CSPRNG bytes. It is never the PIN and never a session token.
- `sid` is 8 lowercase hex characters — the first 8 characters of the server's `instance_id` (see `GET /api/info`).
- `n` is an optional, untrusted display name (≤ 20 bytes), dropped first if the payload would exceed the QR encoder's 134-byte budget. If the payload still does not fit (e.g. a long IPv6 URL), the server falls back to a legacy URL-only QR rather than failing.
- **Legacy fallback:** a bare `http(s)://…` payload (as served by `GET /api/qr.svg` to *unauthenticated* viewers and printed by older servers) contains no ticket; clients treat it as "fill in the server URL, then ask for the PIN". A ticket is never accepted via a URL query string on any HTTP endpoint.

Client flow: parse the payload → `GET /api/info` pre-check (if its `sid` differs from the payload's, abort with "this QR code belongs to a different server" and do **not** send the ticket) → `POST /api/pair` → store the returned token like a PIN login → re-check `instance_id` after pairing. The ticket itself is never persisted on the client.

#### `POST /api/pair/ticket`

Authenticated mint: creates a fresh ticket and returns the complete QR payload for a "pair a device" surface. Requires a session token (and the `X-AegisLAN: 1` CSRF header, like every mutating request). Unauthenticated requests get `401`. At most 4 tickets are live at once; minting beyond the cap evicts the oldest. (The server also mints tickets itself for the terminal QR: since v2.2.2 a fresh terminal code is printed every 240 s, because a ticket expires after 300 s and is single-use. `GET /api/qr.svg` encodes a pairing payload only for authenticated requests and stays URL-only for anonymous ones — tickets are never minted for unauthenticated HTTP requests.)

```bash
curl -sS -X POST http://192.168.1.20:8080/api/pair/ticket \
  -H "$AUTH" -H 'X-AegisLAN: 1'
```

```json
{
  "ok": true,
  "payload": "aegislan://pair?v=1&url=http%3A%2F%2F192.168.1.20%3A8080&t=Ab3dEf6hIjKlMnOpQrStUv&sid=3f9a1c04",
  "expires_in": 300
}
```

#### `POST /api/pair`

Redeems a pairing ticket for a session. No prior authentication is required — the ticket is the credential — but the `X-AegisLAN: 1` CSRF header is required, as for `/api/auth`.

```bash
curl -sS -X POST http://192.168.1.20:8080/api/pair \
  -H 'Content-Type: application/json' \
  -H 'X-AegisLAN: 1' \
  -d '{"ticket":"Ab3dEf6hIjKlMnOpQrStUv","sid":"3f9a1c04"}'
```

Success is identical to `POST /api/auth`: `200` with a bearer token and the session cookie.

```json
{
  "ok": true,
  "token": "…64 hex characters…",
  "expires_in": 86400
}
```

Redemption is single-use: the first attempt that reaches the right server consumes the ticket, whether it succeeds or fails. A wrong-`sid` attempt does **not** consume it.

| Status | `code` | Meaning |
| --- | --- | --- |
| `401` | `SERVER_MISMATCH` | `sid` is not this server's — the QR belongs to a different server. The ticket is **not** consumed. |
| `401` | `PAIR_TICKET_INVALID` | Ticket unknown, expired or already consumed — deliberately indistinguishable. |
| `429` | `RATE_LIMITED` | Too many failed redemptions from this IP; honor `Retry-After`. The ticket limiter is independent of the PIN limiter. |
| `503` | `AUTH_UNAVAILABLE` | The server could not mint a session (CSPRNG failure); pairing fails closed. Try the PIN later or restart the server. |

### `GET /api/list?path=/Photos`

```json
{
  "ok": true,
  "path": "/Photos",
  "parent": "/",
  "count": 2,
  "truncated": false,
  "entries": [
    {
      "name": "Aurora.png",
      "path": "/Photos/Aurora.png",
      "is_dir": false,
      "size": 153600,
      "modified_ms": 1764700000000,
      "mime": "image/png",
      "kind": "image",
      "previewable": false
    },
    {
      "name": "2026",
      "path": "/Photos/2026",
      "is_dir": true,
      "size": 0,
      "modified_ms": 1764700000000,
      "mime": "inode/directory",
      "kind": "folder",
      "previewable": false
    }
  ]
}
```

`kind` is one of `folder`, `image`, `video`, `audio`, `pdf`, `archive`, `apk`, `code`, `text`, `file`.

### `GET /api/search?q=aurora&path=/`

Recursively searches names below `path` (bounded by depth/visited limits).

```json
{ "ok": true, "query": "aurora", "count": 1, "truncated": false, "results": [ … ] }
```

### `GET /api/file?path=/Photos/Aurora.png`

Streams the file with `Content-Type`, `ETag`, `Last-Modified`, `Accept-Ranges` and `Content-Disposition`. Supports a single byte range:

```bash
curl -H 'Range: bytes=0-1023' "$BASE/api/file?path=/Photos/Aurora.png"
# 206 Partial Content
```

Add `download=1` to force an attachment. Active content (HTML/SVG/JS) is always sent as an attachment.

**Range policy:** a syntactically invalid `Range` header (e.g. `Range: bananas`) is ignored — the server returns `200` with the full body. A syntactically valid range that cannot be satisfied for the file (e.g. a start beyond end-of-file) returns `416 RANGE_NOT_SATISFIABLE` with `Content-Range: bytes */<size>`.

**Conditional requests:** `If-None-Match` is supported on file downloads. The value may be the exact `ETag`, `*`, a comma-separated list of ETags, or the weak form `W/<etag>`; any match returns `304` with no body. `If-None-Match` takes precedence; when it is absent, `If-Modified-Since` is honored instead: a date at or after the file's `Last-Modified` time also returns `304`.

### `GET /api/preview?path=/notes.txt`

Returns up to 512 KiB of UTF-8 text for textual MIME types.

```json
{ "ok": true, "path": "/notes.txt", "mime": "text/plain; charset=utf-8", "size": 19, "truncated": false, "text": "hello from aegislan" }
```

`415 NOT_TEXT` or `415 BINARY_FILE` is returned for unsupported content.

### `PUT /api/file?path=/Documents&name=brief.pdf`

Streams the request body to an atomic staging file. `Content-Length` is required.

```bash
curl -X PUT "$BASE/api/file?path=/Documents&name=brief.pdf" \
  -H "$AUTH" -H 'X-AegisLAN: 1' \
  -H 'Content-Type: application/pdf' \
  --data-binary @brief.pdf
```

```json
{ "ok": true, "name": "brief.pdf", "path": "/Documents/brief.pdf", "size": 24810 }
```

**Overwrite policy:** uploads never silently replace an existing file. If the target name already exists, the upload fails with `409 ALREADY_EXISTS` and the existing file is left untouched. To replace it deliberately, append `&overwrite=1` to the query string; the new content is then committed atomically (still via the staging file) and `201` is returned.

### `POST /api/mkdir`

```bash
curl -X POST "$BASE/api/mkdir" -H "$AUTH" -H 'X-AegisLAN: 1' \
  -H 'Content-Type: application/json' \
  -d '{"path":"/","name":"Invoices"}'
```

```json
{ "ok": true, "path": "/Invoices" }
```

### `POST /api/rename`

```bash
curl -X POST "$BASE/api/rename" -H "$AUTH" -H 'X-AegisLAN: 1' \
  -H 'Content-Type: application/json' \
  -d '{"path":"/Invoices/old.pdf","name":"2026-01.pdf"}'
```

```json
{ "ok": true, "path": "/Invoices/old.pdf", "name": "2026-01.pdf" }
```

Rename is no-replace: if `name` already exists in the same folder, the request fails with `409 ALREADY_EXISTS` and both entries are left unchanged.

### `DELETE /api/entry?path=/Invoices/old.pdf&confirm=1`

Deletes a file, or a directory and everything below it. `confirm=1` is mandatory.

```json
{ "ok": true, "path": "/Invoices/old.pdf" }
```

### `GET /api/logs?limit=100`

Returns up to 200 recent audit entries (newest first).

```json
{
  "ok": true,
  "entries": [
    {
      "id": 42,
      "ts": "2026-12-02T16:30:47Z",
      "level": "security",
      "category": "AUTH",
      "ip": "192.168.1.31",
      "method": "POST",
      "status": 200,
      "path": "/api/auth",
      "detail": "pairing accepted",
      "latency_ms": 0.42,
      "bytes": 0
    }
  ]
}
```

### `GET /api/qr.svg`

Returns an SVG QR code (`image/svg+xml`, `Cache-Control: no-store`). For an **authenticated** request (session cookie or bearer token) the QR encodes a fresh v1 pairing payload — scanning it with the Android app signs in automatically. For an **unauthenticated** request it encodes only the primary LAN URL (legacy behaviour; the app will ask for the PIN). Changed in v2.2.2: before, the QR was URL-only for everyone, so app scans of the web QR could never auto-pair.

## Status and error codes

| Status | Meaning |
| --- | --- |
| `200` / `201` | Success |
| `206` | Partial content |
| `304` | Conditional request matched (`If-None-Match` / `If-Modified-Since`) |
| `400` | Malformed path or JSON (an invalid `Range` header is ignored, not an error) |
| `401` | PIN or session required / invalid |
| `403` | CSRF, traversal, symlink, hidden entry, read-only mode |
| `404` | Entry not found (hidden entries deliberately look absent) |
| `409` | Target already exists |
| `413` | Upload exceeds the configured limit |
| `415` | Preview is not textual |
| `416` | Range not satisfiable |
| `421` | `Host` header not recognized |
| `429` | Rate limited; honor `Retry-After` |
| `503` | Authentication unavailable (CSPRNG failure; fails closed) |

Common `code` values: `BAD_PIN`, `UNAUTHORIZED`, `CSRF_BLOCKED`, `BAD_HOST`, `RATE_LIMITED`, `PATH_TRAVERSAL`, `SYMLINK_BLOCKED`, `HIDDEN_BLOCKED`, `PAYLOAD_TOO_LARGE`, `READ_ONLY`, `CONFIRM_REQUIRED`, `ALREADY_EXISTS`, `RANGE_NOT_SATISFIABLE`, `SERVER_MISMATCH`, `PAIR_TICKET_INVALID`, `AUTH_UNAVAILABLE`.

## Security headers

API and asset responses include a strict Content-Security-Policy for the web UI, `X-Content-Type-Options: nosniff`, `X-Frame-Options: SAMEORIGIN`, `Referrer-Policy: no-referrer`, and a restrictive `Permissions-Policy`. API JSON is `Cache-Control: no-store`. File downloads are `private, max-age=0, must-revalidate`.

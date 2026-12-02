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

Returns mode, URLs, limits and a cached vault summary.

```json
{
  "ok": true,
  "app": "AegisLAN",
  "version": "1.0.0",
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

Returns an SVG QR code containing the primary LAN URL (`image/svg+xml`, `Cache-Control: no-store`).

## Status and error codes

| Status | Meaning |
| --- | --- |
| `200` / `201` | Success |
| `206` | Partial content |
| `304` | ETag matched |
| `400` | Malformed path, JSON or range |
| `401` | PIN or session required / invalid |
| `403` | CSRF, traversal, symlink, hidden entry, read-only mode |
| `404` | Entry not found (hidden entries deliberately look absent) |
| `409` | Target already exists |
| `413` | Upload exceeds the configured limit |
| `415` | Preview is not textual |
| `416` | Range not satisfiable |
| `421` | `Host` header not recognized |
| `429` | Rate limited; honor `Retry-After` |

Common `code` values: `BAD_PIN`, `UNAUTHORIZED`, `CSRF_BLOCKED`, `BAD_HOST`, `RATE_LIMITED`, `PATH_TRAVERSAL`, `SYMLINK_BLOCKED`, `HIDDEN_BLOCKED`, `PAYLOAD_TOO_LARGE`, `READ_ONLY`, `CONFIRM_REQUIRED`.

## Security headers

API and asset responses include a strict Content-Security-Policy for the web UI, `X-Content-Type-Options: nosniff`, `X-Frame-Options: SAMEORIGIN`, `Referrer-Policy: no-referrer`, and a restrictive `Permissions-Policy`. API JSON is `Cache-Control: no-store`. File downloads are `private, max-age=0, must-revalidate`.

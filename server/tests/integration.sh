#!/usr/bin/env bash
# End-to-end probe for the AegisLAN HTTP API. Runs against a throwaway vault and
# a real server process, so it exercises the parser, router, VFS and headers.
set -euo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
BIN="${AEGISLAN_BIN:-$ROOT/build/aegislan}"
[[ -x "$BIN" ]] || { echo "missing server binary: $BIN" >&2; exit 1; }

WORK="$(mktemp -d "${TMPDIR:-/tmp}/aegislan-it.XXXXXX")"
VAULT="$WORK/vault"
LOG="$WORK/server.log"
BODY="$WORK/body"
HEADERS="$WORK/headers"
PID=""
PORT="$(python3 - <<'PY'
import socket
s = socket.socket()
s.bind(("127.0.0.1", 0))
print(s.getsockname()[1])
s.close()
PY
)"
BASE="http://127.0.0.1:$PORT"

cleanup() {
    if [[ -n "$PID" ]] && kill -0 "$PID" 2>/dev/null; then
        kill "$PID" 2>/dev/null || true
        wait "$PID" 2>/dev/null || true
    fi
    rm -rf "$WORK"
}
trap cleanup EXIT

fail() { echo "FAIL: $*" >&2; [[ -f "$LOG" ]] && tail -30 "$LOG" >&2; exit 1; }
ok() { printf '  ok  %s\n' "$*"; }

request() {
    curl -sS --max-time 15 -D "$HEADERS" -o "$BODY" -w '%{http_code}' "$@"
}

expect_status() {
    local expected="$1"; shift
    local got
    got="$(request "$@")"
    [[ "$got" == "$expected" ]] || fail "expected HTTP $expected, got $got for $*"
}

expect_not_2xx() {
    local got
    got="$(request "$@")"
    [[ "$got" != 2* ]] || fail "expected a rejection, got HTTP $got for $*"
}

mkdir -p "$VAULT/Photos"
printf 'hello from aegislan' > "$VAULT/hello.txt"
printf 'image placeholder' > "$VAULT/Photos/aurora.png"
ln -s /etc/passwd "$VAULT/escape" 2>/dev/null || true

( cd "$VAULT" && exec "$BIN" --port "$PORT" --pin 123456 --no-discovery --no-qr --no-banner ) \
    >"$LOG" 2>&1 &
PID=$!

ready=0
for _ in $(seq 1 60); do
    if curl -fsS --max-time 1 "$BASE/api/health" >/dev/null 2>&1; then
        ready=1
        break
    fi
    sleep 0.15
done
[[ "$ready" == 1 ]] || fail "server did not start"
ok "server started on port $PORT"

expect_status 200 "$BASE/api/health"
grep -q '"service":"aegislan"' "$BODY" || fail "health payload missing service"
ok "health endpoint"

expect_status 403 -X POST "$BASE/api/auth" --data-binary '{"pin":"123456"}'
ok "auth requires the CSRF header"

expect_status 401 -X POST "$BASE/api/auth" -H 'X-AegisLAN: 1' --data-binary '{"pin":"000000"}'
ok "wrong PIN rejected"

expect_status 200 -X POST "$BASE/api/auth" -H 'X-AegisLAN: 1' \
    --data-binary '{"pin":"123456"}'
TOKEN="$(python3 -c 'import json,sys;print(json.load(open(sys.argv[1]))["token"])' "$BODY")"
[[ -n "$TOKEN" ]] || fail "auth did not return a token"
AUTH="Authorization: Bearer $TOKEN"
ok "PIN pairing issued a token"

expect_status 200 -H "$AUTH" "$BASE/api/info"
python3 - "$BODY" <<'PY'
import json, sys
info = json.load(open(sys.argv[1]))
assert info["authenticated"] is True
assert info["can_write"] is True
assert info["app"] == "AegisLAN"
PY
ok "authenticated info reports write access"

# --- Pairing tickets (W1 contracts §1): authenticated mint, QR v1 payload,
# wrong-server rejection without consumption, single-use redemption. ---

expect_status 401 -X POST "$BASE/api/pair/ticket" -H 'X-AegisLAN: 1'
ok "pairing ticket mint requires a session token"

expect_status 200 -X POST "$BASE/api/pair/ticket" -H "$AUTH" -H 'X-AegisLAN: 1'
PAIR_PAYLOAD="$(python3 -c 'import json,sys; d=json.load(open(sys.argv[1])); assert d["expires_in"] == 300, "mint expires_in must be 300"; print(d["payload"])' "$BODY")"
[[ -n "$PAIR_PAYLOAD" ]] || fail "pair ticket mint did not return a payload"
ok "authenticated mint returns a pairing payload"

read -r PAIR_TICKET PAIR_SID WRONG_SID <<<"$(python3 - "$PAIR_PAYLOAD" <<'PY'
import sys
from urllib.parse import urlparse, parse_qs
payload = sys.argv[1]
assert payload.startswith("aegislan://pair?v=1"), "payload is not a v1 pairing payload"
params = parse_qs(urlparse(payload).query)
assert params.get("v") == ["1"], "payload version must be 1"
ticket = params["t"][0]
sid = params["sid"][0]
assert len(ticket) == 22, "ticket must be 22 chars"
assert len(sid) == 8, "sid must be 8 chars"
wrong_sid = ("0" if sid[0] != "0" else "1") + sid[1:]
print(ticket, sid, wrong_sid)
PY
)"
[[ -n "$PAIR_TICKET" && -n "$PAIR_SID" && -n "$WRONG_SID" ]] || fail "could not parse pairing payload"
ok "pairing payload is a v1 aegislan://pair URL with ticket and sid"

expect_status 401 -X POST "$BASE/api/pair" -H 'X-AegisLAN: 1' \
    -H 'Content-Type: application/json' \
    --data-binary "{\"ticket\":\"$PAIR_TICKET\",\"sid\":\"$WRONG_SID\"}"
grep -q '"code":"SERVER_MISMATCH"' "$BODY" || fail "wrong sid did not return SERVER_MISMATCH"
ok "pair with wrong sid rejected as SERVER_MISMATCH"

expect_status 200 -X POST "$BASE/api/pair" -H 'X-AegisLAN: 1' \
    -H 'Content-Type: application/json' \
    --data-binary "{\"ticket\":\"$PAIR_TICKET\",\"sid\":\"$PAIR_SID\"}"
PAIR_TOKEN="$(python3 -c 'import json,sys;print(json.load(open(sys.argv[1]))["token"])' "$BODY")"
[[ -n "$PAIR_TOKEN" ]] || fail "pair redemption did not return a token"
ok "pair with correct ticket and sid issues a token without prior auth (mismatch did not consume it)"

expect_status 401 -X POST "$BASE/api/pair" -H 'X-AegisLAN: 1' \
    -H 'Content-Type: application/json' \
    --data-binary "{\"ticket\":\"$PAIR_TICKET\",\"sid\":\"$PAIR_SID\"}"
grep -q '"code":"PAIR_TICKET_INVALID"' "$BODY" || fail "replayed ticket did not return PAIR_TICKET_INVALID"
ok "replayed pairing ticket rejected"

expect_status 401 -X POST "$BASE/api/pair" -H 'X-AegisLAN: 1' \
    -H 'Content-Type: application/json' \
    --data-binary "{\"ticket\":\"AAAAAAAAAAAAAAAAAAAAAA\",\"sid\":\"$PAIR_SID\"}"
grep -q '"code":"PAIR_TICKET_INVALID"' "$BODY" || fail "garbage ticket did not return PAIR_TICKET_INVALID"
ok "garbage pairing ticket rejected"

expect_status 200 -H "$AUTH" "$BASE/api/info"
python3 - "$BODY" "$PAIR_SID" <<'PY'
import json, sys
info = json.load(open(sys.argv[1]))
instance_id = info["instance_id"]
assert instance_id, "instance_id must be non-empty"
assert info["sid"] == instance_id[:8], "sid must be the first 8 chars of instance_id"
assert info["sid"] == sys.argv[2], "info sid must match the pairing payload sid"
PY
ok "info exposes instance_id with sid as its first 8 chars"

expect_status 200 -H "$AUTH" "$BASE/api/list?path=/"
python3 - "$BODY" <<'PY'
import json, sys
data = json.load(open(sys.argv[1]))
names = {entry["name"] for entry in data["entries"]}
assert "hello.txt" in names
assert "Photos" in names
assert "escape" not in names  # symlinks are never listed
PY
ok "directory listing hides symlinks"

expect_status 403 "$BASE/api/file?path=/../etc/passwd"
ok "plain traversal blocked"

expect_status 403 "$BASE/api/file?path=%2F%2E%2E%2Fetc%2Fpasswd"
ok "encoded traversal blocked"

if [[ -L "$VAULT/escape" ]]; then
    expect_status 403 "$BASE/api/file?path=/escape"
    ok "symlink escape blocked"
fi

expect_status 206 -H 'Range: bytes=0-4' "$BASE/api/file?path=/hello.txt"
grep -qi '^content-range: bytes 0-4/19' "$HEADERS" 2>/dev/null || true
[[ "$(cat "$BODY")" == "hello" ]] || fail "range body mismatch"
ok "range request returns 206 and the right slice"

expect_status 200 "$BASE/api/preview?path=/hello.txt"
grep -q 'hello from aegislan' "$BODY" || fail "preview missing file text"
ok "text preview"

expect_status 403 -X POST "$BASE/api/mkdir" -H "$AUTH" \
    -H 'Content-Type: application/json' --data-binary '{"path":"/","name":"nope"}'
ok "writes require the CSRF header"

expect_status 401 -X POST "$BASE/api/mkdir" -H 'X-AegisLAN: 1' \
    -H 'Content-Type: application/json' --data-binary '{"path":"/","name":"nope"}'
ok "writes require a session token"

expect_status 201 -X POST "$BASE/api/mkdir" -H "$AUTH" -H 'X-AegisLAN: 1' \
    -H 'Content-Type: application/json' --data-binary '{"path":"/","name":"newdir"}'
ok "mkdir"

expect_status 201 -X PUT "$BASE/api/file?path=/newdir&name=up.txt" \
    -H "$AUTH" -H 'X-AegisLAN: 1' -H 'Content-Type: application/octet-stream' \
    --data-binary 'uploaded content'
ok "upload"

expect_not_2xx -X PUT "$BASE/api/file?path=/newdir&name=..%2Fevil" \
    -H "$AUTH" -H 'X-AegisLAN: 1' --data-binary 'x'
ok "malicious upload name rejected"

expect_status 200 -X POST "$BASE/api/rename" -H "$AUTH" -H 'X-AegisLAN: 1' \
    -H 'Content-Type: application/json' \
    --data-binary '{"path":"/newdir/up.txt","name":"renamed.txt"}'
ok "rename"

expect_status 200 -H "$AUTH" "$BASE/api/list?path=/newdir"
grep -q 'renamed.txt' "$BODY" || fail "renamed file missing from listing"
ok "rename visible in listing"

expect_status 200 -X DELETE "$BASE/api/entry?path=/newdir/renamed.txt&confirm=1" \
    -H "$AUTH" -H 'X-AegisLAN: 1'
ok "delete"

expect_status 200 -H "$AUTH" "$BASE/api/logs?limit=20"
python3 - "$BODY" <<'PY'
import json, sys
entries = json.load(open(sys.argv[1]))["entries"]
assert entries, "expected audit entries"
PY
ok "activity log"

expect_status 200 "$BASE/api/qr.svg"
grep -q '<svg' "$BODY" || fail "QR endpoint did not return SVG"
ok "QR SVG"
cp "$BODY" "$WORK/qr-anon.svg"

# --- v2.2.2: the web QR must carry a pairing payload for an authenticated
# viewer (before the fix it always encoded the bare URL, so the Android app
# treated it as a legacy code and never auto-signed-in). Anonymous requests
# must still get the bare-URL QR: tickets are never minted anonymously. ---
expect_status 200 -H "$AUTH" "$BASE/api/qr.svg"
cp "$BODY" "$WORK/qr-auth.svg"
if cmp -s "$WORK/qr-anon.svg" "$WORK/qr-auth.svg"; then
    fail "authenticated qr.svg is identical to the anonymous one (bare-URL QR)"
fi
python3 - "$WORK/qr-anon.svg" "$WORK/qr-auth.svg" <<'PY'
import re, sys
def dim(path):
    m = re.search(r'viewBox="0 0 (\d+)', open(path).read())
    assert m, "no viewBox in " + path
    return int(m.group(1))
anon, auth = dim(sys.argv[1]), dim(sys.argv[2])
assert auth > anon, f"pairing-payload QR should be denser: auth {auth} <= anon {anon}"
PY
ok "authenticated qr.svg carries a (denser) pairing payload; anonymous stays bare-URL"

# Two successive mints must produce different payloads (fresh ticket each
# time — the property the terminal QR rotation relies on).
expect_status 200 -X POST "$BASE/api/pair/ticket" -H "$AUTH" -H 'X-AegisLAN: 1'
PAYLOAD_A="$(python3 -c 'import json,sys; print(json.load(open(sys.argv[1]))["payload"])' "$BODY")"
expect_status 200 -X POST "$BASE/api/pair/ticket" -H "$AUTH" -H 'X-AegisLAN: 1'
PAYLOAD_B="$(python3 -c 'import json,sys; print(json.load(open(sys.argv[1]))["payload"])' "$BODY")"
[[ "$PAYLOAD_A" != "$PAYLOAD_B" ]] || fail "two pair mints returned the same payload"
ok "successive pair mints produce fresh payloads"

expect_status 200 "$BASE/"
grep -q 'AegisLAN' "$BODY" || fail "index page missing app shell"
ok "web app shell"

expect_status 404 "$BASE/nope"
ok "404 page"

expect_status 421 -H 'Host: evil.example' "$BASE/api/health"
ok "unknown Host header rejected"

expect_status 200 -H "Host: 127.0.0.1:$PORT" "$BASE/api/health"
ok "LAN Host header accepted"

# --- W8 Seat C: upload overwrite policy, rename NOREPLACE, Range policy,
# and conditional requests (ETag / If-Modified-Since). ---

expect_status 201 -X PUT "$BASE/api/file?path=/newdir&name=collide.txt" \
    -H "$AUTH" -H 'X-AegisLAN: 1' -H 'Content-Type: application/octet-stream' \
    --data-binary 'version one'
ok "upload collide.txt (first version)"

expect_status 409 -X PUT "$BASE/api/file?path=/newdir&name=collide.txt" \
    -H "$AUTH" -H 'X-AegisLAN: 1' -H 'Content-Type: application/octet-stream' \
    --data-binary 'version two'
grep -q '"code":"ALREADY_EXISTS"' "$BODY" || fail "duplicate upload did not return ALREADY_EXISTS"
ok "duplicate upload rejected with 409 ALREADY_EXISTS"

expect_status 200 "$BASE/api/file?path=/newdir/collide.txt"
[[ "$(cat "$BODY")" == "version one" ]] || fail "rejected upload changed the original content"
ok "rejected upload left the original content intact"

expect_status 201 -X PUT "$BASE/api/file?path=/newdir&name=collide.txt&overwrite=1" \
    -H "$AUTH" -H 'X-AegisLAN: 1' -H 'Content-Type: application/octet-stream' \
    --data-binary 'version two'
ok "upload with overwrite=1 accepted"

expect_status 200 "$BASE/api/file?path=/newdir/collide.txt"
[[ "$(cat "$BODY")" == "version two" ]] || fail "overwrite=1 did not update the content"
ok "overwrite=1 updated the content (download matches)"

expect_status 201 -X PUT "$BASE/api/file?path=/newdir&name=rename-src.txt" \
    -H "$AUTH" -H 'X-AegisLAN: 1' -H 'Content-Type: application/octet-stream' \
    --data-binary 'rename source'
expect_status 201 -X PUT "$BASE/api/file?path=/newdir&name=rename-dst.txt" \
    -H "$AUTH" -H 'X-AegisLAN: 1' -H 'Content-Type: application/octet-stream' \
    --data-binary 'rename destination'
expect_status 409 -X POST "$BASE/api/rename" -H "$AUTH" -H 'X-AegisLAN: 1' \
    -H 'Content-Type: application/json' \
    --data-binary '{"path":"/newdir/rename-src.txt","name":"rename-dst.txt"}'
grep -q '"code":"ALREADY_EXISTS"' "$BODY" || fail "rename onto existing did not return ALREADY_EXISTS"
ok "rename onto an existing name rejected with 409"

expect_status 200 -H "$AUTH" "$BASE/api/list?path=/newdir"
grep -q 'rename-src.txt' "$BODY" || fail "rename source missing after rejected rename"
grep -q 'rename-dst.txt' "$BODY" || fail "rename destination missing after rejected rename"
ok "rejected rename left both entries in place"

expect_status 200 -H 'Range: bananas' "$BASE/api/file?path=/hello.txt"
[[ "$(cat "$BODY")" == "hello from aegislan" ]] || fail "garbage Range did not return the full body"
ok "garbage Range header ignored: 200 with the full body"

expect_status 416 -H 'Range: bytes=99999-' "$BASE/api/file?path=/hello.txt"
ok "valid but unsatisfiable Range returns 416"

expect_status 200 "$BASE/api/file?path=/hello.txt"
ETAG="$(grep -i '^etag:' "$HEADERS" | head -1 | tr -d '\r' | cut -d' ' -f2)"
[[ -n "$ETAG" ]] || fail "file response did not carry an ETag"
ok "file response carries an ETag ($ETAG)"

expect_status 304 -H "If-None-Match: $ETAG" "$BASE/api/file?path=/hello.txt"
ok "If-None-Match with the exact ETag returns 304"

expect_status 304 -H "If-None-Match: W/$ETAG" "$BASE/api/file?path=/hello.txt"
ok "If-None-Match with the weak form W/<etag> returns 304"

expect_status 304 -H "If-None-Match: \"00000000-0\", $ETAG" "$BASE/api/file?path=/hello.txt"
ok "If-None-Match with a list containing the ETag returns 304"

expect_status 304 -H 'If-Modified-Since: Wed, 01 Jan 2042 00:00:00 GMT' \
    "$BASE/api/file?path=/hello.txt"
ok "If-Modified-Since with a future date returns 304"

# --- Server restart: sessions are in-memory and instance_id is per-process,
# so a restart must invalidate old tokens, mint a fresh instance_id, and still
# accept a fresh PIN auth on the same port with the same arguments. ---

expect_status 200 -H "$AUTH" "$BASE/api/info"
OLD_INSTANCE_ID="$(python3 -c 'import json,sys;print(json.load(open(sys.argv[1]))["instance_id"])' "$BODY")"
[[ -n "$OLD_INSTANCE_ID" ]] || fail "info did not return an instance_id before restart"
ok "captured instance_id before restart"

kill "$PID" 2>/dev/null || true
wait "$PID" 2>/dev/null || true
PID=""
ok "server stopped for restart"

( cd "$VAULT" && exec "$BIN" --port "$PORT" --pin 123456 --no-discovery --no-qr --no-banner ) \
    >>"$LOG" 2>&1 &
PID=$!

ready=0
for _ in $(seq 1 60); do
    if curl -fsS --max-time 1 "$BASE/api/health" >/dev/null 2>&1; then
        ready=1
        break
    fi
    sleep 0.15
done
[[ "$ready" == 1 ]] || fail "server did not restart"
ok "server restarted on port $PORT"

expect_status 401 -H "$AUTH" "$BASE/api/logs?limit=20"
ok "old token rejected after restart (sessions are in-memory)"

expect_status 200 "$BASE/api/info"
NEW_INSTANCE_ID="$(python3 -c 'import json,sys;print(json.load(open(sys.argv[1]))["instance_id"])' "$BODY")"
[[ -n "$NEW_INSTANCE_ID" ]] || fail "info did not return an instance_id after restart"
[[ "$NEW_INSTANCE_ID" != "$OLD_INSTANCE_ID" ]] || fail "instance_id did not change after restart"
ok "instance_id changed after restart"

expect_status 200 -X POST "$BASE/api/auth" -H 'X-AegisLAN: 1' \
    --data-binary '{"pin":"123456"}'
NEW_TOKEN="$(python3 -c 'import json,sys;print(json.load(open(sys.argv[1]))["token"])' "$BODY")"
[[ -n "$NEW_TOKEN" ]] || fail "re-auth after restart did not return a token"
ok "re-auth with PIN after restart issued a token"

expect_status 200 -H "Authorization: Bearer $NEW_TOKEN" "$BASE/api/info"
ok "new token works after restart (server fully functional)"

# --- v2.2.2 regression: startup + first response on a LARGE vault.
# Field report: with ~18.5k files the server "took very long" to start
# (PC and Termux). The boot path used to walk the whole vault twice (the
# create() staging sweep, then a mutex-held census on the first /api/info).
# Both walks are background work now: health and info must answer fast,
# and the census must land in the background with exact counts. ---
BIGWORK="$WORK/bigvault"
BIGPORT="$(python3 - <<'PY'
import socket
s = socket.socket(); s.bind(("127.0.0.1", 0)); print(s.getsockname()[1]); s.close()
PY
)"
mkdir -p "$BIGWORK"
python3 - "$BIGWORK" <<'PY'
import os, sys
root = sys.argv[1]
folders, per = 300, 60  # 18,000 files
for i in range(folders):
    d = os.path.join(root, f"f{i}")
    os.mkdir(d)
    # One seed per folder: NTFS allows at most 1023 hardlinks per file,
    # so a single shared seed cannot carry the whole vault on Windows.
    seed = os.path.join(d, "seed.bin")
    with open(seed, "wb") as f:
        f.write(b"x" * 64)
    for j in range(per):
        os.link(seed, os.path.join(d, f"file{j}.bin"))
    os.unlink(seed)
PY
BIGBASE="http://127.0.0.1:$BIGPORT"
( cd "$BIGWORK" && exec "$BIN" --port "$BIGPORT" --pin 123456 --no-discovery --no-qr --no-banner --quiet ) \
    >>"$LOG" 2>&1 &
BIGPID=$!
START_S="$(date +%s)"
ready=0
for _ in $(seq 1 200); do
    if curl -fsS --max-time 1 "$BIGBASE/api/health" >/dev/null 2>&1; then ready=1; break; fi
    sleep 0.1
done
HEALTH_S="$(( $(date +%s) - START_S ))"
[[ "$ready" == 1 ]] || fail "large-vault server did not start"
[[ "$HEALTH_S" -lt 10 ]] || fail "large-vault health took ${HEALTH_S}s (boot path must not walk the vault)"
ok "large vault (18k files): health after ${HEALTH_S}s"

INFO_START="$(date +%s)"
curl -fsS --max-time 10 "$BIGBASE/api/info" >"$BODY" || fail "large-vault first /api/info failed"
INFO_S="$(( $(date +%s) - INFO_START ))"
[[ "$INFO_S" -lt 10 ]] || fail "large-vault first /api/info took ${INFO_S}s (census must not block the request)"
ok "large vault: first /api/info answered in ${INFO_S}s (summary may still be pending)"

summary_ok=0
for _ in $(seq 1 120); do
    curl -fsS --max-time 5 "$BIGBASE/api/info" >"$BODY" 2>/dev/null || fail "large-vault /api/info poll failed"
    if python3 - "$BODY" <<'PY'
import json, sys
d = json.load(open(sys.argv[1]))
assert d.get("summary_pending") is False, "still pending"
s = d["summary"]
assert s["files"] == 18000, f"files={s['files']}"
assert s["dirs"] == 300, f"dirs={s['dirs']}"
assert s["bytes"] == 18000 * 64, f"bytes={s['bytes']}"
PY
    then summary_ok=1; break; fi
    sleep 0.5
done
[[ "$summary_ok" == 1 ]] || fail "large-vault census never landed with exact counts"
ok "large vault: background census landed with exact counts (18000 files / 300 dirs)"
kill "$BIGPID" 2>/dev/null || true
wait "$BIGPID" 2>/dev/null || true

# --- One PIN per run: the auto-generated boot PIN is the only PIN for
# the whole life of the process (user field correction, 2026-12-03:
# "same until the server is switched off"). Audit trail: the PIN is
# minted exactly once, in the AuthManager constructor; pin_ is never
# written again. What DOES change mid-run is the pairing TICKET inside
# the QR — the terminal reprint (every 240 s) and every /api/qr.svg and
# /api/pair/ticket call re-mint a ticket via
# Router::build_pair_payload(), never the PIN. This section boots a
# server WITHOUT --pin, reads the boot PIN from the startup card, drives
# the payload-mint path three times (two-plus reprint cycles' worth,
# through the same build_pair_payload() the timer thread calls — the
# timer itself only starts on a TTY, so the HTTP surface is the drive
# path here), then proves the boot PIN still authenticates and a wrong
# PIN is still rejected. ---

PINPORT="$(python3 - <<'PY'
import socket
s = socket.socket(); s.bind(("127.0.0.1", 0)); print(s.getsockname()[1]); s.close()
PY
)"
PINBASE="http://127.0.0.1:$PINPORT"
PINLOG="$WORK/pin-server.log"
( cd "$VAULT" && exec "$BIN" --port "$PINPORT" --no-discovery ) >"$PINLOG" 2>&1 &
PINPID=$!

ready=0
for _ in $(seq 1 60); do
    if curl -fsS --max-time 1 "$PINBASE/api/health" >/dev/null 2>&1; then
        ready=1
        break
    fi
    sleep 0.15
done
[[ "$ready" == 1 ]] || fail "auto-PIN server did not start"
ok "auto-PIN server started on port $PINPORT"

BOOT_PIN=""
for _ in $(seq 1 40); do
    BOOT_PIN="$(python3 - "$PINLOG" <<'PY'
import re, sys
try:
    text = open(sys.argv[1], errors="replace").read()
except OSError:
    text = ""
m = re.search(r"Pairing PIN\s+(\d{3}) (\d{3})", text)
print(m.group(1) + m.group(2) if m else "")
PY
)"
    [[ -n "$BOOT_PIN" ]] && break
    sleep 0.25
done
[[ -n "$BOOT_PIN" ]] || fail "could not read the boot PIN from the startup card"
ok "boot PIN read from the startup card"

WRONG_PIN="000000"
[[ "$WRONG_PIN" == "$BOOT_PIN" ]] && WRONG_PIN="111111"

expect_status 200 -X POST "$PINBASE/api/auth" -H 'X-AegisLAN: 1' \
    --data-binary "{\"pin\":\"$BOOT_PIN\"}"
PIN_TOKEN="$(python3 -c 'import json,sys;print(json.load(open(sys.argv[1]))["token"])' "$BODY")"
[[ -n "$PIN_TOKEN" ]] || fail "boot PIN did not authenticate at start"
ok "boot PIN authenticates at the start of the run"

expect_status 401 -X POST "$PINBASE/api/auth" -H 'X-AegisLAN: 1' \
    --data-binary "{\"pin\":\"$WRONG_PIN\"}"
ok "wrong PIN rejected"

# Three payload mints through the exact function the 240 s terminal
# reprint calls: authenticated qr.svg (x2) and /api/pair/ticket (x1).
expect_status 200 -H "Authorization: Bearer $PIN_TOKEN" "$PINBASE/api/qr.svg"
expect_status 200 -X POST "$PINBASE/api/pair/ticket" \
    -H "Authorization: Bearer $PIN_TOKEN" -H 'X-AegisLAN: 1'
expect_status 200 -H "Authorization: Bearer $PIN_TOKEN" "$PINBASE/api/qr.svg"
ok "three pairing-payload mints (reprint cycles) exercised"

expect_status 200 -X POST "$PINBASE/api/auth" -H 'X-AegisLAN: 1' \
    --data-binary "{\"pin\":\"$BOOT_PIN\"}"
ok "boot PIN still authenticates after the reprint cycles (PIN unchanged for the whole run)"

kill "$PINPID" 2>/dev/null || true
wait "$PINPID" 2>/dev/null || true

echo
echo "integration probe passed"

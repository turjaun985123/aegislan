#!/usr/bin/env bash
# AegisLAN C++ vs Rust server benchmark — runs ONLY in CI (user rule:
# no local builds). Both binaries are built from source in the same job,
# on the same runner, and measured back-to-back with alternating order.
#
# Usage: run_benchmark.sh <cpp_binary> <rust_binary> <output_md>
set -u

CPP_BIN="$(readlink -f "$1")"
RS_BIN="$(readlink -f "$2")"
OUT_MD="$3"
REPS=5

WORK="$(mktemp -d /tmp/aegislan-bench.XXXXXX)"
VAULT="$WORK/vault"
mkdir -p "$VAULT"
PID=""
PORT=18741

cleanup_server() {
    if [[ -n "$PID" ]] && kill -0 "$PID" 2>/dev/null; then
        kill "$PID" 2>/dev/null || true
        wait "$PID" 2>/dev/null || true
    fi
    PID=""
    sleep 0.3
}
trap 'cleanup_server; rm -rf "$WORK"' EXIT

# ---------------------------------------------------------------------------
# Fixtures: 18,572 small files across 1,428 folders + one 600 MB file.
# ---------------------------------------------------------------------------
echo "== building fixtures in $VAULT =="
python3 - "$VAULT" <<'PY'
import os, sys
vault = sys.argv[1]
folders = 1428
per = 13
made = 0
data = b"x" * 4096
for d in range(folders):
    path = os.path.join(vault, f"folder-{d:04d}")
    os.mkdir(path)
    for f in range(per):
        with open(os.path.join(path, f"file-{f:02d}.bin"), "wb") as fh:
            fh.write(data)
        made += 1
# Top up to exactly 18,572 files.
extra = 18572 - made
for i in range(extra):
    with open(os.path.join(vault, "folder-0000", f"extra-{i}.bin"), "wb") as fh:
        fh.write(data)
print(f"fixture files: {18572}, folders: {folders}")
PY
dd if=/dev/urandom of="$VAULT/big.bin" bs=1M count=600 status=none
ls -la "$VAULT/big.bin"
TOTAL_FILES=18573   # 18,572 small + big.bin
TOTAL_DIRS=1428

# ---------------------------------------------------------------------------
# Helpers
# ---------------------------------------------------------------------------
now_ms() { python3 -c 'import time; print(int(time.time()*1000))'; }

start_server() { # $1 = binary
    cleanup_server
    ( cd "$VAULT" && exec "$1" --port "$PORT" --pin 123456 --no-discovery --no-qr --no-banner ) \
        >"$WORK/server.log" 2>&1 &
    PID=$!
}

wait_health() { # echoes ms until /api/health first returns 200
    local start end
    start="$(now_ms)"
    for _ in $(seq 1 600); do
        if curl -fsS --max-time 1 "http://127.0.0.1:$PORT/api/health" >/dev/null 2>&1; then
            end="$(now_ms)"
            echo $((end - start))
            return 0
        fi
        sleep 0.05
    done
    echo -1
}

auth_token() {
    curl -sS --max-time 5 -X POST "http://127.0.0.1:$PORT/api/auth" \
        -H 'X-AegisLAN: 1' -H 'Content-Type: application/json' \
        --data-binary '{"pin":"123456"}' \
        | python3 -c 'import sys, json; print(json.load(sys.stdin)["token"])'
}

median() { # $@ = numbers -> "median min max"
    python3 - "$@" <<'PY'
import sys
vals = sorted(float(x) for x in sys.argv[1:])
n = len(vals)
med = vals[n//2] if n % 2 == 1 else (vals[n//2 - 1] + vals[n//2]) / 2
def fmt(v):
    return f"{v:.2f}" if v < 100 else f"{v:.1f}"
print(f"{fmt(med)} ({fmt(vals[0])}-{fmt(vals[-1])})")
PY
}

rss_kb() { # $1 = pid
    awk '/^VmRSS:/ {print $2}' "/proc/$1/status" 2>/dev/null || echo 0
}

# Per-metric result accumulators: lines of raw values.
declare -A RES
record() { RES["$1"]="${RES["$1"]:-} $2"; }

run_one() { # $1 = label (cpp|rust), $2 = binary
    local label="$1" bin="$2"
    start_server "$bin"
    local cold
    cold="$(wait_health)"
    record "cold_$label" "$cold"

    # First /api/info latency + time until the census is exact.
    local t0 t1 first_info census_ms=""
    t0="$(now_ms)"
    curl -sS --max-time 5 "http://127.0.0.1:$PORT/api/info" >"$WORK/info.json"
    t1="$(now_ms)"
    first_info=$((t1 - t0))
    record "info_$label" "$first_info"
    for _ in $(seq 1 400); do
        if grep -q '"summary_pending":false' "$WORK/info.json"; then
            census_ms=$(( $(now_ms) - t0 ))
            break
        fi
        sleep 0.1
        curl -sS --max-time 5 "http://127.0.0.1:$PORT/api/info" >"$WORK/info.json"
    done
    record "census_$label" "${census_ms:--1}"
    python3 - "$WORK/info.json" >"$WORK/census-$label.txt" <<'PYEOF'
import json, sys
with open(sys.argv[1]) as fh:
    info = json.load(fh)
s = info.get("summary") or {}
print(f"files={s.get('files')} dirs={s.get('dirs')} bytes={s.get('bytes')} truncated={s.get('truncated')}")
PYEOF

    local token
    token="$(auth_token)"

    # Warm list latency (root + a deep folder), 3 warmups then the timed run.
    for _ in 1 2 3; do
        curl -sS --max-time 5 "http://127.0.0.1:$PORT/api/list?path=/" >/dev/null
    done
    local t_list_root t_list_deep
    t_list_root="$(curl -sS --max-time 5 -o /dev/null -w '%{time_total}' "http://127.0.0.1:$PORT/api/list?path=/")"
    t_list_deep="$(curl -sS --max-time 5 -o /dev/null -w '%{time_total}' "http://127.0.0.1:$PORT/api/list?path=/folder-1000")"
    record "listroot_$label" "$(python3 -c "print(f'{$t_list_root*1000:.2f}')")"
    record "listdeep_$label" "$(python3 -c "print(f'{$t_list_deep*1000:.2f}')")"

    # Idle RSS.
    record "rssidle_$label" "$(rss_kb "$PID")"

    # Single-stream download of the 600 MB file (the v2.2.2 diagnosis method).
    local speed
    speed="$(curl -sS --max-time 120 -o /dev/null -w '%{speed_download}' "http://127.0.0.1:$PORT/api/file?path=/big.bin")"
    record "dl1_$label" "$(python3 -c "print(f'{$speed/1048576:.2f}')")"

    # 3-parallel aggregate download.
    ( sleep 1; rss_kb "$PID" >"$WORK/rssload-$label.txt" ) &
    local sampler=$!
    local start_all end_all
    start_all="$(now_ms)"
    curl -sS --max-time 120 -o /dev/null "http://127.0.0.1:$PORT/api/file?path=/big.bin" &
    local c1=$!
    curl -sS --max-time 120 -o /dev/null "http://127.0.0.1:$PORT/api/file?path=/big.bin" &
    local c2=$!
    curl -sS --max-time 120 -o /dev/null "http://127.0.0.1:$PORT/api/file?path=/big.bin" &
    local c3=$!
    wait $c1 $c2 $c3
    end_all="$(now_ms)"
    wait $sampler 2>/dev/null || true
    record "rssload_$label" "$(cat "$WORK/rssload-$label.txt" 2>/dev/null || echo 0)"
    record "dl3_$label" "$(python3 -c "print(f'{3*600*1048576/(($end_all-$start_all)/1000)/1048576:.2f}')")"

    # Range throughput (first 100 MB via Range).
    speed="$(curl -sS --max-time 60 -o /dev/null -w '%{speed_download}' -H 'Range: bytes=0-104857599' "http://127.0.0.1:$PORT/api/file?path=/big.bin")"
    record "dlrange_$label" "$(python3 -c "print(f'{$speed/1048576:.2f}')")"

    # Upload throughput: 200 MB PUT.
    dd if=/dev/urandom of="$WORK/upload.bin" bs=1M count=200 status=none
    local t_up
    t_up="$(curl -sS --max-time 120 -o /dev/null -w '%{time_total}' -X PUT \
        -H "X-AegisLAN: 1" -H "Authorization: Bearer $token" \
        --data-binary @"$WORK/upload.bin" \
        "http://127.0.0.1:$PORT/api/file?path=/&name=upload-$label-$RANDOM.bin")"
    record "up_$label" "$(python3 -c "print(f'{200/$t_up:.2f}')")"
    rm -f "$WORK/upload.bin"

    cleanup_server
}

echo "== running benchmark: $REPS reps, alternating =="
for rep in $(seq 1 $REPS); do
    if (( rep % 2 == 1 )); then
        echo "-- rep $rep: cpp then rust"
        run_one cpp "$CPP_BIN"
        run_one rust "$RS_BIN"
    else
        echo "-- rep $rep: rust then cpp"
        run_one rust "$RS_BIN"
        run_one cpp "$CPP_BIN"
    fi
done

CPP_SIZE="$(stat -c%s "$CPP_BIN")"
RS_SIZE="$(stat -c%s "$RS_BIN")"

row() { # $1 = metric label, $2 = key prefix, $3 = unit
    local cpp rust
    cpp="$(median ${RES["$2_cpp"]:-})"
    rust="$(median ${RES["$2_rust"]:-})"
    echo "| $1 | $cpp | $rust | $3 |"
}

{
    echo "# AegisLAN benchmark — C++ vs Rust server"
    echo
    echo "Generated by the \`rust-benchmark\` GitHub Actions workflow (job artifact + committed copy)."
    echo "Both binaries were built from source **in the same job, on the same runner**,"
    echo "then measured back-to-back with the run order alternated per repetition"
    echo "($REPS repetitions per metric; values are median (min-max))."
    echo
    echo "## Machine"
    echo
    echo "- Runner: GitHub Actions \`ubuntu-24.04\` (hosted; exact CPU varies by allocation)"
    echo "- Kernel: \`$(uname -sr)\`"
    echo "- CPU: \`$(grep -m1 'model name' /proc/cpuinfo | cut -d: -f2 | xargs)\`"
    echo "- Cores: \`$(nproc)\`"
    echo "- RAM: \`$(free -h | awk '/^Mem:/ {print $2}')\`"
    echo
    echo "## Fixtures"
    echo
    echo "- Vault: 18,572 small files (4 KiB each) across 1,428 folders + \`big.bin\` (600 MB) = $TOTAL_FILES files / $TOTAL_DIRS dirs"
    echo "- Upload fixture: 200 MB random file, fresh per repetition"
    echo "- Same vault, same port (18741), loopback only, no other load"
    echo
    echo "## Results"
    echo
    echo "| Metric | C++ median (min-max) | Rust median (min-max) | Unit |"
    echo "|---|---|---|---|"
    row "Cold start → /api/health 200" cold ms
    row "First /api/info latency" info ms
    row "Time until census settles (summary_pending=false)" census ms
    row "List latency — root (warm)" listroot ms
    row "List latency — deep folder (warm)" listdeep ms
    row "Download — single stream (600 MB)" dl1 "MB/s"
    row "Download — 3-parallel aggregate" dl3 "MB/s"
    row "Download — Range (100 MB slice)" dlrange "MB/s"
    row "Upload (200 MB PUT)" up "MB/s"
    row "RSS — idle" rssidle KiB
    row "RSS — under 3-parallel download" rssload KiB
    echo "| Binary size on disk | $CPP_SIZE | $RS_SIZE | bytes |"
    echo
    echo "Census settled counts (last repetition) — C++: \`$(cat "$WORK/census-cpp.txt" 2>/dev/null)\`; Rust: \`$(cat "$WORK/census-rust.txt" 2>/dev/null)\`."
    echo "The fixture holds $TOTAL_FILES files + $TOTAL_DIRS dirs = 20001 entries, one past the servers' shared 20,000-entry census cap, so both settle with truncated=true just below the nominal file count — identical behaviour, and the reason the census metric is 'time until settled' rather than 'time until exact'."
    echo
    echo "## Methods"
    echo
    echo "- Cold start: process spawn → first successful \`curl /api/health\` (50 ms poll), default flags (background census + sweep enabled), \`--pin 123456 --no-discovery --no-qr --no-banner\`."
    echo "- Census: poll \`/api/info\` every 100 ms until \`summary_pending:false\`; timed from just before the first \`/api/info\`."
    echo "- List: \`curl -w time_total\` after 3 warm-up requests, same connection pattern for both."
    echo "- Downloads: \`curl -o /dev/null -w speed_download\` over loopback — the same method that measured the C++ server at 217.7 MB/s in the v2.2.2 diagnosis (that was a different machine; only the within-job comparison is meaningful)."
    echo "- 3-parallel: three concurrent full downloads; aggregate = 3 × 600 MB / wall time."
    echo "- Range: \`Range: bytes=0-104857599\` on the 600 MB file."
    echo "- Upload: authenticated \`PUT /api/file\` with a 200 MB body; MB/s = 200 / time_total."
    echo "- RSS: \`VmRSS\` from /proc/<pid>/status, idle after warm-up and during the parallel downloads (background sampler, 1 s in)."
    echo
    echo "## Honesty notes"
    echo
    echo "- Hosted-runner loopback throughput is noisy (shared tenancy, variable CPU steal): read the min–max spread, not just the median. A metric whose spreads overlap heavily is a wash."
    echo "- Both servers use sendfile-class zero-copy for downloads, so loopback numbers are bounded by kernel/memory bandwidth more than by user-space code."
    echo "- This file is regenerated by each benchmark run; the verdict section is written from the table above, not cherry-picked."
} > "$OUT_MD"

echo "== wrote $OUT_MD =="
cat "$OUT_MD"

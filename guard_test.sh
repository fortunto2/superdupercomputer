#!/bin/bash
# The worker's memory guard end to end (DESIGN.md "Memory and disk guard"): a job that grows to ~600 MB with
# max_rss_mb=200 is killed (oom-cap), requeued by the coordinator with twice the cap (400, then 800) and finally
# completes; its result carries the peak. Generic: the "binary" is a shell script, no adapter.
#   ./guard_test.sh [WORKDIR]      # builds first; uses port 18714
set -u
HERE="$(cd "$(dirname "$0")" && pwd)"
cargo build --release --manifest-path "$HERE/Cargo.toml" -q || exit 1
DUPER="$(cargo metadata --format-version 1 --no-deps --manifest-path "$HERE/Cargo.toml" |
  python3 -c 'import json,sys; print(json.load(sys.stdin)["target_directory"])')/release/duper"
W="${1:-$(mktemp -d "${TMPDIR:-/tmp}/duper-guard.XXXXXX")}"
URL=http://127.0.0.1:18714
export DUPER_TOKEN="guard-$RANDOM$RANDOM"
mkdir -p "$W"
PIDS=()
trap 'for p in "${PIDS[@]}"; do kill "$p" 2>/dev/null; done' EXIT
"$DUPER" serve --listen 127.0.0.1:18714 --dir "$W/coord" --lease-s 8 2> "$W/serve.log" &
PIDS+=($!)
for _ in $(seq 1 100); do curl -s -o /dev/null "$URL/status" && break; sleep 0.1; done
cat > "$W/hog.sh" <<'SH'
#!/bin/sh
[ "$1" = check ] && exit 0
exec python3 -c 'import time; x = bytearray(600 << 20); x[::4096] = b"x" * len(x[::4096]); time.sleep(12); print("{\"ok\": 1}")'
SH
chmod 755 "$W/hog.sh"
SHA=$(shasum -a 256 "$W/hog.sh" | cut -d' ' -f1)
H=(-s -H "Authorization: Bearer $DUPER_TOKEN" -H "Content-Type: application/json")
curl "${H[@]}" -X PUT --data-binary @"$W/hog.sh" "$URL/blob/$SHA" > /dev/null
PLAT=$(uname -s | tr A-Z a-z | sed 's/darwin/macos/')-$(uname -m | sed 's/arm64/aarch64/')
curl "${H[@]}" -X POST "$URL/problem" -d "{\"id\":\"hog\",\"bins\":{\"$PLAT\":\"$SHA\"},\"check\":{\"argv\":[\"{bin}\",\"check\"],\"timeout_s\":10}}" > /dev/null
curl "${H[@]}" -X POST "$URL/jobs" -d '[{"problem":"hog","key":"k1","argv":["{bin}"],"inputs":{},"timeout_s":120,"max_rss_mb":200,"label":"t"}]' > /dev/null
"$DUPER" work --server "$URL" --name g1 --slots 1 --cache "$W/cache" --force full --poll 2 2> "$W/w.log" &
PIDS+=($!)
ok=1
for _ in $(seq 1 120); do
  r=$(curl "${H[@]}" -X POST "$URL/results" -d "{\"problem\":\"hog\"}")
  if echo "$r" | grep -q '"exit":0'; then ok=0; break; fi
  sleep 1
done
echo "$r" | python3 -c 'import json,sys
for f in json.load(sys.stdin): print("result:", f["result"]["exit"], "peak", f["result"]["peak_rss_mb"], "MB", f["result"]["killed"] or "-")' 2>/dev/null
grep -c "killed: oom-cap" "$W/w.log" | sed 's/^/oom-cap kills: /'
grep "oom-cap on" "$W/serve.log"
kills=$(grep -c "killed: oom-cap" "$W/w.log")
[ "$ok" = 0 ] && [ "$kills" = 2 ] && echo "GUARD PASS" || { echo "GUARD FAIL (workdir $W)"; exit 1; }

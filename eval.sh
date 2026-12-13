#!/bin/bash
# The pool's fixed evaluator (DESIGN.md "Evaluator"): a local coordinator + 2 workers compute pi(10^8) through the
# toy adapter (examples/primes.rs); the sum must equal the known 5761455.
# Run 2 kills worker w1 (SIGKILL, by PID) while it holds a job, restarts it, and must still end complete and equal.
# Run 3 restarts the coordinator while both workers hold jobs: no lease may be lost (workers re-report them).
#
#   ./eval.sh [WORKDIR]      # builds first; uses port 18713 on localhost
# Env: N=100000000 CHUNK=2500000 SLOTS=2
set -u
HERE="$(cd "$(dirname "$0")" && pwd)"
cargo build --release --bins --examples --manifest-path "$HERE/Cargo.toml" -q || exit 1
T="${CARGO_TARGET_DIR:-$HERE/target}/release"
DUPER="$T/duper"
PRIMES="$T/examples/primes"
N="${N:-100000000}"
CHUNK="${CHUNK:-2500000}"
SLOTS="${SLOTS:-2}"
W="${1:-$(mktemp -d "${TMPDIR:-/tmp}/duper-eval.XXXXXX")}"
PORT=18713
URL="http://127.0.0.1:$PORT"
export DUPER_TOKEN="eval-$RANDOM$RANDOM"
mkdir -p "$W"
PIDS=()
trap 'kill "${PIDS[@]}" 2>/dev/null' EXIT

serve() {
  "$DUPER" serve --listen "127.0.0.1:$PORT" --dir "$W/coord" --lease-s 8 2>> "$W/serve.log" &
  SPID=$!
  PIDS+=("$SPID")
  for _ in $(seq 1 100); do curl -s -o /dev/null "$URL/status" && break; sleep 0.1; done
}
serve
worker() {  # name -> pid in $WPID
  "$DUPER" work --server "$URL" --name "$1" --slots "$SLOTS" --cache "$W/cache-$1" --force full --poll 2 \
    --release-after 30 2>> "$W/$1.log" &
  WPID=$!
  PIDS+=("$WPID")
}
worker w1; W1=$WPID
worker w2; W2=$WPID
adapter() { "$PRIMES" --server "$URL" --state "$W/$1" --n "$N" --chunk "$CHUNK" 2>> "$W/adapter.log"; }

ok=0
t0=$(date +%s)
echo "== run 1: 2 workers"
adapter st1 | tee "$W/run1.txt"
t1=$(date +%s)
grep -q PASS "$W/run1.txt" || { echo "FAIL run 1"; ok=1; }

echo "== run 2: w1 killed mid-job"
adapter st2 > "$W/run2.txt" &
B=$!
PIDS+=("$B")
killed=0
for _ in $(seq 1 600); do
  # one pgrep right before the kill: a job seen earlier may have finished since (the kill then tests nothing)
  kids=$(pgrep -P "$W1" | tr '\n' ' ')
  if [ -s "$W/st2/done.jsonl" ] && [ -n "$kids" ]; then
    kill -9 "$W1"; killed=1
    echo "killed w1 (pid $W1) holding jobs: $kids"
    break
  fi
  sleep 0.05
done
[ "$killed" = 1 ] || { echo "FAIL: w1 never held a job"; ok=1; }
sleep 3
worker w1; W1=$WPID   # restarted: reaps the orphan job, re-posts its outbox
wait "$B"
cat "$W/run2.txt"
t2=$(date +%s)
grep -q PASS "$W/run2.txt" || { echo "FAIL run 2"; ok=1; }
rq=$(grep -c expired "$W/serve.log")
echo "requeued leases: $rq"
[ "$rq" -ge 1 ] || { echo "FAIL run 2: no lease requeued, so the kill hit no running job"; ok=1; }

echo "== run 3: coordinator restarted mid-run"
e0=$(grep -c expired "$W/serve.log"); l0=$(cat "$W"/w*.log | grep -c ' lost')
adapter st3 > "$W/run3.txt" &
B=$!
PIDS+=("$B")
restarted=0
for _ in $(seq 1 600); do
  if [ "$(pgrep -P "$W1" | wc -l)" -gt 0 ] && [ "$(pgrep -P "$W2" | wc -l)" -gt 0 ]; then
    kill "$SPID"; wait "$SPID" 2>/dev/null; sleep 1; serve; restarted=1; break
  fi
  sleep 0.05
done
[ "$restarted" = 1 ] || { echo "FAIL: workers never held jobs together"; ok=1; }
wait "$B"
cat "$W/run3.txt"
grep -q PASS "$W/run3.txt" || { echo "FAIL run 3"; ok=1; }
e1=$(grep -c expired "$W/serve.log"); l1=$(cat "$W"/w*.log | grep -c ' lost')
echo "run 3: leases requeued $((e1-e0)), lost by workers $((l1-l0))"
[ "$((e1-e0+l1-l0))" = 0 ] || { echo "FAIL run 3: a coordinator restart lost work"; ok=1; }
"$DUPER" status --server "$URL" > "$W/status.json"
python3 -c "
import json; s=json.load(open('$W/status.json'))
for w in s['workers']: print(w['name'], w['mode'], 'done', w['done'], 'cpu_s', w['cpu_s'], 'checks', w['checks'])
print('queue', s['problems'])"
echo "wall: run1 $((t1-t0)) s, run2 $((t2-t1)) s; workdir $W"
[ "$ok" = 0 ] && echo "EVAL PASS" || echo "EVAL FAIL"
exit $ok

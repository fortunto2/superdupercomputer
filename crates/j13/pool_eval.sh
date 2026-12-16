#!/bin/bash
# J13 on the pool core (SuperDuperComputer): a local coordinator + 2 workers solve the known-answer H cells 175
# (16,10,6) and 187 (18,12,7), cubed, through the J13 adapter; the class sets must equal `j13 bench`'s.
# Run 2 kills worker w1 (SIGKILL, by PID) while it holds a cube, restarts it, and must still end complete and equal.
# Run 3 restarts the coordinator while both workers hold cubes: no lease may be lost (workers re-report them).
#
#   ./pool_eval.sh [WORKDIR]    # needs: duper (the core) and j13 (-F native) built; port 18713 on localhost
# Env: DUPER=path J13=path CUBES=8 SLOTS=2
set -u
HERE="$(cd "$(dirname "$0")" && pwd)"
T="${CARGO_TARGET_DIR:-$(cd "$HERE" && cargo metadata --no-deps --format-version 1 | python3 -c 'import json,sys; print(json.load(sys.stdin)["target_directory"])')}/release"
DUPER="${DUPER:-$T/duper}"
J13="${J13:-$T/j13}"
CUBES="${CUBES:-8}"
SLOTS="${SLOTS:-2}"
W="${1:-$(mktemp -d "${TMPDIR:-/tmp}/j13-pool-eval.XXXXXX")}"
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

ok=0
t0=$(date +%s)
echo "== run 1: 2 workers"
"$J13" bench h175s h187s --cubes "$CUBES" --state "$W/st1" --pool "$URL" | tee "$W/run1.tsv"
t1=$(date +%s)
[ "$(grep -c 'True	True$' "$W/run1.tsv")" = 2 ] || { echo "FAIL run 1"; ok=1; }

echo "== run 2: w1 killed mid-cube"
"$J13" bench h175s h187s --cubes "$CUBES" --state "$W/st2" --pool "$URL" > "$W/run2.tsv" &
B=$!
PIDS+=("$B")
# wait until w1 runs a cube of the 187 cell (a child process), then SIGKILL the worker itself
killed=0
for _ in $(seq 1 600); do
  # one pgrep right before the kill: a job seen earlier may have finished since (the kill then tests nothing)
  kids=$(pgrep -P "$W1" | tr '\n' ' ')
  if grep -q '^h175s' "$W/run2.tsv" && [ -n "$kids" ]; then
    kill -9 "$W1"; killed=1
    echo "killed w1 (pid $W1) holding jobs: $kids"
    break
  fi
  sleep 0.1
done
[ "$killed" = 1 ] || { echo "FAIL: w1 never held a cube"; ok=1; }
sleep 3
worker w1; W1=$WPID   # restarted: reaps the orphan job, re-posts its outbox
wait "$B"
cat "$W/run2.tsv"
t2=$(date +%s)
[ "$(grep -c 'True	True$' "$W/run2.tsv")" = 2 ] || { echo "FAIL run 2"; ok=1; }
for d in "$W"/st2/*; do
  n=$(wc -l < "$d/cubes.txt"); done_=$(grep -c '"status": "done"' "$d/status.jsonl")
  echo "$(basename "$d"): cubes $n, done rows $done_"
done
rq=$(grep -c expired "$W/serve.log")
echo "requeued leases: $rq"
[ "$rq" -ge 1 ] || { echo "FAIL run 2: no lease requeued, so the kill hit no running job"; ok=1; }

echo "== run 3: coordinator restarted mid-run"
e0=$(grep -c expired "$W/serve.log"); l0=$(cat "$W"/w*.log | grep -c ' lost')
"$J13" bench h175s h187s --cubes "$CUBES" --state "$W/st3" --pool "$URL" > "$W/run3.tsv" &
B=$!
PIDS+=("$B")
restarted=0
for _ in $(seq 1 600); do
  if [ "$(pgrep -P "$W1" | wc -l)" -gt 0 ] && [ "$(pgrep -P "$W2" | wc -l)" -gt 0 ]; then
    kill "$SPID"; wait "$SPID" 2>/dev/null; sleep 1; serve; restarted=1; break
  fi
  sleep 0.1
done
[ "$restarted" = 1 ] || { echo "FAIL: workers never held cubes together"; ok=1; }
wait "$B"
cat "$W/run3.tsv"
[ "$(grep -c 'True	True$' "$W/run3.tsv")" = 2 ] || { echo "FAIL run 3"; ok=1; }
e1=$(grep -c expired "$W/serve.log"); l1=$(cat "$W"/w*.log | grep -c ' lost')
echo "run 3: leases requeued $((e1-e0)), lost by workers $((l1-l0))"
[ "$((e1-e0+l1-l0))" = 0 ] || { echo "FAIL run 3: a coordinator restart lost work"; ok=1; }
"$DUPER" status --server "$URL" > "$W/status.json"
python3 -c "
import json,sys; s=json.load(open('$W/status.json'))
for w in s['workers']: print(w['name'], w['mode'], 'done', w['done'], 'cpu_s', w['cpu_s'], 'checks', w['checks'])
print('queue', s['problems'])"
echo "wall: run1 $((t1-t0)) s, run2 $((t2-t1)) s; workdir $W"
[ "$ok" = 0 ] && echo "EVAL PASS" || echo "EVAL FAIL"
exit $ok

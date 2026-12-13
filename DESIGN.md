# SuperDuperComputer: design

A generic job pool for problems with a cheap automatic check. Any such problem plugs in through a small adapter;
the queue, leases, worker policy, status JSON and deploy stay the same for every problem.

Metric the design is judged by: steps for a new machine to join. Target: 2 (copy `duper`, run
`duper work --server URL` with the token in the environment).

## Parts

```
duper serve    coordinator: blob store, job queue with leases, worker registry, /status JSON. Knows no problem.
duper work     worker: dials out only, leases jobs, runs them under the owner policy, posts results.
duper status   prints the coordinator's /status (a dashboard reads the same JSON).
duper top      the same as a live terminal dashboard (done %, computers, speed, machines, queue).
adapter        the problem's own driver, a client of the coordinator (examples/primes.rs is the toy one).
```

The coordinator and the worker never parse job inputs or outputs. Everything problem-specific lives in the
adapter and in the pinned binary the jobs run. The adapter's generic half (register builds, drive a batch, a
ledger) is the library module `duper::adapter`.

## Contract

### Problem (registered by the adapter, idempotent)

```json
{"id": "primes", "bins": {"macos-aarch64": "<sha256>", "linux-x86_64": "<sha256>"},
 "check": {"argv": ["{bin}", "check"], "timeout_s": 60}}
```

- `bins`: one pinned executable per platform, uploaded as a blob. A worker runs only binaries it fetched by
  sha256 and verified. A platform without a binary gets no jobs of that problem.
- `check`: the known-answer test. Exit 0 = pass. A worker runs it once per binary sha before it accepts any job
  of that binary, and reports the result; a failed check means the coordinator does not lease that problem's
  jobs to that worker (retried after 10 min, it may have been the machine). A new binary is a new sha, so it is
  checked again.

### Job (submitted by the adapter, idempotent by `key`)

```json
{"problem": "primes", "key": "0-2500000", "argv": ["{bin}", "count", "0", "2500000"],
 "inputs": {}, "timeout_s": 600, "max_output": 4096, "priority": 0, "label": "n=100000000"}
```

- `argv` template: `{bin}` = the problem's binary for the worker's platform, `{in:NAME}` = the path of input
  blob NAME (`inputs: {NAME: sha256}`) in the worker's blob cache, shared by every job on that worker: read it,
  never write it. Nothing else is substituted.
- `priority` (default 0): higher is leased first, equal ones in submission order. A resubmitted job keeps its
  queue position and takes the new priority.
- `label` (default ""): the adapter's grouping for the dashboard; updated on resubmit like `priority`.
  `/status` shows `problems.<id>.labels.<label> = {queued, leased, held}` and `leases` =
  `[{lease, problem, label, key, worker, since}]`. Keys and labels only: no inputs, no outputs.
- `max_rss_mb`, `max_tmp_mb` (0 = worker defaults): see "Memory and disk guard". `min_ram_mb` is set by the
  coordinator after an oom-cap kill.
- Output schema (fixed, the same for every problem): `{"exit", "stdout", "cpu_s", "wall_s", "worker",
  "peak_rss_mb", "killed"}`. stdout is capped at `max_output` bytes (a longer one fails the job). The binary is
  expected to print one machine-readable result on stdout; the pool does not look.
- `key` makes submission idempotent: a key already queued, leased or finished (not yet acked) is not added
  twice, so an adapter that restarts simply resubmits everything that is not done in its own state.

### Adapter (the problem's side, four functions)

| function | what | toy (`examples/primes.rs`) |
|---|---|---|
| split(state) -> jobs | the work still missing, as jobs | ranges [lo, hi) not yet in `done.jsonl` |
| merge(result) -> state | write one result into the problem's own state | append `{key, count}`, then ack |
| done/verify(state) | whether the state is complete and correct | all ranges present; sum = known pi(10^k) |
| known answer | the `check` argv above | `primecount check`: pi(10^5) = 9592 |

The adapter owns the truth (its state directory). The coordinator holds a work list derived from it. Losing the
coordinator loses nothing that finished: results not yet taken by the adapter are on the coordinator's disk,
and anything else is resubmitted by the adapter from its state. Guide: [docs/adapters.md](docs/adapters.md).

### HTTP API (JSON, `Authorization: Bearer <token>` on every call)

| call | who | |
|---|---|---|
| `PUT /blob/<sha>`, `GET /blob/<sha>`, `HEAD /blob/<sha>` | adapter, worker | content-addressed; the server checks the sha |
| `POST /problem` | adapter | register or update a problem |
| `GET /problem/<id>` | worker | bins + check |
| `POST /jobs` | adapter | submit a list of jobs; answers `{"added": n}` |
| `POST /results` `{"problem", "keys"?}` | adapter | finished results (all, or of the given keys) |
| `POST /cancel` `{"problem", "keys"}` | adapter | drop queued jobs (the adapter's budget ran out) |
| `POST /ack` `{"problem", "keys"}` | adapter | the adapter merged them: the coordinator forgets them |
| `POST /lease` | worker | `{worker, platform, mode, ram_mb}` -> a job or 204 |
| `POST /beat` | worker | keeps leases alive; answers lost leases and `lease_s` (the worker beats every lease_s/4). `held` = (lease, job id) pairs: a restarted coordinator re-adopts them and, if its state had open jobs, grants no new lease for its first lease_s/2, so a coordinator restart loses nothing (eval run 3) |
| `POST /done` | worker | `{lease, id, result}`; a result for a key already finished is dropped |
| `POST /release` | worker | `{lease, id, reason}`: back to the queue at once (paused too long, check failed) |
| `POST /check` | worker | `{worker, problem, bin, pass, detail}` |
| `GET /status` | dashboard | workers, modes, resources, per-problem counts. Never job inputs, argv or outputs |

Leases: a leased job whose worker has not beaten for `lease_s` (default 120 s) goes back to the queue. A late
result of a re-leased job is still accepted if the key is not finished yet (first result wins).

Persistence (coordinator dir): `blobs/<sha>`, `problems/<id>.json`, `jobs/<problem>/<key-sha>.json` (queued),
`results/<problem>/<key-sha>.json` (finished, not yet acked), `workers.json` (per-worker totals). Leases live in
memory and are rebuilt from the workers' beats after a restart.

### Transport and trust

Workers only dial out: no port is opened on a worker, so a laptop behind any NAT joins. The coordinator listens
on one HTTP port; put it on a LAN address, a mesh VPN address (WireGuard, Tailscale and the like) or behind a
TLS-terminating tunnel. Plain HTTP on the open internet is not supported: the token would travel in clear.

One shared pool token (`--token-file` or `DUPER_TOKEN`, never argv, which `ps` shows); each worker sends a name
for the dashboard. Every machine with the token can submit jobs, and a job runs an arbitrary binary on every
worker, so the token is as powerful as a shell account on every worker: give it only to machines and people you
trust with that. A worker runs jobs as its own user, in its own scratch directory; it is not a sandbox.

The coordinator and the workers log job counts, job keys and timings, never inputs or outputs, and `/status`
exposes no inputs or outputs either (it shows keys and labels as submitted, so keep those opaque): a pool can work on results that are not public yet. Results are trusted as computed: a
public pool with untrusted workers would need every job computed twice by different workers (a `replicas` field
and a compare in the coordinator; not built).

## Worker policy

Checked every `poll` (default 30 s), reported in every beat:

| mode | when | what the worker does |
|---|---|---|
| full | on AC, home (or no home set), user idle, cool | runs `slots` jobs |
| ac-low | thermal pressure moderate, or `--busy-low` while the user is active | runs at background priority (nice 19 / macOS background QoS) |
| busy | user input within `--idle` minutes (default 10; 0 = ignore), unless nobody can be there: lid shut, login window, screen locked (macOS) | paused |
| heat | thermal pressure heavy (macOS level >= 2, Linux > 90 C); kept until nominal | paused |
| battery | not on AC | paused |
| elsewhere | `--home-gw MAC` set and the default gateway's MAC differs | paused |
| low-mem | available memory < 15% of RAM, or swap grew > 10% of RAM | running jobs go on, no new ones |
| low-disk | free disk on the cache volume (macOS: also `/`) < 10 GB | running jobs go on, no new ones |

Local settings without root or a restart: `<cache>/config.json`, re-read every poll: `{"home_gw": "MAC"}` (""
= anywhere); `{"server": "URL"}` overrides `--server` at start.

Paused = the job's process group gets SIGSTOP (nothing lost); no new leases. Paused longer than `--release-after`
(default 10 min) = the jobs are killed and released, so they go to another machine.

Probes: macOS `pmset -g batt`, `notifyutil -g com.apple.system.thermalpressurelevel`, `ioreg -c IOHIDSystem`
(HIDIdleTime), `route -n get default` + `arp -n`. Linux `/sys/class/power_supply/*/online`,
`/sys/class/thermal/thermal_zone*/temp`, `/proc/net/route` + `/proc/net/arp`; idle is unknown on a headless
Linux (never busy). Under WSL the idle time is the Windows user's (GetLastInputInfo through powershell.exe). It is
per Windows session: read from an ssh session it can say 109 min while the user's own session says 0, so a WSL
worker must start inside the user's session: a logon task, `schtasks /create /tn duper-worker /sc onlogon /it
/tr "conhost.exe --headless wsl.exe -e <path>/run.sh"`.

Known limit: macOS Local Network privacy hides the ARP table from a fresh unsigned binary, so `--home-gw` reads
`elsewhere` until the terminal that starts the worker has Local Network access; `duper mode --home-gw MAC` shows
what the worker sees. The installed LaunchDaemon is not affected. The worker keeps the Mac awake only while a job
runs (`caffeinate -i -w`); sleep with the lid shut stays the OS's decision.

## Memory and disk guard

Added after a leaking job reached 44 GB RSS on a 32 GB Mac.

Per job (every 5 s, one `ps`/`/proc` pass for all jobs): the RSS of the job's process group; over its cap
(`max_rss_mb`, 0 = min(25% of the worker's RAM, 4 GB)) the group is killed and the result says
`killed: "oom-cap"` with `peak_rss_mb`. The coordinator does not deliver it: the job goes back to the queue with
twice the cap and `min_ram_mb` = 4x the old cap, leased only to workers with that much RAM; while none has it,
it waits and counts as `held` in `/status`. The job runs in its own scratch dir `<cache>/run/<lease>/` (cwd,
removed afterwards); over `max_tmp_mb` (0 = 4 GB, checked every 30 s) it is killed with `killed: "disk-cap"`,
delivered to the adapter as a failed job.

Per machine (every poll, on top of the power mode, a forced one too): `low-mem` and `low-disk` as in the table.
Swap is judged by growth above the lowest level the worker has seen, not by level: macOS keeps old swap long
after the pressure is gone (10.8 GB swap with 14 GB available on a 32 GB Mac). Beats and `/status` carry
`ram_mb`, `avail_mb`, `swap_mb`, `disk_free_mb`. Test: `./guard_test.sh`.

## Deploy

Coordinator: `duper serve --listen 0.0.0.0:8713 --dir /var/lib/duper --token-file token`, under systemd or
launchd with restart on exit (the release build aborts on a panic instead of limping on with a poisoned lock;
a restart loses nothing).

Worker that survives reboots: copy the `duper` file and the token, then
`sudo ./duper install --server http://HOST:8713 --token-file token [--home-gw MAC] -- --slots 6`.
macOS: a LaunchDaemon `org.superdupercomputer.worker` (a daemon, because Local Network privacy denies a detached
user process the LAN); Linux: systemd `duper-worker.service`. Both run as the sudo user from `~/duper` (or
`--dir`), restart on exit and at boot; `--uninstall` removes the service. Binary update: replace the file, kill
the worker PID. Without systemd (an appliance, WSL) the system's own boot hook runs a restart loop.

The problem's binary comes from the coordinator by sha256; nothing else is installed.

## Evaluator (fixed)

`./eval.sh`: coordinator + 2 workers on localhost, the toy adapter computes pi(10^8) in 40 ranges; the sum must
equal 5761455. Run 2 SIGKILLs worker w1 while it holds jobs and restarts it; run 3 restarts the coordinator
while both workers hold jobs. Every run must end complete and equal; run 3 must lose no lease.

Measured 2026-12-13 (Apple M5, localhost, 2 workers x 2 slots): three PASS runs, about 11 s wall each; run 2
requeued exactly the 2 leases w1 held; run 3 requeued 0 and lost 0.

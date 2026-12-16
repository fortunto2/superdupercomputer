# SuperDuperComputer

[![DOI](https://zenodo.org/badge/DOI/10.5281/zenodo.25141248.svg)](https://doi.org/10.5281/zenodo.25141248)

Results computed with it, one verify script each: https://github.com/fortunto2/discovery-lab-results

Used by [romanoff-c45](https://github.com/fortunto2/romanoff-c45) for the pool computations behind the lower bound on [Romanoff's constant](https://doi.org/10.5281/zenodo.25206004) (R₀ tail, weights, final cells and evaluator).

Your family already owns a supercomputer. It is asleep in the bedrooms, on the sofa and under the TV.
SuperDuperComputer wakes it up while nobody is using it and makes it grind through your exact search: prime
counts, SAT cubes, graph enumerations, the lemma your AI agent swears is true for every n < 10^9.

One static binary, `duper` (2.5 MB on macOS arm64), does both sides:

- `duper serve` on one always-on machine: a job queue with leases, a content-addressed blob store, `/status` JSON.
- `duper work` on every other machine: dials out, leases a job, runs it only while the owner is not using the
  machine, posts the result.

Workers only dial out, so a laptop behind any home router joins without opening a port. A job is a pinned
binary (any language) plus an argv template, and every binary passes a known-answer check on each worker before
its first job there.

## Workspace

The [MIT license](LICENSE) covers the scheduler and original research code except
`crates/sunflower` and `crates/sunflower-search`, which use CC BY-NC-SA 4.0.

- [J13](crates/j13/) searches linear hypergraphs and reproduces small census cases (5b).
- [Sunflower search](crates/sunflower-search/) explores improvements to 49a blocks.
- [Romanoff survey checks](crates/romanoff-survey-checks/) replay the survey’s arithmetic.
- [Singular series](crates/singular-series/) bounds seven constants with integer arithmetic.
- [`crates/romanoff`](crates/romanoff/) computes density bounds for p + bᵏ (45a).
  Its [README](crates/romanoff/README.md) covers the C₄₅ replay and the optional pool adapter.
- [`crates/sunflower`](crates/sunflower/) is a Rust port of Fultz's 49a verifier.
  See its [README](crates/sunflower/README.md) for attribution.

## Quick start

Coordinator (any always-on Mac or Linux box):

```bash
export DUPER_TOKEN=$(openssl rand -hex 16)        # share it with your workers, not with the world
duper serve --listen 0.0.0.0:8713 --dir ./duper-state
```

Each worker:

```bash
export DUPER_TOKEN=<the same token>
duper work --server http://<coordinator>:8713
```

Give it something to do: the toy adapter counts the primes below 10^8 in 40 jobs and checks the sum against the
known pi(10^8) = 5761455.

```bash
cargo build --release --examples
DUPER_TOKEN=... target/release/examples/primes --server http://<coordinator>:8713 --state ./primes-state
# pi(100000000) = 5761455  known = 5761455  PASS  (40 ranges, 10.6 s)
duper top --server http://<coordinator>:8713      # live dashboard: done, computers, speed, machines, queue
duper mode                                        # what this machine's policy says right now, and why
```

A coordinator restarted with open jobs hands out new ones after `lease_s/2` (60 s): that is the time workers
get to re-report what they already hold, which is what makes a restart lossless. A fresh one starts at once.

```
SuperDuperComputer  0.1.0  up 61 s

DONE        23%  █████░░░░░░░░░░░░░░░  23 of 100 jobs
COMPUTERS 1 of 2  ·  3 of 3 slots busy
SPEED     2699 jobs/h · ~110 s left

worker                 platform         mode          jobs    done   CPU-h    seen
attic-linux            macos-aarch64    ac-low         3/3       5     0.0     0 s
kitchen-mac            macos-aarch64    full           0/2      18     0.0    30 s

queue primes: 74 queued, 3 running, 0 unacked
```

`duper status` prints the same data as JSON for your own dashboard.
`duper stop --server <url> <problem> [--label L]` stops a problem now: its queued jobs are dropped and
the running ones are killed on every worker within one beat.
`duper title --server <url> <problem> [--label L] "<title>"` names a campaign for dashboards: `/status` then
carries, per problem and per label, its title, finished jobs (kept across coordinator restarts), jobs per hour
over the last 30 min and an ETA. Workers silent for over an hour move to a `gone` list.

To keep a worker running across reboots: `sudo duper install --server http://<coordinator>:8713 --token-file
token -- --slots 6` (a LaunchDaemon on macOS, a systemd unit on Linux; `--uninstall` removes it).

## The owner comes first

The policy runs on every worker, every 30 s. It exists so that you can put the worker on your parents' laptop
and still be invited for dinner.

| the machine is | the worker |
|---|---|
| on AC, at home, nobody typing for 10 min, cool | runs `--slots` jobs (default: all hardware threads) |
| warm (thermal pressure moderate), or someone typing with `--busy-low` | runs at background priority |
| in use: keyboard or mouse within `--idle` minutes | pauses (SIGSTOP, nothing lost) |
| lid shut, at the login window, screen locked | counts as nobody there: runs |
| hot (thermal pressure heavy, Linux > 90 C) | pauses until nominal |
| on battery | pauses |
| away from home (`--home-gw MAC`: the router's MAC differs) | pauses |
| short of memory (< 15% available or swap growing) or disk (< 10 GB) | finishes its jobs, takes no new ones |

Paused for longer than 10 min (`--release-after`), the worker kills its jobs and hands them back, so another
machine picks them up. Each job also has caps: RSS (default min(25% of RAM, 4 GB)) and scratch disk (4 GB). A
job over its RSS cap is killed and requeued with twice the cap, only to machines with at least 4x the old cap
in RAM. Details: [DESIGN.md](DESIGN.md#worker-policy).

## Safety model

- **Nothing is lost when anything dies.** A job is leased, not handed over: a worker that stops beating for
  `--lease-s` (120 s) loses its leases and the jobs go back to the queue. Kill a worker with SIGKILL, kill the
  coordinator, unplug a laptop: the evaluator does all three and still gets every result exactly once.
- **The adapter owns the truth.** Results wait on the coordinator's disk until your adapter acks them; the
  adapter writes them into its own state first. Submission is idempotent by key, so an adapter that restarts
  just resubmits what its state says is missing.
- **Known answer before work.** A problem registers one binary per platform by sha256 and a `check` command.
  Each worker runs the check once per binary before any job of it; a failing machine gets no jobs of that
  problem. A new binary is a new sha and is checked again.
- **Each blob downloads once per worker**, verified by sha256, then cached.
- **The token is a shell account.** Whoever holds it can run any binary on every worker, as the worker's user.
  Use it only among machines and people you trust that much, and keep the coordinator on a LAN or a VPN
  (WireGuard, Tailscale) or behind a TLS tunnel: the protocol is plain HTTP. The worker is not a sandbox.
- **Quiet by design.** Logs and `/status` carry counts, job keys, labels and timings, never job inputs or outputs,
  so a pool can work on results you have not published yet. Keys and labels are shown as you submitted them: make
  them opaque (a hash) if the names themselves would say too much.

## Write an adapter

An adapter is your problem's driver, a client of the coordinator, with four functions: **split** (the work still
missing, as jobs), **merge** (write a result into your state, then ack), **done/verify** (complete and correct?)
and a **known answer** (the check every worker runs). [docs/adapters.md](docs/adapters.md) walks through
[examples/primes.rs](examples/primes.rs) (about 150 lines on `duper::adapter`, its binary is
[examples/primecount.rs](examples/primecount.rs)). The HTTP API is small JSON: any language can be an adapter.

## When to use something else

| | use it when | why not here |
|---|---|---|
| **SuperDuperComputer** | 2-50 machines you own, mostly laptops and desktops people use; independent CPU jobs with a checkable answer; you want it running tonight | |
| [BOINC](https://boinc.berkeley.edu) | you want thousands of strangers' computers | a project server is an Apache + MySQL stack, and untrusted hosts need redundant computing and validation. We trust our workers and run nothing twice |
| [HTCondor](https://htcondor.org) | a lab, department or campus pool | it invented desktop cycle scavenging and its policy language does more than ours (START/SUSPEND on keyboard idle, checkpointing, matchmaking), but a pool is several daemons and a config language to learn |
| [Ray](https://www.ray.io) | Python tasks and actors on a cluster you control, ML | nodes must reach each other; no notion of an owner using the machine |
| [Dask](https://www.dask.org) | parallel NumPy/pandas on a cluster or one big machine | same: workers are servers, data moves between them |
| [Kueue](https://lib.rs/crates/kueue) | Rust server/worker job queue for machines that are always yours to use | the closest architecture to ours; no owner policy, no known-answer check, no memory caps |
| [GNU parallel](https://www.gnu.org/software/parallel/) `--sshlogin` | a one-off batch over machines you can ssh into | needs inbound ssh to every machine and a shell for each run; nothing survives a laptop leaving |
| [runwhenidle](https://github.com/perk11/runwhenidle) | pausing one long process on your own Linux desktop | the pause part only (X11), no queue |

Non-goals: untrusted workers, jobs that talk to each other, GPU scheduling, big data (blobs live on the
coordinator's disk and move over one HTTP port), a native Windows worker (run the Linux binary under WSL; the
coordinator and `status` run natively), anything a scheduler for a real cluster does better.

## Build

```bash
cargo build --release                        # target/release/duper
cargo test && ./guard_test.sh && ./eval.sh   # unit tests, memory guard, the end-to-end evaluator
```

Release binaries (CI builds the same on a `v*` tag, see `.github/workflows/release.yml`):

| platform | command |
|---|---|
| macOS arm64 | `cargo build --release --target aarch64-apple-darwin` |
| Linux x86_64, static | `rustup target add x86_64-unknown-linux-musl && cargo build --release --target x86_64-unknown-linux-musl` (on macOS: `cargo zigbuild` with the same target) |
| Windows x86_64 | `cargo build --release --target x86_64-pc-windows-msvc` (coordinator and `status`; workers run the Linux binary under WSL) |

Job binaries built for static Linux should not use musl's own `malloc`: it is slow under many threads
and allocation-heavy loops. One of our kernels, with ~100 copies running on one 384-thread box, took
58-68 s as a musl static binary against 33 s with mimalloc (identical output); alone on a small box the
gap was 5%. Two lines fix it:

```toml
[target.'cfg(target_env = "musl")'.dependencies]
mimalloc = { version = "0.1", default-features = false }
```

```rust
#[cfg(target_env = "musl")]
#[global_allocator]
static GLOBAL: mimalloc::MiMalloc = mimalloc::MiMalloc;
```

## Origin

Built at [SuperDuperAI](https://superduperai.co/?src=github-superdupercomputer) for our AI-driven math search: agents propose, exact programs
check, and the family's computers grind overnight.

<!-- related-works:start -->
## Related works

- SuperDuperComputer v0.1.0 (release) — [DOI 10.5281/zenodo.25141249](https://doi.org/10.5281/zenodo.25141249) · [GitHub](https://github.com/fortunto2/superdupercomputer/releases/tag/v0.1.0)
- Romanoff's constant: new upper and lower bounds and a rigorous enclosure of R_0 (paper) — [DOI 10.5281/zenodo.25206004](https://doi.org/10.5281/zenodo.25206004) · [Hexagon 2612.02030](https://hexagonmath.org/abs/2612.02030)
- SuperDuperComputer: exact search on the computers a family already owns (note) — [DOI 10.5281/zenodo.25156977](https://doi.org/10.5281/zenodo.25156977)
- Romanoff’s constant and general-base density certificates (software) — [DOI 10.5281/zenodo.24796676](https://doi.org/10.5281/zenodo.24796676) · [GitHub](https://github.com/fortunto2/romanoff-c45)
- Upper and lower bounds for the density of the integers p+b^k for b=3,5,6,7,10 (note) — [DOI 10.5281/zenodo.25206022](https://doi.org/10.5281/zenodo.25206022)
- Discovery Lab: verified results (tool) — [GitHub](https://github.com/fortunto2/discovery-lab-results)
- SuperDuperComputer: a job pool for exact search on the computers a family already owns (tool) — [DOI 10.5281/zenodo.25141248](https://doi.org/10.5281/zenodo.25141248) · [GitHub](https://github.com/fortunto2/superdupercomputer)
<!-- related-works:end -->

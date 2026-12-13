# Changelog

Format: [Keep a Changelog](https://keepachangelog.com); versions: [SemVer](https://semver.org). The HTTP API
and the job/result JSON are the public contract; a change to them is a minor bump before 1.0, a major after.

## [0.1.1] - 2026-12-13

### Added
- CITATION.cff and .zenodo.json (author metadata for the Zenodo DOI 10.5281/zenodo.25141248).
- `duper stop <problem> [--label L]` and `POST /stop`: drop a problem's queued jobs and kill its running
  ones (each worker sees the lease as lost on its next beat). `/cancel` keeps its meaning (queued only).

## [0.1.0] - 2026-12-13

First public release, extracted from the job pool we run for exact searches at home.

### Added
- `duper serve`: coordinator with a content-addressed blob store, a job queue with priorities, labels and
  leases (beat every lease_s/4, expiry after lease_s), idempotent submission by key, results kept until acked,
  lossless restart (workers re-report held leases), per-worker totals that survive restarts, `/status` JSON.
- `duper work`: outbound-only worker; known-answer check of every new binary before its first job; one download
  per blob per worker; owner policy (battery, away from home by gateway MAC, user input, lid shut / login window
  / locked screen = nobody there, thermal); memory and disk guard with per-job RSS and scratch caps and oom-cap
  requeue to machines with more RAM; SIGSTOP pause, release after `--release-after`; orphan reaping after a
  crash; `<cache>/config.json` settings without root.
- `duper install`: LaunchDaemon (macOS) or systemd unit (Linux) in one sudo command; `--uninstall`.
- `duper status` (JSON), `duper top` (live terminal dashboard: done %, computers and busy slots, jobs/h and
  time left measured from the workers' totals, one row per machine, the queue by label), `duper mode`.
- `Job: Default`, so an adapter writes only the fields it cares about.
- `duper::adapter`: `bins` (a problem's builds from a directory), `drive` (submit, merge, ack, retry, deadline
  for one batch of jobs) and `Ledger` (an append-only state for adapters without their own format).
- A coordinator whose state has no open job leases at once; the `lease_s/2` wait applies only to a restart
  with open jobs, whose leases may still be running on workers.
- Toy problem: `examples/primecount.rs` (binary) and `examples/primes.rs` (adapter), pi(N) with known answers.
- `eval.sh` (end-to-end: kill a worker, restart the coordinator, the answer must still be exact) and
  `guard_test.sh` (memory guard).

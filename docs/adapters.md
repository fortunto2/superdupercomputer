# Writing an adapter

An adapter turns your problem into jobs and the jobs' results back into your problem's state. It is an ordinary
program that talks to the coordinator over HTTP; the Rust client is `duper::Client` (this crate's library), and
any language that can send JSON works the same way (API table in [DESIGN.md](../DESIGN.md#http-api)).

The reference is [examples/primes.rs](../examples/primes.rs): pi(N), the number of primes below N, split into
ranges. Its job binary is [examples/primecount.rs](../examples/primecount.rs).

## 1. The binary

The thing every worker runs. Rules:

- One executable per platform you want to use (`macos-aarch64`, `linux-x86_64`, ...; `duper::platform()` names
  the current one). Static is best: the worker installs nothing else.
- Input: argv only, plus files you upload as blobs (`{in:NAME}` in argv becomes the path of the cached blob, shared by all jobs on the worker: never write to it).
- Output: one machine-readable result on stdout (JSON is easiest), exit 0 on success. stderr is discarded.
- Its working directory is a scratch dir that is deleted afterwards; write temp files there.
- A **known-answer mode**: a command that computes something whose answer you already know and exits 0 only if
  it matches. `primecount check` computes pi(10^5) and compares with 9592. Make it take seconds, not minutes:
  every worker runs it once per binary before its first job.

## 2. Register the problem

```rust
let c = duper::Client::new(&server, &duper::token(None)?);
let sha = c.put_blob(&std::fs::read("primecount")?)?;           // uploaded once, content-addressed
c.put_problem(&duper::Problem {
    id: "primes".into(),
    bins: [(duper::platform(), sha)].into(),
    check: duper::Check { argv: vec!["{bin}".into(), "check".into()], timeout_s: 60 },
})?;
```

Registering is idempotent; a new binary is a new sha, and every worker checks it again.

## 3. The four functions

**split(state) -> jobs.** Everything your state says is still missing, as jobs with stable keys. Submit all of
them every time you start: a key that is already queued, leased or finished is not added twice.

```rust
let missing: Vec<duper::Job> = ranges.iter().filter(|r| !done.contains_key(&key(r))).map(job).collect();
c.submit(&missing)?;
```

**merge(result) -> state.** Poll `results`, write each one into your own state (append-only and flushed), and only
then `ack` it. If you crash between the write and the ack, the result is delivered again: make merge idempotent
(the toy ignores a key it already has).

**done/verify(state).** Whether the state is complete, and whether it is right. The toy compares the sum with a
table of known pi(10^k); a real problem re-checks its certificate, recounts, or compares with a slower method on
a sample.

**known answer.** The binary's check mode above.

## 4. Failures

A result with `exit != 0` or a `killed` reason is still a result: ack it, then decide. The toy resubmits once and
stops on a second failure. `killed: "oom-cap"` never reaches you: the coordinator requeues those itself with a
bigger memory cap. `killed: "disk-cap"` does: the job wrote more than `max_tmp_mb` to its scratch dir.

## 5. Sizing jobs

- Seconds to an hour each. Shorter and per-job overhead (a new process, a fresh solver) shows; longer and a
  laptop that leaves home or gets busy holds work back (a paused job is released after 10 min by default).
- Set `max_rss_mb` if you know your job's memory; the default is min(25% of the worker's RAM, 4 GB).
- `priority` orders the queue; `label` groups jobs on the dashboard.
- `timeout_s` counts running time only: time spent paused while the owner types does not count.

## Checklist

- [ ] the binary has a check mode with a known answer, and it fails when the binary is wrong
- [ ] keys are stable across restarts of the adapter
- [ ] merge writes before it acks, and ignores a key it already has
- [ ] verify recomputes something independent of the workers' word
- [ ] nothing secret in argv or stdout that you would not want in the coordinator's state directory

//! The toy adapter: pi(N), the number of primes below N, computed on the pool. It shows the four adapter
//! functions (docs/adapters.md) in about 150 lines:
//!
//! - split:  the ranges [lo, hi) of width --chunk not yet in the state file become jobs (key = "lo-hi")
//! - merge:  each finished result is appended to <state>/done.jsonl, then acked (the coordinator forgets it)
//! - done:   every range is in done.jsonl; verify: the sum equals the known pi(N) when N is a power of ten
//! - known answer: the problem's `check` argv, `primecount check`, run by every worker before its first job
//!
//! The state file is the truth: kill the adapter, the coordinator or any worker at any time and run it again.
//!
//!   DUPER_TOKEN=... primes --server URL --state DIR [--n 100000000] [--chunk 2500000]
//!                           [--bin macos-aarch64=path/to/primecount --bin linux-x86_64=...]
use duper::{Check, Client, Job, Problem};
use std::collections::{BTreeMap, BTreeSet};
use std::io::Write;
use std::path::PathBuf;
use std::time::{Duration, Instant};

/// pi(10^k), k = 1..=10: the known answers a run is verified against.
const PI_POW10: [u64; 10] = [
    4, 25, 168, 1229, 9592, 78498, 664579, 5761455, 50847534, 455052511,
];

fn arg(a: &[String], name: &str) -> Vec<String> {
    a.windows(2)
        .filter(|w| w[0] == name)
        .map(|w| w[1].clone())
        .collect()
}

fn die(s: impl std::fmt::Display) -> ! {
    eprintln!("primes: {s}");
    std::process::exit(2)
}

fn main() {
    let a: Vec<String> = std::env::args().skip(1).collect();
    let one = |n: &str| arg(&a, n).pop();
    let server = one("--server").unwrap_or_else(|| die("--server URL is required"));
    let state = PathBuf::from(one("--state").unwrap_or_else(|| die("--state DIR is required")));
    let n: u64 = one("--n").map_or(100_000_000, |s| s.parse().unwrap());
    let chunk: u64 = one("--chunk").map_or(2_500_000, |s| s.parse().unwrap());
    let token = duper::token(None).unwrap_or_else(|e| die(e));
    let c = Client::new(&server, &token);
    std::fs::create_dir_all(&state).unwrap_or_else(|e| die(e));

    // the binary per platform: --bin PLATFORM=PATH, default primecount next to this executable
    let mut bins_arg = arg(&a, "--bin");
    if bins_arg.is_empty() {
        let me = std::env::current_exe().unwrap();
        let pc = me.with_file_name(format!("primecount{}", std::env::consts::EXE_SUFFIX));
        bins_arg.push(format!("{}={}", duper::platform(), pc.display()));
    }
    let mut bins = BTreeMap::new();
    for b in bins_arg {
        let (plat, path) = b
            .split_once('=')
            .unwrap_or_else(|| die("--bin PLATFORM=PATH"));
        let data = std::fs::read(path).unwrap_or_else(|e| die(format!("{path}: {e}")));
        bins.insert(
            plat.to_string(),
            c.put_blob(&data).unwrap_or_else(|e| die(e)),
        );
    }
    let problem = Problem {
        id: "primes".into(),
        bins,
        check: Check {
            argv: vec!["{bin}".into(), "check".into()],
            timeout_s: 60,
        },
    };
    c.put_problem(&problem).unwrap_or_else(|e| die(e));

    // the state: key -> count, one JSON line per finished range
    let done_file = state.join("done.jsonl");
    let mut done: BTreeMap<String, u64> = std::fs::read_to_string(&done_file)
        .unwrap_or_default()
        .lines()
        .filter_map(|l| serde_json::from_str::<serde_json::Value>(l).ok())
        .map(|v| {
            (
                v["key"].as_str().unwrap().to_string(),
                v["count"].as_u64().unwrap(),
            )
        })
        .collect();
    let ranges: Vec<(u64, u64)> = (0..n.div_ceil(chunk))
        .map(|i| (i * chunk, ((i + 1) * chunk).min(n)))
        .collect();
    let key = |(lo, hi): (u64, u64)| format!("{lo}-{hi}");

    // split: what is missing from the state, submitted idempotently (keys already queued are not added twice)
    let job = |r: (u64, u64)| Job {
        problem: "primes".into(),
        key: key(r),
        argv: vec![
            "{bin}".into(),
            "count".into(),
            r.0.to_string(),
            r.1.to_string(),
        ],
        inputs: BTreeMap::new(),
        timeout_s: 600,
        max_output: 4096,
        priority: 0,
        max_rss_mb: 0,
        max_tmp_mb: 0,
        min_ram_mb: 0,
        label: format!("n={n}"),
    };
    let missing: Vec<Job> = ranges
        .iter()
        .filter(|r| !done.contains_key(&key(**r)))
        .map(|r| job(*r))
        .collect();
    let added = c.submit(&missing).unwrap_or_else(|e| die(e));
    eprintln!(
        "primes: {} ranges, {} done, {} missing, {added} newly queued",
        ranges.len(),
        done.len(),
        missing.len()
    );

    // merge: poll finished results, append to the state, then ack
    let t0 = Instant::now();
    let mut out = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(&done_file)
        .unwrap_or_else(|e| die(e));
    let mut retried = BTreeSet::new();
    while done.len() < ranges.len() {
        let fin = match c.results("primes", None) {
            Ok(f) => f,
            Err(e) => {
                eprintln!("primes: coordinator: {e} (retrying)");
                std::thread::sleep(Duration::from_secs(1));
                continue;
            }
        };
        let mut acked = Vec::new();
        for f in fin {
            let v: Option<serde_json::Value> = serde_json::from_str(&f.result.stdout).ok();
            match v.as_ref().and_then(|v| v["count"].as_u64()) {
                Some(cnt) if f.result.exit == 0 => {
                    if !done.contains_key(&f.key) {
                        writeln!(
                            out,
                            "{{\"key\": \"{}\", \"count\": {cnt}, \"worker\": \"{}\"}}",
                            f.key, f.result.worker
                        )
                        .unwrap();
                        out.flush().unwrap();
                        done.insert(f.key.clone(), cnt);
                    }
                }
                _ => {
                    // a failed job: after the ack its key is free again, so it is resubmitted once
                    eprintln!(
                        "primes: {} failed (exit {}, {}), resubmitting",
                        f.key, f.result.exit, f.result.killed
                    );
                    if !retried.insert(f.key.clone()) {
                        die(format!("{} failed twice", f.key));
                    }
                }
            }
            acked.push(f.key);
        }
        if !acked.is_empty() {
            c.ack("primes", &acked).unwrap_or_else(|e| die(e));
            let again: Vec<Job> = ranges
                .iter()
                .filter(|r| retried.contains(&key(**r)) && !done.contains_key(&key(**r)))
                .map(|r| job(*r))
                .collect();
            if !again.is_empty() {
                c.submit(&again).unwrap_or_else(|e| die(e));
            }
        } else {
            std::thread::sleep(Duration::from_millis(300));
        }
    }

    // done / verify
    let total: u64 = ranges.iter().map(|r| done[&key(*r)]).sum();
    let known = (1..=10u32)
        .find(|k| 10u64.pow(*k) == n)
        .map(|k| PI_POW10[k as usize - 1]);
    let verdict = match known {
        Some(k) if k == total => "PASS",
        Some(_) => "FAIL",
        None => "no known answer for this N",
    };
    println!(
        "pi({n}) = {total}  known = {}  {verdict}  ({} ranges, {:.1} s)",
        known.map_or("-".into(), |k| k.to_string()),
        ranges.len(),
        t0.elapsed().as_secs_f64()
    );
    if verdict == "FAIL" {
        std::process::exit(1)
    }
}

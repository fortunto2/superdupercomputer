//! The toy adapter: pi(N), the number of primes below N, computed on the pool. It shows the four adapter
//! functions (docs/adapters.md) in one short file:
//!
//! - split:  the ranges [lo, hi) of width --chunk not yet in the state file become jobs (key = "lo-hi")
//! - merge:  each finished result is appended to <state>/done.jsonl, then acked (the coordinator forgets it)
//! - done:   every range is in done.jsonl; verify: the sum equals the known pi(N) when N is a power of ten
//! - known answer: the problem's `check` argv, `primecount check`, run by every worker before its first job
//!
//! The state file is the truth: kill the adapter, the coordinator or any worker at any time and run it again.
//!
//!   DUPER_TOKEN=... primes --server URL --state DIR [--n 100000000] [--chunk 2500000]
//!                         [--bin macos-aarch64=path/to/primecount --bin linux-x86_64=...]
use clap::Parser;
use duper::{Check, Client, Job, Problem};
use std::collections::{BTreeMap, BTreeSet};
use std::io::Write;
use std::path::PathBuf;
use std::time::{Duration, Instant};

const PROBLEM: &str = "primes";

/// pi(N) for the N a run can be verified against.
const KNOWN: [(u64, u64); 10] = [
    (10, 4),
    (100, 25),
    (1_000, 168),
    (10_000, 1229),
    (100_000, 9592),
    (1_000_000, 78498),
    (10_000_000, 664579),
    (100_000_000, 5761455),
    (1_000_000_000, 50847534),
    (10_000_000_000, 455052511),
];

#[derive(Parser)]
#[command(about = "pi(N) on the pool: the toy adapter")]
struct Args {
    #[arg(long)]
    server: String,
    /// state directory (done.jsonl)
    #[arg(long)]
    state: PathBuf,
    #[arg(long, default_value_t = 100_000_000)]
    n: u64,
    #[arg(long, default_value_t = 2_500_000)]
    chunk: u64,
    /// PLATFORM=PATH of the primecount binary, repeatable; default: primecount next to this executable
    #[arg(long)]
    bin: Vec<String>,
}

fn die(s: impl std::fmt::Display) -> ! {
    eprintln!("primes: {s}");
    std::process::exit(2)
}

fn key((lo, hi): (u64, u64)) -> String {
    format!("{lo}-{hi}")
}

fn job((lo, hi): (u64, u64), n: u64) -> Job {
    Job {
        problem: PROBLEM.into(),
        key: key((lo, hi)),
        argv: vec![
            "{bin}".into(),
            "count".into(),
            lo.to_string(),
            hi.to_string(),
        ],
        timeout_s: 600,
        max_output: 4096,
        label: format!("n={n}"),
        ..Default::default()
    }
}

fn main() {
    let a = Args::parse();
    let token = duper::token(None).unwrap_or_else(|e| die(e));
    let c = Client::new(&a.server, &token);
    std::fs::create_dir_all(&a.state).unwrap_or_else(|e| die(e));

    // the binary per platform
    let mut bin_args = a.bin;
    if bin_args.is_empty() {
        let pc = std::env::current_exe()
            .unwrap()
            .with_file_name(format!("primecount{}", std::env::consts::EXE_SUFFIX));
        bin_args.push(format!("{}={}", duper::platform(), pc.display()));
    }
    let mut bins = BTreeMap::new();
    for b in bin_args {
        let (plat, path) = b
            .split_once('=')
            .unwrap_or_else(|| die("--bin PLATFORM=PATH"));
        let data = std::fs::read(path).unwrap_or_else(|e| die(format!("{path}: {e}")));
        bins.insert(
            plat.to_string(),
            c.put_blob(&data).unwrap_or_else(|e| die(e)),
        );
    }
    let check = Check {
        argv: vec!["{bin}".into(), "check".into()],
        timeout_s: 60,
    };
    c.put_problem(&Problem {
        id: PROBLEM.into(),
        bins,
        check,
    })
    .unwrap_or_else(|e| die(e));

    // the state: key -> count, one JSON line per finished range
    let done_file = a.state.join("done.jsonl");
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
    let ranges: BTreeMap<String, (u64, u64)> = (0..a.n.div_ceil(a.chunk))
        .map(|i| (i * a.chunk, ((i + 1) * a.chunk).min(a.n)))
        .map(|r| (key(r), r))
        .collect();

    // split: what is missing from the state, submitted idempotently (keys already queued are not added twice)
    let missing: Vec<Job> = ranges
        .iter()
        .filter(|(k, _)| !done.contains_key(*k))
        .map(|(_, r)| job(*r, a.n))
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
        let fin = match c.results(PROBLEM, None) {
            Ok(f) => f,
            Err(e) => {
                eprintln!("primes: coordinator: {e} (retrying)");
                std::thread::sleep(Duration::from_secs(1));
                continue;
            }
        };
        if fin.is_empty() {
            std::thread::sleep(Duration::from_millis(300));
            continue;
        }
        let (mut acked, mut again) = (Vec::new(), Vec::new());
        for f in fin {
            let count = serde_json::from_str::<serde_json::Value>(&f.result.stdout)
                .ok()
                .and_then(|v| v["count"].as_u64());
            match count {
                Some(cnt) if f.result.exit == 0 => {
                    if !done.contains_key(&f.key) {
                        let row = serde_json::json!({"key": f.key, "count": cnt, "worker": f.result.worker});
                        writeln!(out, "{row}").unwrap_or_else(|e| die(e));
                        done.insert(f.key.clone(), cnt);
                    }
                }
                // a failed job: after the ack its key is free again, so it is resubmitted once
                _ => {
                    eprintln!(
                        "primes: {} failed (exit {}, {}), resubmitting",
                        f.key, f.result.exit, f.result.killed
                    );
                    if !retried.insert(f.key.clone()) {
                        die(format!("{} failed twice", f.key));
                    }
                    if let Some(r) = ranges.get(&f.key) {
                        again.push(job(*r, a.n));
                    }
                }
            }
            acked.push(f.key);
        }
        c.ack(PROBLEM, &acked).unwrap_or_else(|e| die(e));
        if !again.is_empty() {
            c.submit(&again).unwrap_or_else(|e| die(e));
        }
    }

    // done / verify
    let total: u64 = ranges.keys().map(|k| done[k]).sum();
    let known = KNOWN.iter().find(|(n, _)| *n == a.n).map(|(_, p)| *p);
    let verdict = match known {
        Some(k) if k == total => "PASS",
        Some(_) => "FAIL",
        None => "no known answer for this N",
    };
    println!(
        "pi({}) = {total}  known = {}  {verdict}  ({} ranges, {:.1} s)",
        a.n,
        known.map_or("-".into(), |k| k.to_string()),
        ranges.len(),
        t0.elapsed().as_secs_f64()
    );
    if verdict == "FAIL" {
        std::process::exit(1)
    }
}

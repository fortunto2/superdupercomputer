//! The toy adapter: pi(N), the number of primes below N, computed on the pool. It shows the four adapter
//! functions (docs/adapters.md) on top of `duper::adapter`:
//!
//! - split:  the ranges [lo, hi) of width --chunk not yet in the ledger become jobs (key = "lo-hi")
//! - merge:  a result's count goes into the ledger (<state>/done.jsonl); `drive` acks it afterwards
//! - done:   every range is in the ledger; verify: the sum equals the known pi(N) when N is a power of ten
//! - known answer: the problem's `check` argv, `primecount check`, run by every worker before its first job
//!
//! The ledger is the truth: kill the adapter, the coordinator or any worker at any time and run it again.
//!
//!   DUPER_TOKEN=... primes --server URL --state DIR [--n 100000000] [--chunk 2500000] [--bins DIR]
use clap::Parser;
use duper::adapter::{self, Drive, Ledger, Outcome};
use duper::{Check, Client, Job, Problem};
use std::path::PathBuf;
use std::time::Instant;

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
    /// directory with primecount-<platform> builds for the other platforms (this one: primecount next to us)
    #[arg(long)]
    bins: Option<PathBuf>,
}

fn die(s: impl std::fmt::Display) -> ! {
    eprintln!("primes: {s}");
    std::process::exit(2)
}

fn job((lo, hi): (u64, u64), n: u64) -> Job {
    Job {
        problem: PROBLEM.into(),
        key: format!("{lo}-{hi}"),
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

    let own = std::env::current_exe()
        .unwrap()
        .with_file_name(format!("primecount{}", std::env::consts::EXE_SUFFIX));
    let bins = adapter::bins(&c, &own, a.bins.as_deref(), "primecount").unwrap_or_else(|e| die(e));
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

    // split: the ranges missing from the ledger
    let mut ledger = Ledger::open(&a.state.join("done.jsonl")).unwrap_or_else(|e| die(e));
    let ranges: Vec<(u64, u64)> = (0..a.n.div_ceil(a.chunk))
        .map(|i| (i * a.chunk, ((i + 1) * a.chunk).min(a.n)))
        .collect();
    let missing: Vec<Job> = ranges
        .iter()
        .map(|r| job(*r, a.n))
        .filter(|j| !ledger.has(&j.key))
        .collect();
    eprintln!("primes: {} ranges, {} missing", ranges.len(), missing.len());

    // merge: the count into the ledger; a failed job is submitted once more
    let t0 = Instant::now();
    let d = Drive {
        retries: 1,
        ..Drive::new(PROBLEM)
    };
    let left = adapter::drive(&c, &d, missing, |f| {
        let count = serde_json::from_str::<serde_json::Value>(&f.result.stdout)
            .ok()
            .and_then(|v| v["count"].as_u64());
        match count {
            Some(cnt) if f.result.exit == 0 => {
                let v = serde_json::json!({"count": cnt, "worker": f.result.worker});
                ledger.record(&f.key, v).unwrap_or_else(|e| die(e));
                Outcome::Merged
            }
            _ => Outcome::Failed(format!("exit {} {}", f.result.exit, f.result.killed)),
        }
    })
    .unwrap_or_else(|e| die(e));
    if !left.is_empty() {
        die(format!("{} ranges failed twice: {:?}", left.len(), left));
    }

    // done / verify
    let total: u64 = ranges
        .iter()
        .map(|r| ledger.done[&job(*r, a.n).key]["count"].as_u64().unwrap())
        .sum();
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

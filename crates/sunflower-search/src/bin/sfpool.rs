//! Pool adapter for `sfsearch job` on SuperDuperComputer (problem "sunflower").
//!
//! split:  the candidate cube [0, 2^nbits) into --chunk ranges; key = "k<K>/<masks sha8>/<lo>-<hi>"
//! merge:  each job's JSON line into <state>/done.jsonl (Ledger)
//! done:   ranges tile the cube exactly once -> <state>/<sha8>.k<K>.moves.txt ("x | removed masks")
//! known answer: `sfsearch check` (Fultz's block: PASS, ports 16010 26421 26421 36634) on every worker
//!
//!   DUPER_TOKEN=... sfpool --server URL --state DIR --bins DIST --masks FILE --k 2 [--chunk-log2 20]
use clap::Parser;
use duper::adapter::{self, Drive, Ledger, Outcome};
use duper::{Check, Client, Job, Problem};
use std::collections::BTreeMap;
use std::io::Write;
use std::path::PathBuf;

const PROBLEM: &str = "sunflower";

#[derive(Parser)]
struct Args {
    #[arg(long)]
    server: String,
    #[arg(long)]
    state: PathBuf,
    /// directory with sfsearch-<platform> builds
    #[arg(long)]
    bins: PathBuf,
    #[arg(long)]
    masks: PathBuf,
    #[arg(long, default_value_t = 26)]
    nbits: u32,
    #[arg(long)]
    k: usize,
    #[arg(long, default_value_t = 20)]
    chunk_log2: u32,
    #[arg(long, default_value_t = -5)]
    priority: i32,
}

fn die(s: impl std::fmt::Display) -> ! {
    eprintln!("sfpool: {s}");
    std::process::exit(2)
}

fn main() {
    let a = Args::parse();
    let c = Client::new(&a.server, &duper::token(None).unwrap_or_else(|e| die(e)));
    std::fs::create_dir_all(&a.state).unwrap_or_else(|e| die(e));
    let own = a.bins.join(format!("sfsearch-{}", duper::platform()));
    let bins = adapter::bins(&c, &own, Some(&a.bins), "sfsearch").unwrap_or_else(|e| die(e));
    c.put_problem(&Problem {
        id: PROBLEM.into(),
        bins,
        check: Check {
            argv: vec!["{bin}".into(), "check".into()],
            timeout_s: 300,
        },
    })
    .unwrap_or_else(|e| die(e));
    let raw =
        std::fs::read(&a.masks).unwrap_or_else(|e| die(format!("{}: {e}", a.masks.display())));
    let sha = c.put_blob(&raw).unwrap_or_else(|e| die(e));
    let id = format!("k{}/{}", a.k, &sha[..8]);
    let n: u64 = 1 << a.nbits;
    let step: u64 = 1 << a.chunk_log2;
    let mut ledger = Ledger::open(&a.state.join("done.jsonl")).unwrap_or_else(|e| die(e));
    let mut inputs = BTreeMap::new();
    inputs.insert("in".to_string(), sha.clone());
    let keys: Vec<(u64, u64, String)> = (0..n)
        .step_by(step as usize)
        .map(|lo| {
            (
                lo,
                (lo + step).min(n),
                format!("{id}/{lo}-{}", (lo + step).min(n)),
            )
        })
        .collect();
    let missing: Vec<Job> = keys
        .iter()
        .filter(|(_, _, key)| !ledger.has(key))
        .map(|(lo, hi, key)| Job {
            problem: PROBLEM.into(),
            key: key.clone(),
            argv: [
                "{bin}",
                "job",
                &a.k.to_string(),
                &lo.to_string(),
                &hi.to_string(),
                "--masks",
                "{in:in}",
                "--nbits",
                &a.nbits.to_string(),
            ]
            .iter()
            .map(|s| s.to_string())
            .collect(),
            inputs: inputs.clone(),
            timeout_s: 6 * 3600,
            max_output: 64 << 20,
            priority: a.priority,
            max_rss_mb: 1024,
            label: format!("49a:{id}"),
            ..Default::default()
        })
        .collect();
    eprintln!(
        "sfpool: {id}: {} of {} jobs missing",
        missing.len(),
        keys.len()
    );
    let left = adapter::drive(
        &c,
        &Drive {
            retries: 1,
            ..Drive::new(PROBLEM)
        },
        missing,
        |f| match serde_json::from_str::<serde_json::Value>(&f.result.stdout) {
            Ok(mut v) if f.result.exit == 0 && v["moves"].is_array() => {
                v["worker"] = f.result.worker.clone().into();
                v["cpu_s"] = f.result.cpu_s.into();
                ledger.record(&f.key, v).unwrap_or_else(|e| die(e));
                Outcome::Merged
            }
            _ => Outcome::Failed(format!("exit {} {}", f.result.exit, f.result.killed)),
        },
    )
    .unwrap_or_else(|e| die(e));
    if !left.is_empty() {
        die(format!("{} jobs failed twice: {:?}", left.len(), left));
    }
    let op = a.state.join(format!("{}.k{}.moves.txt", &sha[..8], a.k));
    let mut out = std::fs::File::create(&op).unwrap_or_else(|e| die(e));
    let (mut cpu, mut nm, mut at) = (0.0, 0usize, 0u64);
    for (lo, hi, key) in &keys {
        if *lo != at {
            die(format!("{key}: ranges do not tile the cube"));
        }
        at = *hi;
        let v = &ledger.done[key];
        cpu += v["cpu_s"].as_f64().unwrap_or(0.0);
        for m in v["moves"].as_array().unwrap() {
            let rm: Vec<String> = m[1]
                .as_array()
                .unwrap()
                .iter()
                .map(|r| r.to_string())
                .collect();
            writeln!(out, "{} | {}", m[0], rm.join(" ")).unwrap();
            nm += 1;
        }
    }
    if at != n {
        die("cube not covered");
    }
    println!("{id}: {nm} moves, cpu {cpu:.0} s -> {}", op.display());
}

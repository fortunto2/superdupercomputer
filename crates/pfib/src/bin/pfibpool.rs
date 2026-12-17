//! pfib adapter. Resume a run from its ledger with the same chunk size.
use clap::Parser;
use duper::{
    adapter::{self, Drive, Ledger, Outcome},
    Check, Client, Job, Problem,
};
use pfib::{try_parse, Piece, Plan, DEFAULT};
use std::{collections::BTreeMap, path::PathBuf};

#[derive(Parser)]
struct Args {
    #[arg(long, required_unless_present = "local")]
    server: Option<String>,
    /// Run the same jobs directly without a coordinator or token
    #[arg(long, conflicts_with = "server")]
    local: bool,
    #[arg(long)]
    state: PathBuf,
    /// Directory of pfib-<platform> binaries
    #[arg(long)]
    bins: PathBuf,
    #[arg(long,default_value=DEFAULT)]
    primes: String,
    #[arg(long, default_value_t = 100000)]
    chunk: usize,
}
fn main() -> Result<(), String> {
    let a = Args::parse();
    let qs = try_parse(&a.primes)?;
    let list = qs
        .iter()
        .map(usize::to_string)
        .collect::<Vec<_>>()
        .join(",");
    let plan = Plan::try_new(qs)?;
    if a.chunk == 0 {
        return Err("chunk must be positive".into());
    }
    std::fs::create_dir_all(&a.state).map_err(|e| e.to_string())?;
    let mut ledger = Ledger::open(&a.state.join("done.jsonl"))?;
    let problem = "pfib-v1";
    let own = a.bins.join(format!("pfib-{}", duper::platform()));
    let mut jobs = vec![];
    let mut ranges = BTreeMap::new();
    for lo in (0..plan.size()).step_by(a.chunk) {
        let hi = lo.saturating_add(a.chunk).min(plan.size());
        let key = format!("v1/{}/{lo}-{hi}", list.replace(',', "."));
        ranges.insert(key.clone(), (lo, hi));
        if !ledger.has(&key) {
            jobs.push(Job {
                problem: problem.into(),
                key,
                argv: vec![
                    "{bin}".into(),
                    "piece".into(),
                    list.clone(),
                    lo.to_string(),
                    hi.to_string(),
                ],
                timeout_s: 3600,
                max_output: 1 << 20,
                priority: -10,
                max_rss_mb: 2048,
                ..Default::default()
            });
        }
    }
    let mut record = |key: &str, stdout: &str, exit: i32| {
        let (lo, hi) = ranges[key];
        if exit == 0 {
            if let Ok(p) = serde_json::from_str::<Piece>(stdout) {
                if plan.validate(&p, lo, hi) {
                    ledger
                        .record(key, serde_json::to_value(p).unwrap())
                        .expect("write ledger");
                    return Outcome::Merged;
                }
            }
        }
        Outcome::Failed(format!("invalid piece, exit {exit}"))
    };
    if let Some(server) = &a.server {
        let c = Client::new(server, &duper::token(None)?);

        let bins = adapter::bins(&c, &own, Some(&a.bins), "pfib")?;

        c.put_problem(&Problem {
            id: problem.into(),
            bins,
            check: Check {
                argv: vec!["{bin}".into(), "check".into()],
                timeout_s: 120,
            },
        })?;

        let left = adapter::drive(
            &c,
            &Drive {
                retries: 1,
                ..Drive::new(problem)
            },
            jobs,
            |f| record(&f.key, &f.result.stdout, f.result.exit),
        )?;
        if !left.is_empty() {
            return Err(format!("{} unfinished pieces", left.len()));
        }
    } else {
        use std::process::Command;
        if !Command::new(&own)
            .arg("check")
            .status()
            .map_err(|e| e.to_string())?
            .success()
        {
            return Err("known answer failed".into());
        }
        for job in jobs {
            let out = Command::new(&own)
                .args(&job.argv[1..])
                .output()
                .map_err(|e| e.to_string())?;
            if let Outcome::Failed(msg) = record(
                &job.key,
                &String::from_utf8_lossy(&out.stdout),
                out.status.code().unwrap_or(-1),
            ) {
                return Err(msg);
            }
        }
    }
    let mut parts = vec![];
    for (key, (lo, hi)) in ranges {
        let p = serde_json::from_value(ledger.done[&key].clone()).map_err(|e| e.to_string())?;
        if !plan.validate(&p, lo, hi) {
            return Err(format!("invalid ledger entry {key}"));
        }
        parts.push(p);
    }
    println!("{}", plan.try_merge(parts)?);
    Ok(())
}

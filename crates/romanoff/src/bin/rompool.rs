//! Pool adapter for `romlow enum` on SuperDuperComputer (problem "romlow").
//!
//! split:  each enum input (one modulus) into base-orbit ranges of --chunk orbits; key = "<input sha8>/<i0>-<i1>"
//! merge:  the job's JSON (A1[j], SJ[j][g], rows, totw) into <state>/done.jsonl (Ledger)
//! done:   every range of an input merged -> the exact sums added up into <state>/<sha8>.enum.out.json, the same format
//!         as `romlow enum`; verify: the ranges cover [0, n_orbits) exactly once and totw adds up
//! known answer: `romlow check` (enumerator == brute force on seven small moduli) on every worker
//!
//!   DUPER_TOKEN=... rompool --server URL --state DIR --bins DIST --input IN.json [--input ...] [--chunk 20] [--recut N]
//! jobs cover the gaps the ledger leaves, so a rerun with another --chunk resumes; --recut N cancels the old queue
use clap::Parser;
use duper::adapter::{self, Drive, Ledger, Outcome};
use duper::{Check, Client, Job, Problem};
use romanoff::enumerate::{EnumIn, EnumOut};
use std::collections::BTreeMap;
use std::path::PathBuf;

#[derive(Parser)]
struct Args {
    #[arg(long)]
    server: String,
    #[arg(long)]
    state: PathBuf,
    /// directory with romlow-<platform> builds
    #[arg(long)]
    bins: PathBuf,
    #[arg(long, required_unless_present = "raw")]
    input: Vec<PathBuf>,
    /// one job running `romlow ARGS...` (e.g. --raw r0up ELL X H LMAX 1); its stdout goes to <state>/raw.jsonl.
    /// With --input FILE, the file is uploaded and `{in:in}` in ARGS names it on the worker.
    #[arg(long, num_args = 1.., allow_hyphen_values = true)]
    raw: Vec<String>,
    /// stdout cap per job in MiB (a certificate cell dump is ~26 MiB; the old fixed 1 MiB cap lost it)
    #[arg(long, default_value_t = 64)]
    max_output_mib: u64,
    #[arg(long, default_value_t = 20)]
    chunk: usize,
    #[arg(long, default_value_t = -10)]
    priority: i32,
    /// an earlier run queued this input with chunk N: cancel its queued jobs before resubmitting with --chunk
    #[arg(long)]
    recut: Option<usize>,
    /// pool problem id; a romlow build with other semantics (e.g. the base-b branch) gets its own id so its bins never mix
    #[arg(long, default_value = "romlow")]
    problem: String,
}

/// The merged ranges of input `id` in the ledger, sorted by start.
fn ranges(ledger: &Ledger, id: &str) -> Vec<(usize, usize, String)> {
    let mut r: Vec<(usize, usize, String)> = ledger
        .done
        .keys()
        .filter_map(|k| {
            let (lo, hi) = k.strip_prefix(id)?.strip_prefix('/')?.split_once('-')?;
            Some((lo.parse().ok()?, hi.parse().ok()?, k.clone()))
        })
        .collect();
    r.sort();
    r
}

fn die(s: impl std::fmt::Display) -> ! {
    eprintln!("rompool: {s}");
    std::process::exit(2)
}

fn main() {
    let a = Args::parse();
    let problem = a.problem.clone();
    let c = Client::new(&a.server, &duper::token(None).unwrap_or_else(|e| die(e)));
    std::fs::create_dir_all(&a.state).unwrap_or_else(|e| die(e));
    let own = a.bins.join(format!("romlow-{}", duper::platform()));
    let bins = adapter::bins(&c, &own, Some(&a.bins), "romlow").unwrap_or_else(|e| die(e));
    c.put_problem(&Problem {
        id: problem.clone(),
        bins,
        check: Check {
            argv: vec!["{bin}".into(), "check".into()],
            timeout_s: 120,
        },
    })
    .unwrap_or_else(|e| die(e));
    if !a.raw.is_empty() {
        let mut inputs = BTreeMap::new();
        let mut key = format!(
            "raw/{}",
            a.raw
                .join("_")
                .replace(',', ".")
                .replace(['{', '}', ':'], "")
        );
        if let Some(p) = a.input.first() {
            let raw = std::fs::read(p).unwrap_or_else(|e| die(format!("{}: {e}", p.display())));
            let sha = c.put_blob(&raw).unwrap_or_else(|e| die(e));
            key = format!("{key}/{}", &sha[..8]);
            inputs.insert("in".to_string(), sha);
        }
        let mut ledger = Ledger::open(&a.state.join("raw.jsonl")).unwrap_or_else(|e| die(e));
        if !ledger.has(&key) {
            let job = Job {
                problem: problem.clone(),
                key: key.clone(),
                argv: std::iter::once("{bin}".to_string())
                    .chain(a.raw.iter().cloned())
                    .collect(),
                inputs,
                timeout_s: 24 * 3600,
                max_output: a.max_output_mib << 20,
                priority: a.priority,
                max_rss_mb: 4096,
                label: format!("raw:{}", a.raw[0]),
                ..Default::default()
            };
            let left = adapter::drive(
                &c,
                &Drive {
                    retries: 1,
                    ..Drive::new(&problem)
                },
                vec![job],
                |f| match serde_json::from_str::<serde_json::Value>(&f.result.stdout) {
                    Ok(mut v) if f.result.exit == 0 => {
                        v["worker"] = f.result.worker.clone().into();
                        v["cpu_s"] = f.result.cpu_s.into();
                        v["wall_s"] = f.result.wall_s.into();
                        ledger.record(&f.key, v).unwrap_or_else(|e| die(e));
                        Outcome::Merged
                    }
                    _ => Outcome::Failed(format!("exit {} {}", f.result.exit, f.result.killed)),
                },
            )
            .unwrap_or_else(|e| die(e));
            if !left.is_empty() {
                die("raw job failed twice");
            }
        }
        println!("{}", ledger.done[&key]);
        return;
    }
    let mut ledger = Ledger::open(&a.state.join("done.jsonl")).unwrap_or_else(|e| die(e));
    let mut runs = Vec::new(); // (sha8, input path, n_orbits)
    let mut missing = Vec::new();
    for p in &a.input {
        let raw = std::fs::read(p).unwrap_or_else(|e| die(format!("{}: {e}", p.display())));
        let inp: EnumIn = serde_json::from_slice(&raw).unwrap_or_else(|e| die(e));
        // Build the orbit list once and share it as a blob across jobs.
        let orbs = romanoff::enumerate::base_orbits(&inp);
        let norb = orbs.len();
        let sha = c.put_blob(&raw).unwrap_or_else(|e| die(e));
        let osha = c
            .put_blob(&romanoff::enumerate::orbits_to_bytes(&orbs))
            .unwrap_or_else(|e| die(e));
        let id = sha[..8].to_string();
        if let Some(n) = a.recut {
            let old: Vec<String> = (0..norb)
                .step_by(n)
                .map(|i0| format!("{id}/{i0}-{}", (i0 + n).min(norb)))
                .filter(|k| !ledger.has(k))
                .collect();
            c.cancel(&problem, &old).unwrap_or_else(|e| die(e));
            eprintln!(
                "rompool: {id}: cancelled up to {} queued chunk-{n} jobs",
                old.len()
            );
        }
        let mut inputs = BTreeMap::new();
        inputs.insert("in".to_string(), sha.clone());
        inputs.insert("orb".to_string(), osha);
        // the gaps between merged ranges, cut into jobs of at most --chunk orbits
        let mut gaps = Vec::new();
        let mut at = 0;
        for (lo, hi, k) in ranges(&ledger, &id) {
            if lo < at {
                die(format!("{k}: overlaps an earlier range"));
            }
            if lo > at {
                gaps.push((at, lo));
            }
            at = hi;
        }
        if at < norb {
            gaps.push((at, norb));
        }
        for (g0, g1) in gaps {
            for i0 in (g0..g1).step_by(a.chunk) {
                let i1 = (i0 + a.chunk).min(g1);
                missing.push(Job {
                    problem: problem.clone(),
                    key: format!("{id}/{i0}-{i1}"),
                    argv: [
                        "{bin}",
                        "job",
                        "{in:in}",
                        &i0.to_string(),
                        &i1.to_string(),
                        "{in:orb}",
                    ]
                    .iter()
                    .map(|s| s.to_string())
                    .collect(),
                    inputs: inputs.clone(),
                    timeout_s: 4 * 3600,
                    max_output: a.max_output_mib << 20,
                    priority: a.priority,
                    max_rss_mb: 2048,
                    label: format!("{}:{id}", p.file_stem().unwrap().to_string_lossy()),
                    ..Default::default()
                });
            }
        }
        runs.push((id, p.clone(), norb));
    }
    eprintln!(
        "rompool: {} inputs, {} jobs missing",
        runs.len(),
        missing.len()
    );
    let left = adapter::drive(
        &c,
        &Drive {
            retries: 1,
            ..Drive::new(&problem)
        },
        missing,
        |f| match serde_json::from_str::<serde_json::Value>(&f.result.stdout) {
            Ok(mut v) if f.result.exit == 0 && v["a1"].is_object() => {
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
    for (id, path, norb) in &runs {
        let mut a1: BTreeMap<i64, u128> = BTreeMap::new();
        let mut sj: BTreeMap<i64, Vec<u128>> = BTreeMap::new();
        let (mut totw, mut rows, mut cpu, mut covered) = (0u128, 0u64, 0.0, 0usize);
        let mut first: Option<EnumOut> = None;
        for (_, _, k) in ranges(&ledger, id) {
            let v = &ledger.done[&k];
            let e: EnumOut = serde_json::from_value(v.clone()).unwrap_or_else(|e| die(e));
            let (lo, hi) = k.rsplit_once('/').unwrap().1.split_once('-').unwrap();
            let (lo, hi): (usize, usize) = (lo.parse().unwrap(), hi.parse().unwrap());
            if lo != covered || e.n_orbits != *norb {
                die(format!("{k}: ranges do not tile [0, {norb})"));
            }
            covered = hi;
            totw += e.totw.parse::<u128>().unwrap();
            rows += e.rows;
            cpu += v["cpu_s"].as_f64().unwrap_or(0.0);
            for (j, x) in &e.a1 {
                *a1.entry(*j).or_insert(0) += x.parse::<u128>().unwrap();
            }
            for (j, xs) in &e.sj {
                let t = sj.entry(*j).or_insert_with(|| vec![0; xs.len()]);
                for (i, x) in xs.iter().enumerate() {
                    t[i] = t[i]
                        .checked_add(x.parse::<u128>().unwrap())
                        .expect("overflow");
                }
            }
            first.get_or_insert(e);
        }
        if covered != *norb {
            die(format!("{id}: covered {covered} of {norb} orbits"));
        }
        let f = first.unwrap();
        let out = EnumOut {
            per: f.per,
            pc: f.pc,
            p0: f.p0,
            m: f.m,
            n_orbits: *norb,
            n_patterns: f.n_patterns,
            rows,
            totw: totw.to_string(),
            a1: a1.iter().map(|(j, x)| (*j, x.to_string())).collect(),
            sj: sj
                .iter()
                .map(|(j, v)| (*j, v.iter().map(|x| x.to_string()).collect()))
                .collect(),
        };
        let op = a.state.join(format!("{id}.enum.out.json"));
        std::fs::write(&op, serde_json::to_string(&out).unwrap()).unwrap_or_else(|e| die(e));
        println!(
            "{}  {}  orbits {norb}  rows {rows}  cpu {:.0} s  -> {}",
            path.display(),
            id,
            cpu,
            op.display()
        );
    }
}

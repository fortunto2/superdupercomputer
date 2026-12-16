//! The J13 adapter of the generic compute pool (SuperDuperComputer). split = the pending cubes of an H cell,
//! merge = graphs.txt + status.jsonl rows (smsg.rs Tail::remote), done/verify = decomp's attach + verify.rs,
//! known answer = `j13 bench h175s`. The worker side is `j13 cube CNF JOB`: one cube, one JSON line out.
use super::{smsg, util};
use labpool::{Check, Client, Job, Problem};
use serde::{Deserialize, Serialize};
use std::{fs, path::Path, process::Stdio, sync::OnceLock};

pub const PROBLEM: &str = "j13";

/// One cube as a job input blob: the leaf name, its fixed literals, the smsg flags around --dimacs, the cap.
#[derive(Serialize, Deserialize)]
pub struct CubeJob {
    pub leaf: String,
    pub lits: Vec<i64>,
    pub pre: Vec<String>,
    pub post: Vec<String>,
    pub cap: u64,
}

/// What `j13 cube` prints: model lines and the leaf's status row (decomp's status.jsonl format), if any.
#[derive(Serialize, Deserialize)]
pub struct CubeOut {
    pub graphs: Vec<String>,
    pub rows: Vec<String>,
}

pub struct Pool {
    pub c: Client,
    registered: OnceLock<()>,
}

impl std::fmt::Debug for Pool {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Pool")
    }
}

impl Pool {
    /// Token from DUPER_TOKEN (never argv).
    pub fn new(url: &str) -> Self {
        let t = labpool::token(None).unwrap_or_else(|e| util::die(&format!("pool: {e}")));
        Self {
            c: Client::new(url, &t),
            registered: OnceLock::new(),
        }
    }

    /// Register problem "j13": this binary for this platform, plus J13_POOL_BINS/j13-<platform> files
    /// (e.g. j13-linux-x86_64) for the others. Idempotent; a changed binary is a new sha, checked again.
    pub fn register(&self) {
        self.registered.get_or_init(|| {
            let dir = std::env::var("J13_POOL_BINS").ok();
            let bins = labpool::adapter::bins(
                &self.c,
                Path::new(&util::exe()),
                dir.as_deref().map(Path::new),
                "j13",
            )
            .unwrap_or_else(|e| util::die(&format!("pool: binaries: {e}")));
            let p = Problem {
                id: PROBLEM.into(),
                bins,
                check: Check {
                    argv: vec!["{bin}".into(), "bench".into(), "h175s".into()],
                    timeout_s: 600,
                },
            };
            self.c
                .put_problem(&p)
                .unwrap_or_else(|e| util::die(&format!("pool: register: {e}")));
        });
    }

    pub fn put(&self, data: &[u8]) -> String {
        self.c
            .put_blob(data)
            .unwrap_or_else(|e| util::die(&format!("pool: upload: {e}")))
    }

    pub fn job(&self, key: String, cnf: &str, cube: &str, cap: u64) -> Job {
        Job {
            problem: PROBLEM.into(),
            key,
            argv: ["{bin}", "cube", "{in:cnf}", "{in:cube}"]
                .map(String::from)
                .to_vec(),
            inputs: [
                ("cnf".to_string(), cnf.to_string()),
                ("cube".into(), cube.into()),
            ]
            .into(),
            timeout_s: cap + 120,
            max_output: 64 << 20,
            // J13_POOL_PRIORITY: a cell's rank on the shared pool (window cells above calibration ones)
            priority: std::env::var("J13_POOL_PRIORITY")
                .ok()
                .and_then(|v| v.parse().ok())
                .unwrap_or(0),
            // J13_POOL_LABEL: the cell's name on the dashboard, e.g. "25_18"
            label: std::env::var("J13_POOL_LABEL").unwrap_or_default(),
            // memory and disk caps: the worker's defaults (min(25% RAM, 4 GB) RSS, 4 GB scratch)
            ..Default::default()
        }
    }
}

/// `j13 cube CNF JOB`: solve one cube with the shared flags, print one CubeOut JSON line. Exit 0 unless smsg failed.
pub fn cube_main(cnf: &Path, job: &Path) -> i32 {
    let j: CubeJob =
        serde_json::from_slice(&fs::read(job).expect("read cube job")).expect("cube job json");
    let d = util::temp_dir("j13cube_");
    let cf = d.join("cube.txt");
    let lits: Vec<String> = j.lits.iter().map(|x| x.to_string()).collect();
    fs::write(&cf, format!("a {} 0\n", lits.join(" "))).unwrap();
    let mut args = j.pre.clone();
    args.push("--dimacs".into());
    args.push(cnf.display().to_string());
    args.extend(j.post.iter().cloned());
    for a in [
        "--all-graphs",
        "--cube-file",
        &cf.display().to_string(),
        "--cubes-range",
        "1",
        "1",
        "--cube-timeout",
    ] {
        args.push(a.into());
    }
    args.push(j.cap.to_string());
    let r = smsg::Runner::new(0, 1, Default::default(), None);
    let out = r
        .cmd(&args)
        .stderr(Stdio::piped())
        .output()
        .expect("run smsg");
    let _ = fs::remove_dir_all(&d);
    let code = out.status.code().unwrap_or(-1);
    if ![0, 10, 20].contains(&code) {
        eprintln!(
            "smsg exit {code}: {}",
            util::tail_str(&String::from_utf8_lossy(&out.stderr), 500)
        );
        return 3;
    }
    let (graphs, rows) = smsg::parse_chunk(&String::from_utf8_lossy(&out.stdout), &[j.leaf], j.cap);
    println!(
        "{}",
        serde_json::to_string(&CubeOut { graphs, rows }).unwrap()
    );
    0
}

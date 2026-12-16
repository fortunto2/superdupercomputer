//! Run smsg once or solve cubes in chunks with resumable checkpoints.
use super::{cnf, ffi, pool, util, Graph};
use serde_json::Value;
use std::{
    collections::{BTreeMap, HashMap},
    fs,
    io::Write,
    path::{Path, PathBuf},
    process::{Command, Stdio},
    sync::Mutex,
    time::{Duration, Instant},
};

/// Default frequency and effort limit for SMS minimality checks.
pub const FREQ: u32 = 30;
pub const CUTOFF: u32 = 200;

/// J13_SMS_CUTOFF overrides the effort limit for SMS minimality checks.
pub fn cutoff() -> u32 {
    std::env::var("J13_SMS_CUTOFF")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(CUTOFF)
}

/// The flags with the --cutoff value blanked: states and pool keys compare equal across a cutoff change.
fn sans_cutoff(f: &[String]) -> Vec<String> {
    let mut v = f.to_vec();
    if let Some(i) = v.iter().position(|x| x == "--cutoff") {
        if i + 1 < v.len() {
            v[i + 1] = "*".into();
        }
    }
    v
}
pub const CADICAL: [&str; 3] = ["--cadical-config", "congruence=0", "stabilize=0"];

/// per-cube CPU cap at depth 0 (0 = none), re-split depth over the parent, re-split levels.
#[derive(Clone, Copy, Debug)]
pub struct TailCfg {
    pub cap: u64,
    pub split: usize,
    pub depth: usize,
}
impl Default for TailCfg {
    fn default() -> Self {
        Self {
            cap: 0,
            split: 6,
            depth: 3,
        }
    }
}

/// How smsg is run and how H cells are cubed (decomp's CUBES, TAIL, STATE globals).
#[derive(Clone, Debug)]
pub struct Runner {
    /// program and its leading arguments: [j13, "smsg"], or an external smsg from $J13_SMSG
    pub smsg: Vec<String>,
    pub cubes: usize,
    pub jobs: usize,
    pub tail: TailCfg,
    pub state: Option<PathBuf>,
    /// cubes go to the compute pool instead of local smsg chunks (pool.rs); None = local
    pub pool: Option<std::sync::Arc<pool::Pool>>,
}
impl Runner {
    pub fn new(cubes: usize, jobs: usize, tail: TailCfg, state: Option<PathBuf>) -> Self {
        let smsg = match std::env::var("J13_SMSG") {
            Ok(p) if !p.is_empty() => vec![p],
            _ => vec![util::exe(), "smsg".into()],
        };
        Self {
            smsg,
            cubes,
            jobs: jobs.max(1),
            tail,
            state,
            pool: None,
        }
    }
    pub(crate) fn cmd(&self, args: &[String]) -> Command {
        let mut c = Command::new(&self.smsg[0]);
        c.args(&self.smsg[1..]).args(args);
        c
    }
    /// one cell; returns (one graph per exact class, complete).
    #[allow(clippy::too_many_arguments)]
    pub fn sms(
        &self,
        cell: (usize, usize, usize),
        mode: cnf::Mode,
        dmax: Option<usize>,
        dmin: Option<usize>,
        connected: bool,
        budget: f64,
        tag: &str,
        extra: &[&str],
    ) -> (Vec<Graph>, bool) {
        let (n, m, t) = cell;
        let d = util::temp_dir(&format!("dc_{tag}_"));
        let p = cnf::prepare(n, m, t, mode, dmax, dmin, &d).expect("write CNF");
        let mut args = p.args.clone();
        for a in [
            "--cutoff",
            &cutoff().to_string(),
            "--frequency",
            &FREQ.to_string(),
        ] {
            args.push(a.into());
        }
        args.push("--timeout".into());
        args.push((budget as i64).max(1).to_string());
        args.extend(CADICAL.iter().map(|s| s.to_string()));
        if connected {
            args.push("--connected".into());
        }
        args.push("--all-graphs".into());
        args.extend(extra.iter().map(|s| s.to_string()));
        if self.cubes > 0 && !connected {
            return Tail::new(self, &args, &p.cnf, n, m, &d, budget).solve();
        }
        let out = self
            .cmd(&args)
            .stderr(Stdio::piped())
            .output()
            .expect("run smsg");
        let code = out.status.code().unwrap_or(-1);
        if ![0, 10, 20].contains(&code) {
            let e = String::from_utf8_lossy(&out.stderr);
            util::die(&format!("smsg exit {code}: {}", util::tail_str(&e, 500)));
        }
        let _ = fs::remove_dir_all(&d);
        let text = String::from_utf8_lossy(&out.stdout);
        (dedupe(parse_solutions(&text, n, m), n), code != 0) // 0 = --timeout hit
    }
}

/// One graph per exact class (decomp: --cutoff lets isomorphic copies through), first seen kept.
pub fn dedupe(gs: Vec<Graph>, n: usize) -> Vec<Graph> {
    let mut seen = std::collections::HashSet::new();
    gs.into_iter()
        .filter(|g| seen.insert(ffi::canon(n, g)))
        .collect()
}

/// Decode smsg model lines "[(u, w), ...]" -> columns as vertex triples.
pub fn parse_solutions(text: &str, n: usize, m: usize) -> Vec<Graph> {
    text.lines()
        .map(str::trim)
        .filter(|l| l.starts_with("[(") || l.starts_with("[]"))
        .map(|l| decode(l, n, m))
        .collect()
}
fn decode(line: &str, n: usize, m: usize) -> Graph {
    let nums: Vec<usize> = line
        .split(|c: char| !c.is_ascii_digit())
        .filter(|s| !s.is_empty())
        .map(|s| s.parse().unwrap())
        .collect();
    let mut cols: Vec<Vec<usize>> = vec![Vec::new(); m];
    for p in nums.chunks(2) {
        let (u, v) = (p[0].min(p[1]), p[0].max(p[1]));
        if u < n && n <= v {
            cols[v - n].push(u);
        }
    }
    cols.into_iter()
        .map(|mut c| {
            c.sort_unstable();
            assert_eq!(c.len(), 3, "a column without 3 vertices: {line}");
            [c[0], c[1], c[2]]
        })
        .collect()
}

fn lits(line: &str) -> Vec<i64> {
    line.split_whitespace()
        .skip(1)
        .filter(|x| *x != "0")
        .map(|x| x.parse().unwrap())
        .collect()
}
fn key(leaf: &str) -> Vec<u32> {
    leaf.split('.').map(|x| x.parse().unwrap()).collect()
}
fn depth(leaf: &str) -> usize {
    leaf.matches('.').count()
}

/// cubes by `--simple-assignment-cutoff`, solved in chunks (one smsg per chunk, shared solver),
/// per-cube CPU cap with re-splitting (off by default). State under STATE/<cnf stem>_K<cubes>/: meta.json,
/// base.cnf, cubes.txt, split/<leaf>.txt, status.jsonl (last record per leaf wins), graphs.txt (raw model
/// lines, appended before their cubes' status), leaves.tsv.
struct Tail<'a> {
    r: &'a Runner,
    n: usize,
    m: usize,
    sd: PathBuf,
    cnf: PathBuf,
    pre: Vec<String>,
    post: Vec<String>,
    /// the flags the state was started with (meta.json): pool keys stay those of the first run's jobs
    key_flags: Vec<String>,
    deadline: Instant,
    lits: BTreeMap<String, Vec<i64>>,
    status: Mutex<HashMap<String, Value>>,
}

impl<'a> Tail<'a> {
    fn new(
        r: &'a Runner,
        args: &[String],
        cnf: &Path,
        n: usize,
        m: usize,
        d: &Path,
        budget: f64,
    ) -> Self {
        let stem = cnf.file_stem().unwrap().to_string_lossy().to_string();
        let root = r.state.clone().unwrap_or_else(|| d.to_path_buf());
        let sd = root.join(format!("{stem}_K{}", r.cubes));
        fs::create_dir_all(sd.join("split")).unwrap();
        fs::create_dir_all(sd.join("chunks")).unwrap();
        let bytes = fs::read(cnf).unwrap();
        let sha = util::sha256_hex(&bytes);
        let cnf_s = cnf.display().to_string();
        let mut flags: Vec<String> = args
            .iter()
            .filter(|x| *x != "--all-graphs" && **x != cnf_s)
            .cloned()
            .collect();
        let i = flags.iter().position(|x| x == "--timeout").unwrap();
        flags.drain(i..i + 2);
        let meta = sd.join("meta.json");
        let mut key_flags = flags.clone();
        if meta.exists() {
            let mut old: Value = serde_json::from_str(&fs::read_to_string(&meta).unwrap()).unwrap();
            let old_flags: Vec<String> = old["flags"]
                .as_array()
                .unwrap()
                .iter()
                .map(|x| x.as_str().unwrap().to_string())
                .collect();
            if old["cnf_sha256"].as_str() != Some(sha.as_str())
                || sans_cutoff(&old_flags) != sans_cutoff(&flags)
            {
                util::die(&format!(
                    "state {} belongs to another CNF or flags: refuse to mix (remove it to start over)",
                    sd.display()
                ));
            }
            // only --cutoff differs (an effort bound, the classes are the same): go on, and record it once
            let now = flags
                .iter()
                .position(|x| x == "--cutoff")
                .map(|i| flags[i + 1].clone());
            let hist = old["cutoff_from"].as_array().cloned().unwrap_or_default();
            let last = hist
                .last()
                .and_then(|h| h["to"].as_str().map(String::from))
                .or_else(|| {
                    old_flags
                        .iter()
                        .position(|x| x == "--cutoff")
                        .map(|i| old_flags[i + 1].clone())
                });
            if last != now {
                let mut hist = hist;
                hist.push(serde_json::json!({"from": last, "to": now, "at_unix": std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0)}));
                eprintln!(
                    "state {}: --cutoff {} -> {} (recorded in meta.json cutoff_from)",
                    sd.display(),
                    last.as_deref().unwrap_or("?"),
                    now.as_deref().unwrap_or("?")
                );
                old["cutoff_from"] = Value::Array(hist);
                fs::write(&meta, serde_json::to_string(&old).unwrap()).unwrap();
            }
            key_flags = old_flags;
        } else {
            fs::write(sd.join("base.cnf"), &bytes).unwrap();
            let t = r.tail;
            let fl: Vec<String> = flags.iter().map(|f| util::py_str(f)).collect();
            fs::write(
                &meta,
                format!(
                    "{{\"cnf_sha256\": \"{sha}\", \"flags\": [{}], \"tail\": {{\"cap\": {}, \"split\": {}, \"depth\": {}}}}}",
                    fl.join(", "),
                    t.cap,
                    t.split,
                    t.depth
                ),
            )
            .unwrap();
        }
        let j = flags.iter().position(|x| x == "--dimacs").unwrap();
        let (pre, post) = (flags[..j].to_vec(), flags[j + 1..].to_vec());
        let deadline = Instant::now() + Duration::from_secs_f64(budget.max(0.0));
        Self {
            r,
            n,
            m,
            cnf: sd.join("base.cnf"),
            sd,
            pre,
            post,
            key_flags,
            deadline,
            lits: BTreeMap::new(),
            status: Mutex::new(HashMap::new()),
        }
    }

    /// SMS cubing of cnf; the "a" lines go to out atomically. [] = the region is empty.
    fn cube(&self, cnf: &Path, cutoff: usize, out: &Path, extra: &[&str]) -> Vec<String> {
        let mut args = self.pre.clone();
        args.push("--dimacs".into());
        args.push(cnf.display().to_string());
        args.extend(extra.iter().map(|s| s.to_string()));
        args.push("--simple-assignment-cutoff".into());
        args.push(cutoff.to_string());
        let o = self
            .r
            .cmd(&args)
            .stderr(Stdio::piped())
            .output()
            .expect("run smsg cubing");
        let text = String::from_utf8_lossy(&o.stdout);
        let lines: Vec<String> = text
            .lines()
            .filter(|l| l.starts_with("a "))
            .map(String::from)
            .collect();
        let code = o.status.code().unwrap_or(-1);
        let empty = code == 1 && text.contains("Instance is UNSAT") && lines.is_empty();
        if ![0, 10, 20].contains(&code) && !empty {
            util::die(&format!(
                "cubing failed (exit {code}): {} {}",
                util::tail_str(&String::from_utf8_lossy(&o.stderr), 300),
                util::tail_str(&text, 300)
            ));
        }
        let tmp = out.with_extension("tmp");
        fs::write(
            &tmp,
            lines.iter().map(|l| format!("{l}\n")).collect::<String>(),
        )
        .unwrap();
        fs::rename(&tmp, out).unwrap();
        lines
    }

    fn load(&mut self) {
        for f in fs::read_dir(self.sd.join("chunks")).unwrap() {
            let _ = fs::remove_file(f.unwrap().path()); // leftovers of a killed run: their cubes rerun
        }
        let top = self.sd.join("cubes.txt");
        if !top.exists() {
            let forced = self.n * (self.n - 1) / 2 + self.m * (self.m - 1) / 2;
            self.cube(&self.cnf.clone(), forced + self.r.cubes, &top, &[]);
        }
        for (j, ln) in fs::read_to_string(&top).unwrap().lines().enumerate() {
            self.lits.insert((j + 1).to_string(), lits(ln));
        }
        let sf = self.sd.join("status.jsonl");
        if sf.exists() {
            let mut st = self.status.lock().unwrap();
            for ln in fs::read_to_string(&sf)
                .unwrap()
                .lines()
                .filter(|l| !l.trim().is_empty())
            {
                let r: Value = serde_json::from_str(ln).unwrap();
                st.insert(r["leaf"].as_str().unwrap().to_string(), r);
            }
        }
        let mut split: Vec<String> = {
            let st = self.status.lock().unwrap();
            st.iter()
                .filter(|(_, r)| r["status"] == "split")
                .map(|(k, _)| k.clone())
                .collect()
        };
        split.sort_by_key(|x| key(x)); // parents before children
        for leaf in split {
            self.children(&leaf);
        }
    }

    fn children(&mut self, leaf: &str) {
        let text = fs::read_to_string(self.sd.join("split").join(format!("{leaf}.txt"))).unwrap();
        for (j, ln) in text.lines().enumerate() {
            self.lits.insert(format!("{leaf}.{}", j + 1), lits(ln));
        }
    }

    fn record(&self, rows: &[String]) {
        let mut st = self.status.lock().unwrap();
        let mut f = fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(self.sd.join("status.jsonl"))
            .unwrap();
        for r in rows {
            let v: Value = serde_json::from_str(r).unwrap();
            st.insert(v["leaf"].as_str().unwrap().to_string(), v);
            writeln!(f, "{r}").unwrap();
        }
    }

    fn state(&self, leaf: &str) -> Option<String> {
        self.status
            .lock()
            .unwrap()
            .get(leaf)
            .and_then(|r| r["status"].as_str().map(String::from))
    }

    /// Re-cube one unfinished leaf `split` levels deeper. Returns (number of children, wall s).
    fn split(&self, leaf: &str) -> (usize, f64) {
        let par = &self.lits[leaf];
        let sp = self.sd.join("split");
        let text = fs::read_to_string(&self.cnf).unwrap();
        let (head, body) = text.split_once('\n').unwrap();
        let hv: Vec<usize> = head
            .split_whitespace()
            .skip(2)
            .take(2)
            .map(|x| x.parse().unwrap())
            .collect();
        let sub = sp.join(format!("{leaf}.cnf"));
        let units: String = par.iter().map(|x| format!("{x} 0\n")).collect();
        fs::write(
            &sub,
            format!(
                "p cnf {} {}\n{}\n{units}",
                hv[0],
                hv[1] + par.len(),
                body.trim_end()
            ),
        )
        .unwrap();
        let c0 = Instant::now();
        let rows = self.cube(
            &sub,
            par.len() + self.r.tail.split,
            &sp.join(format!("{leaf}.raw")),
            &CADICAL,
        );
        let _ = fs::remove_file(&sub);
        let pset: std::collections::HashSet<i64> = par.iter().copied().collect();
        let mut out = String::new();
        for ln in &rows {
            let mut kid = par.clone();
            kid.extend(lits(ln).into_iter().filter(|x| !pset.contains(x)));
            let vars: std::collections::HashSet<i64> = kid.iter().map(|x| x.abs()).collect();
            let set: std::collections::HashSet<i64> = kid.iter().copied().collect();
            if vars.len() != set.len() {
                util::die(&format!("sub-cube of {leaf} contradicts its parent"));
            }
            out += &format!(
                "a {} 0\n",
                kid.iter()
                    .map(|x| x.to_string())
                    .collect::<Vec<_>>()
                    .join(" ")
            );
        }
        fs::write(sp.join(format!("{leaf}.txt")), out).unwrap();
        let _ = fs::remove_file(sp.join(format!("{leaf}.raw")));
        (rows.len(), c0.elapsed().as_secs_f64())
    }

    /// One smsg on a list of leaves (shared solver): models, then a status per leaf that reached a verdict.
    fn chunk(&self, ids: &[String], cap: u64) {
        let name = format!("{}_{}", ids[0], ids.len());
        let dir = self.sd.join("chunks");
        let (cf, out, err) = (
            dir.join(format!("{name}.cubes")),
            dir.join(format!("{name}.out")),
            dir.join(format!("{name}.err")),
        );
        let cubes: String = ids
            .iter()
            .map(|x| {
                format!(
                    "a {} 0\n",
                    self.lits[x]
                        .iter()
                        .map(|v| v.to_string())
                        .collect::<Vec<_>>()
                        .join(" ")
                )
            })
            .collect();
        fs::write(&cf, cubes).unwrap();
        let mut args = self.pre.clone();
        args.push("--dimacs".into());
        args.push(self.cnf.display().to_string());
        args.extend(self.post.iter().cloned());
        for a in [
            "--all-graphs",
            "--cube-file",
            &cf.display().to_string(),
            "--cubes-range",
            "1",
        ] {
            args.push(a.into());
        }
        args.push(ids.len().to_string());
        args.push("--cube-timeout".into());
        args.push(cap.to_string());
        // a chunk of capped cubes must not outlive the budget: killed 5 s after the deadline
        let wall = self
            .deadline
            .saturating_duration_since(Instant::now())
            .max(Duration::from_secs(1))
            + Duration::from_secs(5);
        let mut child = self
            .r
            .cmd(&args)
            .stdout(fs::File::create(&out).unwrap())
            .stderr(fs::File::create(&err).unwrap())
            .spawn()
            .expect("run smsg chunk");
        let t0 = Instant::now();
        loop {
            if let Some(st) = child.try_wait().unwrap() {
                let code = st.code().unwrap_or(-1);
                if ![0, 10, 20].contains(&code) {
                    let e = fs::read_to_string(&err).unwrap_or_default();
                    util::die(&format!(
                        "smsg exit {code} on chunk {name}: {}",
                        util::tail_str(&e, 500)
                    ));
                }
                break;
            }
            if t0.elapsed() > wall {
                let _ = child.kill(); // the cube in progress stays pending
                let _ = child.wait();
                break;
            }
            std::thread::sleep(Duration::from_millis(100));
        }
        let text = String::from_utf8_lossy(&fs::read(&out).unwrap()).to_string();
        let (graphs, rows) = parse_chunk(&text, ids, cap);
        self.merge(&graphs, &rows);
        for p in [cf, out, err] {
            let _ = fs::remove_file(p);
        }
    }

    /// Models first, then the status rows: a crash between the two reruns the cube.
    fn merge(&self, graphs: &[String], rows: &[String]) {
        {
            let _g = self.status.lock().unwrap(); // models first: a crash before the status reruns the cube
            let mut f = fs::OpenOptions::new()
                .create(true)
                .append(true)
                .open(self.sd.join("graphs.txt"))
                .unwrap();
            for g in graphs {
                writeln!(f, "{g}").unwrap();
            }
        }
        self.record(rows);
    }

    /// The pool version of a round of chunks: one job per cube, keyed by state + leaf (+ cap class), so a
    /// restarted run resubmits the same keys and picks up results finished while it was away.
    /// What a pool key hashes: the CNF and the flags the state started with (a later --cutoff change keeps the
    /// keys, so the coordinator updates its queued jobs instead of queueing a second copy of each).
    fn key_material(&self, cnf_sha: &str) -> String {
        let j = self.key_flags.iter().position(|x| x == "--dimacs").unwrap();
        let (pre, post) = (&self.key_flags[..j], &self.key_flags[j + 1..]);
        format!("{cnf_sha}\0{}\0{}", pre.join(" "), post.join(" "))
    }

    fn remote(&self, p: &pool::Pool, ids: &[String], cap: u64, open: bool) {
        p.register();
        let cnf = fs::read(&self.cnf).unwrap();
        let cnf_sha = p.put(&cnf);
        let state = util::sha256_hex(self.key_material(&cnf_sha).as_bytes());
        let class = if open {
            "open".to_string()
        } else {
            format!("cap{cap}")
        };
        let mut leaf_of: HashMap<String, String> = HashMap::new();
        let mut jobs = Vec::new();
        for id in ids {
            let cj = pool::CubeJob {
                leaf: id.clone(),
                lits: self.lits[id].clone(),
                pre: self.pre.clone(),
                post: self.post.clone(),
                cap,
            };
            let blob = p.put(&serde_json::to_vec(&cj).unwrap());
            let key = format!("{}/{id}/{class}", &state[..16]);
            jobs.push(p.job(key.clone(), &cnf_sha, &blob, cap));
            leaf_of.insert(key, id.clone());
        }
        // a failed cube is not retried here: it stays pending in the state and the next round resubmits it
        let d = labpool::adapter::Drive {
            deadline: Some(self.deadline),
            ..labpool::adapter::Drive::new(pool::PROBLEM)
        };
        let left = labpool::adapter::drive(&p.c, &d, jobs, |f| {
            let leaf = &leaf_of[&f.key];
            let out: pool::CubeOut =
                match (f.result.exit, serde_json::from_str(f.result.stdout.trim())) {
                    (0, Ok(o)) => o,
                    _ => {
                        return labpool::adapter::Outcome::Failed(format!(
                            "cube {leaf} on {}: exit {}{}, peak {} MB",
                            f.result.worker,
                            f.result.exit,
                            if f.result.killed.is_empty() {
                                String::new()
                            } else {
                                format!(", {}", f.result.killed)
                            },
                            f.result.peak_rss_mb
                        ))
                    }
                };
            for r in &out.rows {
                let v: Value = serde_json::from_str(r).unwrap();
                if v["leaf"].as_str() != Some(leaf.as_str()) {
                    util::die(&format!(
                        "pool: a result for {leaf} carries leaf {}",
                        v["leaf"]
                    ));
                }
            }
            self.merge(&out.graphs, &out.rows);
            labpool::adapter::Outcome::Merged
        })
        .unwrap_or_else(|e| util::die(&format!("pool: {e}")));
        if Instant::now() >= self.deadline && !left.is_empty() {
            println!("  pool: budget out, {} cubes left pending", left.len());
        }
    }

    /// One round. False when nothing is left or the budget is out.
    fn step(&mut self) -> bool {
        let mut live: Vec<String> = self
            .lits
            .keys()
            .filter(|x| self.state(x).as_deref() != Some("split"))
            .cloned()
            .collect();
        live.sort_by_key(|x| key(x));
        let todo: Vec<String> = live
            .iter()
            .filter(|x| self.state(x).is_none())
            .cloned()
            .collect();
        let capped: Vec<String> = live
            .iter()
            .filter(|x| self.state(x).as_deref() == Some("timeout"))
            .cloned()
            .collect();
        let tail = self.r.tail;
        let deep: Vec<String> = if tail.cap > 0 {
            capped
                .iter()
                .filter(|x| depth(x) < tail.depth)
                .cloned()
                .collect()
        } else {
            vec![]
        };
        if !deep.is_empty() {
            let res = util::par_map(&deep, self.r.jobs, |leaf| self.split(leaf));
            for (leaf, (k, dt)) in deep.iter().zip(res) {
                println!("  split {leaf}: {k} sub-cubes ({dt:.1} s)");
                if k > 0 {
                    self.children(leaf);
                    self.record(&[format!(
                        "{{\"leaf\": \"{leaf}\", \"status\": \"split\", \"children\": {k}}}"
                    )]);
                } else {
                    self.record(&[format!(
                        "{{\"leaf\": \"{leaf}\", \"status\": \"done\", \"cpu_s\": 0, \"models\": 0, \"note\": \"empty\"}}"
                    )]);
                }
            }
            return true;
        }
        let left = self
            .deadline
            .saturating_duration_since(Instant::now())
            .as_secs();
        if left < 1 || (todo.is_empty() && capped.is_empty()) {
            return false;
        }
        let (dep, ids, cap, open) = if !todo.is_empty() {
            let dep = todo.iter().map(|x| depth(x)).min().unwrap();
            let ids: Vec<String> = todo.into_iter().filter(|x| depth(x) == dep).collect();
            let cap = if dep >= tail.depth || tail.cap == 0 {
                left
            } else {
                left.min(tail.cap << dep)
            };
            (dep, ids, cap, dep >= tail.depth || tail.cap == 0)
        } else {
            (tail.depth, capped, left, true) // leaves that ran out of budget earlier: rerun with what is left
        };
        if let Some(p) = &self.r.pool {
            self.remote(p, &ids, cap, open);
            let done = ids
                .iter()
                .filter(|x| self.state(x).as_deref() == Some("done"))
                .count();
            println!("  pool ran {} cubes at depth {dep}: {done} done", ids.len());
            return true;
        }
        let k = ids.len().min(4 * self.r.jobs).max(1);
        let cuts: Vec<Vec<String>> = (0..k)
            .map(|j| ids[j * ids.len() / k..(j + 1) * ids.len() / k].to_vec())
            .filter(|c| !c.is_empty())
            .collect();
        util::par_map(&cuts, self.r.jobs, |c| self.chunk(c, cap));
        let done = ids
            .iter()
            .filter(|x| self.state(x).as_deref() == Some("done"))
            .count();
        println!(
            "  ran {} cubes at depth {dep}, cap {cap} s: {done} done",
            ids.len()
        );
        true
    }

    fn solve(mut self) -> (Vec<Graph>, bool) {
        self.load();
        while self.step() {}
        let mut live: Vec<String> = self
            .lits
            .keys()
            .filter(|x| self.state(x).as_deref() != Some("split"))
            .cloned()
            .collect();
        live.sort_by_key(|x| key(x));
        let st = self.status.lock().unwrap().clone();
        let mut tsv = String::from("leaf\tdepth\tstatus\tcpu_s\tmodels\n");
        for x in &live {
            let (s, c, m) = match st.get(x) {
                Some(r) => (
                    r["status"].as_str().unwrap().to_string(),
                    util::py_val(&r["cpu_s"]),
                    util::py_val(&r["models"]),
                ),
                None => ("pending".into(), String::new(), String::new()),
            };
            tsv += &format!("{x}\t{}\t{s}\t{c}\t{m}\n", depth(x));
        }
        fs::write(self.sd.join("leaves.tsv"), tsv).unwrap();
        let fin = live
            .iter()
            .filter(|x| st.get(*x).is_some_and(|r| r["status"] == "done"))
            .count();
        let nsplit = st.values().filter(|r| r["status"] == "split").count();
        println!(
            "  cubes: {} ({nsplit} split), leaves {}: {fin} done, {} unfinished; state {}",
            self.lits.len(),
            live.len(),
            live.len() - fin,
            self.sd.display()
        );
        let text = fs::read_to_string(self.sd.join("graphs.txt")).unwrap_or_default();
        let gs = dedupe(parse_solutions(&text, self.n, self.m), self.n);
        (gs, !live.is_empty() && fin == live.len())
    }
}

/// Split a chunk's smsg output at "Solve cube K" lines: model lines and a status row per leaf.
pub(crate) fn parse_chunk(text: &str, ids: &[String], cap: u64) -> (Vec<String>, Vec<String>) {
    let mut segs: Vec<(usize, Vec<&str>)> = Vec::new();
    for ln in text.lines() {
        if let Some(k) = ln
            .strip_prefix("Solve cube ")
            .and_then(|r| r.parse::<usize>().ok())
        {
            segs.push((k, Vec::new()));
        } else if let Some(s) = segs.last_mut() {
            s.1.push(ln);
        }
    }
    let (mut graphs, mut rows) = (Vec::new(), Vec::new());
    for (k, lines) in segs {
        let leaf = &ids[k - 1];
        let g: Vec<String> = lines
            .iter()
            .filter(|l| (l.starts_with("[(") || l.starts_with("[]")) && l.ends_with(']'))
            .map(|l| l.to_string())
            .collect();
        let nm = g.len();
        graphs.extend(g); // models of a capped cube are models too
        let time = lines.iter().find_map(|l| {
            let r = l.strip_prefix("Time for cube ")?;
            let num: String = r
                .chars()
                .take_while(|c| c.is_ascii_digit() || *c == '.')
                .collect();
            (!num.is_empty()).then_some(num)
        });
        let head = format!("{{\"leaf\": \"{leaf}\", \"models\": {nm}, \"cap\": {cap}");
        if let Some(t) = time {
            rows.push(format!(
                "{head}, \"status\": \"done\", \"cpu_s\": {}}}",
                util::py_float(t.parse().unwrap())
            ));
        } else if lines.iter().any(|l| l.contains("Timeout reached")) {
            rows.push(format!(
                "{head}, \"status\": \"timeout\", \"cpu_s\": {cap}}}"
            ));
        }
    }
    (graphs, rows)
}

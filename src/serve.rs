//! `duper serve`: blob store, job queue with leases, worker registry, /status. Knows no problem.
use duper::*;
use serde_json::{json, Value};
use std::{
    collections::{BTreeMap, HashMap, VecDeque},
    fs,
    path::{Path, PathBuf},
    sync::{Arc, Mutex},
    time::Instant,
};
use tiny_http::{Header, Method, Request, Response, Server};

struct JobRec {
    job: Job,
    seq: u64,
    /// lease id, worker, last beat
    lease: Option<(u64, String, Instant)>,
    /// unix time of the current lease (a re-adopted lease counts from the adoption)
    leased_at: f64,
}

/// A campaign = one (problem, label) pair, or a whole problem (label ""): a human title set by the operator
/// (`duper title`), finished-job counts that survive restarts, and recent finish times for the rate.
#[derive(Default, serde::Serialize, serde::Deserialize)]
struct Camp {
    #[serde(default)]
    title: String,
    #[serde(default)]
    done: u64,
    #[serde(skip)]
    recent: VecDeque<f64>,
}

/// Window for a campaign's rate (jobs/h) and so its ETA.
const RATE_WINDOW_S: f64 = 1800.0;
/// A worker silent this long leaves /status "workers" for the "gone" list (its totals are kept).
const GONE_S: u64 = 3600;

fn camp_key(problem: &str, label: &str) -> String {
    format!("{problem}\t{label}")
}

#[derive(Default)]
struct WorkerRec {
    beat: Beat,
    seen: Option<Instant>,
    since: f64,
    done: u64,
    cpu_s: f64,
    /// bin sha -> pass
    checks: HashMap<String, bool>,
    /// when a check failed, by binary sha: after CHECK_RETRY_S the worker may lease again and re-check
    failed_at: HashMap<String, f64>,
}

struct Q {
    dir: PathBuf,
    lease_s: u64,
    problems: HashMap<String, Problem>,
    jobs: HashMap<String, JobRec>,
    /// id -> (problem, key, result): finished, not yet acked
    results: HashMap<String, (String, String, JobResult)>,
    workers: BTreeMap<String, WorkerRec>,
    camps: BTreeMap<String, Camp>,
    seq: u64,
    next_lease: u64,
    started: f64,
    /// no new lease before this (unix s): a restart waits for the old leases to come back with the beats.
    /// 0 when the state had no open job, so nothing can be leased elsewhere (a fresh pool starts at once).
    grace_until: f64,
}

fn wjson(p: &Path, v: &impl serde::Serialize) {
    let tmp = p.with_extension("tmp");
    fs::write(&tmp, serde_json::to_vec(v).unwrap()).unwrap();
    fs::rename(&tmp, p).unwrap();
}

impl Q {
    fn load(dir: &Path, lease_s: u64) -> Q {
        for d in ["blobs", "problems", "jobs", "results"] {
            fs::create_dir_all(dir.join(d)).unwrap();
        }
        let mut q = Q {
            dir: dir.to_path_buf(),
            lease_s,
            problems: HashMap::new(),
            jobs: HashMap::new(),
            results: HashMap::new(),
            workers: BTreeMap::new(),
            camps: serde_json::from_slice(
                &fs::read(dir.join("campaigns.json")).unwrap_or_default(),
            )
            .unwrap_or_default(),
            seq: 0,
            next_lease: (now_s() as u64) << 16, // leases of an earlier run never collide
            started: now_s(),
            grace_until: 0.0,
        };
        for f in fs::read_dir(dir.join("problems")).unwrap().flatten() {
            if let Ok(p) = serde_json::from_slice::<Problem>(&fs::read(f.path()).unwrap()) {
                q.problems.insert(p.id.clone(), p);
            }
        }
        let mut js: Vec<(f64, Job)> = vec![];
        for pd in fs::read_dir(dir.join("jobs")).unwrap().flatten() {
            for f in fs::read_dir(pd.path()).unwrap().flatten() {
                let v: Value = match serde_json::from_slice(&fs::read(f.path()).unwrap()) {
                    Ok(v) => v,
                    Err(_) => continue,
                };
                if let Ok(j) = serde_json::from_value::<Job>(v["job"].clone()) {
                    js.push((v["t"].as_f64().unwrap_or(0.0), j));
                }
            }
        }
        js.sort_by(|a, b| a.0.total_cmp(&b.0));
        for (_, j) in js {
            q.seq += 1;
            q.jobs.insert(
                job_id(&j.problem, &j.key),
                JobRec {
                    job: j,
                    seq: q.seq,
                    lease: None,
                    leased_at: 0.0,
                },
            );
        }
        for pd in fs::read_dir(dir.join("results")).unwrap().flatten() {
            for f in fs::read_dir(pd.path()).unwrap().flatten() {
                let v: Value = match serde_json::from_slice(&fs::read(f.path()).unwrap()) {
                    Ok(v) => v,
                    Err(_) => continue,
                };
                let (p, k) = (
                    v["problem"].as_str().unwrap_or(""),
                    v["key"].as_str().unwrap_or(""),
                );
                if let Ok(r) = serde_json::from_value::<JobResult>(v["result"].clone()) {
                    q.results
                        .insert(job_id(p, k), (p.to_string(), k.to_string(), r));
                }
            }
        }
        eprintln!(
            "duper serve: {} problems, {} queued jobs, {} unacked results",
            q.problems.len(),
            q.jobs.len(),
            q.results.len()
        );
        // per-worker totals survive restarts (the dashboard's done / CPU-h); live state comes back with the beats
        if let Ok(b) = fs::read(dir.join("workers.json")) {
            if let Ok(m) = serde_json::from_slice::<BTreeMap<String, (u64, f64)>>(&b) {
                for (n, (done, cpu_s)) in m {
                    let w = q.workers.entry(n).or_default();
                    w.done = done;
                    w.cpu_s = cpu_s;
                }
            }
        }
        if !q.jobs.is_empty() {
            q.grace_until = q.started + lease_s as f64 / 2.0;
        }
        q
    }
    fn job_path(&self, problem: &str, id: &str) -> PathBuf {
        self.dir
            .join("jobs")
            .join(sane(problem))
            .join(format!("{id}.json"))
    }
    fn res_path(&self, problem: &str, id: &str) -> PathBuf {
        self.dir
            .join("results")
            .join(sane(problem))
            .join(format!("{id}.json"))
    }
    /// Leases whose worker went silent go back to the queue.
    fn sweep(&mut self) {
        let ls = self.lease_s;
        for j in self.jobs.values_mut() {
            if let Some((l, w, t)) = &j.lease {
                if t.elapsed().as_secs() > ls {
                    eprintln!("lease {l} of {w} expired: job requeued");
                    j.lease = None;
                }
            }
        }
    }
    fn submit(&mut self, jobs: Vec<Job>) -> Result<usize, String> {
        let mut added = 0;
        for j in jobs {
            if !self.problems.contains_key(&j.problem) {
                return Err(format!("unknown problem {}", j.problem));
            }
            let id = job_id(&j.problem, &j.key);
            if self.results.contains_key(&id) {
                continue;
            }
            let path = self.job_path(&j.problem, &id);
            if let Some(r) = self.jobs.get_mut(&id) {
                // resubmitted (a restarted driver): the queue position stays. Priority and label always follow
                // the new submission; argv, inputs and limits too while the job waits (a changed solver flag
                // reaches every queued cube), but a leased job finishes as it was given
                let mut changed = r.job.priority != j.priority || r.job.label != j.label;
                r.job.priority = j.priority;
                r.job.label = j.label.clone();
                if r.lease.is_none()
                    && (r.job.argv != j.argv
                        || r.job.inputs != j.inputs
                        || r.job.timeout_s != j.timeout_s)
                {
                    let (min_ram, max_rss) = (r.job.min_ram_mb, r.job.max_rss_mb); // an oom-cap's lesson stays
                    r.job = j;
                    r.job.min_ram_mb = r.job.min_ram_mb.max(min_ram);
                    r.job.max_rss_mb = r.job.max_rss_mb.max(max_rss);
                    changed = true;
                }
                if changed {
                    wjson(&path, &json!({"t": now_s(), "job": r.job}));
                }
                continue;
            }
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            wjson(&path, &json!({"t": now_s(), "job": j}));
            self.seq += 1;
            self.jobs.insert(
                id,
                JobRec {
                    job: j,
                    seq: self.seq,
                    lease: None,
                    leased_at: 0.0,
                },
            );
            added += 1;
        }
        Ok(added)
    }
    fn lease(&mut self, r: &LeaseReq) -> Option<Lease> {
        self.sweep();
        let w = self.workers.entry(r.worker.clone()).or_default();
        w.seen = Some(Instant::now());
        w.beat.mode = r.mode.clone();
        if r.ram_mb > 0 {
            w.beat.ram_mb = r.ram_mb;
        }
        // just restarted with open jobs: leases of the previous process come back with the workers' next beats
        // (every lease_s/4); granting new ones before that could hand a running job to a second worker
        if now_s() < self.grace_until {
            return None;
        }
        let checks = w.checks.clone();
        let failed_at = w.failed_at.clone();
        let blocked = |b: &String| {
            checks.get(b) == Some(&false)
                && failed_at
                    .get(b)
                    .is_some_and(|t| now_s() - t < CHECK_RETRY_S as f64)
        };
        let probs = &self.problems;
        let best = self
            .jobs
            .iter()
            .filter(|(_, j)| j.lease.is_none())
            .filter(|(_, j)| j.job.min_ram_mb == 0 || j.job.min_ram_mb <= r.ram_mb)
            .filter(|(_, j)| {
                probs
                    .get(&j.job.problem)
                    .and_then(|p| p.bins.get(&r.platform))
                    .is_some_and(|b| !blocked(b))
            })
            .max_by_key(|(_, j)| (j.job.priority, std::cmp::Reverse(j.seq)))
            .map(|(id, _)| id.clone())?;
        self.next_lease += 1;
        let l = self.next_lease;
        let j = self.jobs.get_mut(&best).unwrap();
        j.lease = Some((l, r.worker.clone(), Instant::now()));
        j.leased_at = now_s();
        Some(Lease {
            lease: l,
            id: best,
            job: j.job.clone(),
        })
    }
    fn beat(&mut self, b: Beat) -> Vec<u64> {
        let now = Instant::now();
        let mut held = vec![];
        for j in self.jobs.values_mut() {
            if let Some((l, w, t)) = &mut j.lease {
                if *w == b.worker && b.leases.contains(l) {
                    *t = now;
                    held.push(*l);
                }
            }
        }
        // leases granted by an earlier coordinator process: adopt them if the job is still open and unleased
        for (l, id) in &b.held {
            if held.contains(l) {
                continue;
            }
            if let Some(j) = self.jobs.get_mut(id) {
                if j.lease.is_none() {
                    j.lease = Some((*l, b.worker.clone(), now));
                    j.leased_at = now_s();
                    held.push(*l);
                }
            }
        }
        let lost: Vec<u64> = b
            .leases
            .iter()
            .filter(|l| !held.contains(l))
            .copied()
            .collect();
        let w = self.workers.entry(b.worker.clone()).or_default();
        if w.seen.is_none() {
            w.since = now_s();
        }
        w.seen = Some(now);
        w.beat = b;
        lost
    }
    fn done(&mut self, d: Done) {
        // killed over its RSS cap: not a result. Back to the queue with twice the cap, for a machine with at least
        // twice that RAM; while no worker has it, the job waits ("held" in /status) instead of looping
        if d.result.killed == "oom-cap" {
            let path = self
                .jobs
                .get(&d.id)
                .map(|j| self.job_path(&j.job.problem, &d.id));
            if let (Some(j), Some(path)) = (self.jobs.get_mut(&d.id), path) {
                if j.lease.as_ref().is_some_and(|x| x.0 == d.lease) {
                    let cap = j.job.max_rss_mb.max(d.result.peak_rss_mb).max(1);
                    j.job.max_rss_mb = cap * 2;
                    j.job.min_ram_mb = cap * 4;
                    j.lease = None;
                    wjson(&path, &json!({"t": now_s(), "job": j.job}));
                    eprintln!(
                        "job {} ({}) oom-cap on {} at {} MB: requeued for >= {} MB RAM",
                        j.job.key,
                        j.job.label,
                        d.result.worker,
                        d.result.peak_rss_mb,
                        j.job.min_ram_mb
                    );
                }
            }
            return;
        }
        let Some(j) = self.jobs.remove(&d.id) else {
            return; // already finished by another lease, acked, or cancelled
        };
        let _ = fs::remove_file(self.job_path(&j.job.problem, &d.id));
        if let Some(w) = self.workers.get_mut(&d.result.worker) {
            w.done += 1;
            w.cpu_s += d.result.cpu_s;
            let m: BTreeMap<&String, (u64, f64)> = self
                .workers
                .iter()
                .map(|(n, w)| (n, (w.done, w.cpu_s)))
                .collect();
            wjson(&self.dir.join("workers.json"), &m);
        }
        let now = now_s();
        for label in [j.job.label.as_str(), ""] {
            let c = self
                .camps
                .entry(camp_key(&j.job.problem, label))
                .or_default();
            c.done += 1;
            c.recent.push_back(now);
            while c.recent.front().is_some_and(|t| now - t > RATE_WINDOW_S) {
                c.recent.pop_front();
            }
        }
        wjson(&self.dir.join("campaigns.json"), &self.camps);
        let p = self.res_path(&j.job.problem, &d.id);
        fs::create_dir_all(p.parent().unwrap()).unwrap();
        wjson(
            &p,
            &json!({"problem": j.job.problem, "key": j.job.key, "result": d.result}),
        );
        self.results
            .insert(d.id, (j.job.problem.clone(), j.job.key.clone(), d.result));
    }
    fn release(&mut self, lease: u64, id: &str) {
        if let Some(j) = self.jobs.get_mut(id) {
            if j.lease.as_ref().is_some_and(|x| x.0 == lease) {
                j.lease = None;
            }
        }
    }
    fn status(&mut self) -> Value {
        self.sweep();
        let mut probs = serde_json::Map::new();
        for (id, p) in &self.problems {
            let queued = self
                .jobs
                .values()
                .filter(|j| j.job.problem == *id && j.lease.is_none())
                .count();
            let leased = self
                .jobs
                .values()
                .filter(|j| j.job.problem == *id && j.lease.is_some())
                .count();
            let finished = self.results.values().filter(|r| r.0 == *id).count();
            // held = queued for more RAM than any worker seen has (after an oom-cap)
            let biggest = self
                .workers
                .values()
                .filter(|w| w.seen.is_some())
                .map(|w| w.beat.ram_mb)
                .max()
                .unwrap_or(0);
            let mut labels: BTreeMap<&str, (usize, usize, usize)> = BTreeMap::new();
            for j in self.jobs.values().filter(|j| j.job.problem == *id) {
                let e = labels.entry(&j.job.label).or_default();
                if j.lease.is_some() {
                    e.1 += 1
                } else {
                    e.0 += 1;
                    if j.job.min_ram_mb > biggest {
                        e.2 += 1
                    }
                }
            }
            // a titled campaign stays listed after its last job finished (done, 0 left)
            let prefix = camp_key(id, "");
            for (k, c) in &self.camps {
                if let Some(l) = k.strip_prefix(&prefix) {
                    if !l.is_empty() && !c.title.is_empty() {
                        labels.entry(l).or_default();
                    }
                }
            }
            let now = now_s();
            let camp = |l: &str, left: usize| -> Value {
                let c = self.camps.get(&camp_key(id, l));
                let n = c.map_or(0, |c| {
                    c.recent
                        .iter()
                        .filter(|t| now - **t <= RATE_WINDOW_S)
                        .count()
                });
                let rate_h = n as f64 * 3600.0 / RATE_WINDOW_S;
                json!({"title": c.map_or("", |c| c.title.as_str()), "done": c.map_or(0, |c| c.done),
                       "rate_h": rate_h,
                       "eta_s": if rate_h > 0.0 { Some((left as f64 / rate_h * 3600.0) as u64) } else { None }})
            };
            let labels: serde_json::Map<String, Value> = labels
                .into_iter()
                .map(|(l, (q, s, h))| {
                    let mut v = json!({"queued": q, "leased": s, "held": h});
                    v.as_object_mut()
                        .unwrap()
                        .extend(camp(l, q + s).as_object().unwrap().clone());
                    (l.to_string(), v)
                })
                .collect();
            let mut v = json!({"queued": queued, "leased": leased, "unacked": finished,
                               "platforms": p.bins.keys().collect::<Vec<_>>(), "labels": labels});
            v.as_object_mut()
                .unwrap()
                .extend(camp("", queued + leased).as_object().unwrap().clone());
            probs.insert(id.clone(), v);
        }
        // one row per running job: which machine has it and for how long (keys and labels only, no inputs)
        let mut leases: Vec<Value> = self
            .jobs
            .values()
            .filter_map(|j| {
                let (l, w, _) = j.lease.as_ref()?;
                Some(json!({"lease": l, "problem": j.job.problem, "label": j.job.label, "key": j.job.key,
                            "worker": w, "since": j.leased_at}))
            })
            .collect();
        leases.sort_by(|a, b| {
            a["since"]
                .as_f64()
                .partial_cmp(&b["since"].as_f64())
                .unwrap()
        });
        let ws: Vec<Value> = self
            .workers
            .iter()
            // totals of a worker not back since the restart, or silent over GONE_S: kept, not shown
            .filter(|(_, w)| w.seen.is_some_and(|t| t.elapsed().as_secs() <= GONE_S))
            .map(|(n, w)| {
                let leased = self
                    .jobs
                    .values()
                    .filter(|j| j.lease.as_ref().is_some_and(|l| l.1 == *n))
                    .count();
                let checks: BTreeMap<String, bool> = self
                    .problems
                    .iter()
                    .filter_map(|(pid, p)| {
                        p.bins
                            .get(&w.beat.platform)
                            .and_then(|b| w.checks.get(b))
                            .map(|ok| (pid.clone(), *ok))
                    })
                    .collect();
                json!({"name": n, "platform": w.beat.platform, "threads": w.beat.threads,
                       "slots": w.beat.slots, "mode": w.beat.mode, "detail": w.beat.detail,
                       "version": w.beat.version,
                       "seen_s": w.seen.map(|t| t.elapsed().as_secs()), "leased": leased,
                       "done": w.done, "cpu_s": (w.cpu_s * 10.0).round() / 10.0,
                       "ram_mb": w.beat.ram_mb, "avail_mb": w.beat.avail_mb, "swap_mb": w.beat.swap_mb,
                       "disk_free_mb": w.beat.disk_free_mb,
                       "checks": checks})
            })
            .collect();
        let gone: Vec<&String> = self
            .workers
            .iter()
            .filter(|(_, w)| w.seen.is_some_and(|t| t.elapsed().as_secs() > GONE_S))
            .map(|(n, _)| n)
            .collect();
        json!({"pool": "duper", "version": env!("CARGO_PKG_VERSION"), "now": now_s(),
               "up_s": (now_s() - self.started) as u64, "lease_s": self.lease_s,
               "problems": probs, "workers": ws, "gone": gone, "leases": leases})
    }
}

/// A file-name-safe problem id.
fn sane(s: &str) -> String {
    s.chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '-' || c == '_' {
                c
            } else {
                '_'
            }
        })
        .collect()
}

fn is_sha(s: &str) -> bool {
    s.len() == 64
        && s.bytes()
            .all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase())
}

fn reply(req: Request, code: u16, v: Value) {
    let h = Header::from_bytes("Content-Type", "application/json").unwrap();
    let _ = req.respond(
        Response::from_string(v.to_string())
            .with_status_code(code)
            .with_header(h),
    );
}

fn handle(q: &Mutex<Q>, token: &str, mut req: Request) {
    let auth = req
        .headers()
        .iter()
        .find(|h| h.field.equiv("Authorization"))
        .map(|h| h.value.as_str().to_string())
        .unwrap_or_default();
    if !ct_eq(auth.as_bytes(), format!("Bearer {token}").as_bytes()) {
        return reply(req, 401, json!({"error": "token"}));
    }
    let url = req.url().to_string();
    let method = req.method().clone();
    let mut body = Vec::new();
    if req.as_reader().read_to_end(&mut body).is_err() {
        return reply(req, 400, json!({"error": "body"}));
    }
    let jv = || serde_json::from_slice::<Value>(&body).unwrap_or(Value::Null);
    let dir = q.lock().unwrap().dir.clone();
    // blobs: no queue lock for the bytes
    if let Some(sha) = url.strip_prefix("/blob/") {
        if !is_sha(sha) {
            return reply(req, 400, json!({"error": "sha"}));
        }
        let p = dir.join("blobs").join(sha);
        return match method {
            Method::Head => {
                let code = if p.exists() { 200 } else { 404 };
                let _ = req.respond(Response::empty(code));
            }
            Method::Get => match fs::File::open(&p) {
                Ok(f) => {
                    let _ = req.respond(Response::from_file(f));
                }
                Err(_) => reply(req, 404, json!({"error": "no blob"})),
            },
            Method::Put => {
                if sha256_hex(&body) != sha {
                    return reply(req, 400, json!({"error": "hash mismatch"}));
                }
                // concurrent PUTs of one blob are normal (several drivers share a CNF): each writes its own temp
                static N: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
                let n = N.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                let tmp = p.with_extension(format!("tmp{}.{n}", std::process::id()));
                match fs::write(&tmp, &body).and_then(|_| fs::rename(&tmp, &p)) {
                    Ok(()) => reply(req, 200, json!({"ok": true})),
                    Err(_) if p.exists() => {
                        let _ = fs::remove_file(&tmp);
                        reply(req, 200, json!({"ok": true}))
                    }
                    Err(e) => {
                        let _ = fs::remove_file(&tmp);
                        reply(req, 500, json!({"error": format!("blob write: {e}")}))
                    }
                }
            }
            _ => reply(req, 405, json!({})),
        };
    }
    let mut g = q.lock().unwrap();
    match (method, url.as_str()) {
        (Method::Get, "/status") => {
            let v = g.status();
            reply(req, 200, v)
        }
        (Method::Post, "/problem") => match serde_json::from_slice::<Problem>(&body) {
            Ok(p) if !p.id.is_empty() => {
                if g.problems.get(&p.id) != Some(&p) {
                    eprintln!(
                        "problem {} registered: {:?}",
                        p.id,
                        p.bins.keys().collect::<Vec<_>>()
                    );
                    wjson(
                        &g.dir.join("problems").join(format!("{}.json", sane(&p.id))),
                        &p,
                    );
                    g.problems.insert(p.id.clone(), p);
                }
                reply(req, 200, json!({"ok": true}))
            }
            _ => reply(req, 400, json!({"error": "problem"})),
        },
        (Method::Get, u) if u.starts_with("/problem/") => {
            match g.problems.get(&u["/problem/".len()..]) {
                Some(p) => {
                    let v = serde_json::to_value(p).unwrap();
                    reply(req, 200, v)
                }
                None => reply(req, 404, json!({"error": "no problem"})),
            }
        }
        (Method::Post, "/jobs") => match serde_json::from_slice::<Vec<Job>>(&body) {
            Ok(js) => match g.submit(js) {
                Ok(n) => reply(req, 200, json!({"added": n})),
                Err(e) => reply(req, 400, json!({"error": e})),
            },
            Err(e) => reply(req, 400, json!({"error": e.to_string()})),
        },
        (Method::Post, "/results") => {
            let v = jv();
            let p = v["problem"].as_str().unwrap_or("").to_string();
            let keys: Option<Vec<String>> =
                serde_json::from_value(v["keys"].clone()).ok().flatten();
            let out: Vec<Finished> = match keys {
                Some(ks) => ks
                    .iter()
                    .filter_map(|k| g.results.get(&job_id(&p, k)))
                    .map(|r| Finished {
                        key: r.1.clone(),
                        result: r.2.clone(),
                    })
                    .collect(),
                None => g
                    .results
                    .values()
                    .filter(|r| r.0 == p)
                    .map(|r| Finished {
                        key: r.1.clone(),
                        result: r.2.clone(),
                    })
                    .collect(),
            };
            reply(req, 200, serde_json::to_value(out).unwrap())
        }
        (Method::Post, "/ack") | (Method::Post, "/cancel") => {
            let cancel = url == "/cancel";
            let v = jv();
            let p = v["problem"].as_str().unwrap_or("").to_string();
            let keys: Vec<String> = serde_json::from_value(v["keys"].clone()).unwrap_or_default();
            for k in keys {
                let id = job_id(&p, &k);
                if cancel {
                    if g.jobs.get(&id).is_some_and(|j| j.lease.is_none()) {
                        g.jobs.remove(&id);
                        let _ = fs::remove_file(g.job_path(&p, &id));
                    }
                } else if g.results.remove(&id).is_some() {
                    let _ = fs::remove_file(g.res_path(&p, &id));
                }
            }
            reply(req, 200, json!({"ok": true}))
        }
        // stop a whole problem (or one label of it) now: queued jobs are dropped and running ones too, so each
        // worker sees its lease as lost on its next beat and kills the job (the `duper stop` command)
        (Method::Post, "/title") => {
            // a human title for a problem or one of its labels (the dashboard's campaign row); "" clears it
            let v = jv();
            let (p, l) = (
                v["problem"].as_str().unwrap_or(""),
                v["label"].as_str().unwrap_or(""),
            );
            if !g.problems.contains_key(p) {
                return reply(req, 404, json!({"error": "no such problem"}));
            }
            let title = v["title"]
                .as_str()
                .unwrap_or("")
                .chars()
                .take(200)
                .collect();
            g.camps.entry(camp_key(p, l)).or_default().title = title;
            wjson(&g.dir.join("campaigns.json"), &g.camps);
            reply(req, 200, json!({"ok": true}))
        }
        (Method::Post, "/stop") => {
            let v = jv();
            let p = v["problem"].as_str().unwrap_or("").to_string();
            let label = v["label"].as_str().map(str::to_string);
            let ids: Vec<(String, bool)> = g
                .jobs
                .iter()
                .filter(|(_, j)| {
                    j.job.problem == p && label.as_ref().is_none_or(|l| *l == j.job.label)
                })
                .map(|(id, j)| (id.clone(), j.lease.is_some()))
                .collect();
            let running = ids.iter().filter(|(_, r)| *r).count();
            for (id, _) in &ids {
                g.jobs.remove(id);
                let _ = fs::remove_file(g.job_path(&p, id));
            }
            reply(
                req,
                200,
                json!({"ok": true, "stopped": ids.len(), "running": running}),
            )
        }
        (Method::Post, "/lease") => match serde_json::from_slice::<LeaseReq>(&body) {
            Ok(r) => match g.lease(&r) {
                Some(l) => reply(req, 200, serde_json::to_value(l).unwrap()),
                None => {
                    let _ = req.respond(Response::empty(204));
                }
            },
            Err(e) => reply(req, 400, json!({"error": e.to_string()})),
        },
        (Method::Post, "/beat") => match serde_json::from_slice::<Beat>(&body) {
            Ok(b) => {
                let lost = g.beat(b);
                let ls = g.lease_s;
                reply(req, 200, json!({"lost": lost, "lease_s": ls}))
            }
            Err(e) => reply(req, 400, json!({"error": e.to_string()})),
        },
        (Method::Post, "/done") => match serde_json::from_slice::<Done>(&body) {
            Ok(d) => {
                g.done(d);
                reply(req, 200, json!({"ok": true}))
            }
            Err(e) => reply(req, 400, json!({"error": e.to_string()})),
        },
        (Method::Post, "/release") => {
            let v = jv();
            g.release(
                v["lease"].as_u64().unwrap_or(0),
                v["id"].as_str().unwrap_or(""),
            );
            reply(req, 200, json!({"ok": true}))
        }
        (Method::Post, "/check") => match serde_json::from_slice::<CheckReport>(&body) {
            Ok(c) => {
                eprintln!(
                    "check {} on {}: pass={} {}",
                    c.problem, c.worker, c.pass, c.detail
                );
                let w = g.workers.entry(c.worker.clone()).or_default();
                if !c.pass {
                    w.failed_at.insert(c.bin.clone(), now_s());
                }
                w.checks.insert(c.bin, c.pass);
                reply(req, 200, json!({"ok": true}))
            }
            Err(e) => reply(req, 400, json!({"error": e.to_string()})),
        },
        _ => reply(req, 404, json!({"error": "no route"})),
    }
}

fn ct_eq(a: &[u8], b: &[u8]) -> bool {
    a.len() == b.len() && a.iter().zip(b).fold(0u8, |x, (p, q)| x | (p ^ q)) == 0
}

pub fn run(listen: &str, dir: &Path, token: String, lease_s: u64) {
    let q = Arc::new(Mutex::new(Q::load(dir, lease_s)));
    let srv = Arc::new(Server::http(listen).unwrap_or_else(|e| {
        eprintln!("duper serve: cannot listen on {listen}: {e}");
        std::process::exit(2)
    }));
    eprintln!("duper serve: listening on {listen}, dir {}", dir.display());
    let token = Arc::new(token);
    // blob downloads to a slow far worker hold a thread for minutes: enough threads that the API never waits
    let hs: Vec<_> = (0..64)
        .map(|_| {
            let (srv, q, token) = (srv.clone(), q.clone(), token.clone());
            std::thread::spawn(move || {
                for req in srv.incoming_requests() {
                    handle(&q, &token, req);
                }
            })
        })
        .collect();
    for h in hs {
        let _ = h.join();
    }
}

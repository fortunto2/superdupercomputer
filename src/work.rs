//! `duper work`: dial out, lease jobs, run them under the power policy, post results (DESIGN.md).
//! Unix only for now (process groups, SIGSTOP); Windows machines run the Linux build under WSL.
use duper::{policy, res, *};
use std::{
    collections::HashMap,
    fs,
    os::unix::{fs::PermissionsExt, process::CommandExt},
    path::{Path, PathBuf},
    process::{Command, Stdio},
    sync::{
        atomic::{AtomicBool, AtomicI32, AtomicU64, Ordering::SeqCst},
        Arc, Mutex,
    },
    time::{Duration, Instant},
};

pub struct Cfg {
    pub server: String,
    pub token: String,
    pub name: String,
    pub slots: usize,
    pub cache: PathBuf,
    pub policy: policy::Cfg,
    pub poll_s: u64,
    pub release_after_s: u64,
    /// exit after this many seconds with nothing to do (tests); 0 = never
    pub exit_idle_s: u64,
}

struct Job1 {
    lease: Lease,
    pgid: AtomicI32,
    paused: AtomicBool,
    /// killed by the worker (lease lost or released): the thread drops the result
    dropped: AtomicBool,
    finished: AtomicBool,
    /// the priority last applied (ac-low = true), so taskpolicy runs only on a change
    low: Mutex<Option<bool>>,
    /// peak RSS of the job's process group, MB (the guard's sampler)
    peak_mb: AtomicU64,
    /// "" or why the guard killed it ("oom-cap", "disk-cap")
    killed: Mutex<&'static str>,
}

struct W {
    cfg: Cfg,
    c: Client,
    check_lock: Mutex<()>,
    log: Mutex<()>,
    /// one download per blob: the other slots wait for it (62 slots once fetched one CNF 62 times)
    fetching: Mutex<std::collections::HashMap<String, Arc<Mutex<()>>>>,
}

fn say(w: &W, s: &str) {
    let _g = w.log.lock().unwrap();
    eprintln!("{} {s}", hms());
}
fn hms() -> String {
    let t = now_s() as u64;
    format!("{:02}:{:02}:{:02}", t / 3600 % 24, t / 60 % 60, t % 60)
}

fn kill_group(pg: i32, sig: i32) {
    if pg > 0 {
        unsafe { libc::kill(-pg, sig) };
    }
}

/// Background priority for every process of a group (ac-low), or back to normal (full).
fn priority(pg: i32, low: bool) {
    if pg <= 0 {
        return;
    }
    #[cfg(target_os = "macos")]
    {
        let pids = Command::new("pgrep")
            .args(["-g", &pg.to_string()])
            .output()
            .map(|o| String::from_utf8_lossy(&o.stdout).to_string())
            .unwrap_or_default();
        for p in pids.split_whitespace() {
            let _ = Command::new("taskpolicy")
                .args([if low { "-b" } else { "-B" }, "-p", p])
                .stderr(Stdio::null())
                .status();
        }
    }
    #[cfg(not(target_os = "macos"))]
    if low {
        // one way: an unprivileged process cannot lower nice again; new jobs start at normal priority
        unsafe { libc::setpriority(libc::PRIO_PGRP, pg as libc::id_t, 19) };
    }
}

impl W {
    fn blob(&self, sha: &str) -> R<PathBuf> {
        let p = self.cfg.cache.join("blobs").join(sha);
        if p.exists() {
            return Ok(p);
        }
        let gate = self
            .fetching
            .lock()
            .unwrap()
            .entry(sha.to_string())
            .or_default()
            .clone();
        let _g = gate.lock().unwrap();
        if p.exists() {
            return Ok(p); // another slot fetched it while this one waited
        }
        let data = self.c.get_blob(sha)?;
        let tmp = p.with_extension(
            format!("tmp{:?}", std::thread::current().id()).replace(['(', ')'], ""),
        );
        fs::write(&tmp, data).map_err(|e| e.to_string())?;
        fs::set_permissions(&tmp, fs::Permissions::from_mode(0o555)).map_err(|e| e.to_string())?;
        fs::rename(&tmp, &p).map_err(|e| e.to_string())?;
        Ok(p)
    }

    /// The problem's binary for this platform, known-answer checked (once per sha). Err = do not run.
    fn bin(&self, problem: &str) -> R<PathBuf> {
        let p = self.c.problem(problem)?;
        let sha = p
            .bins
            .get(&platform())
            .ok_or(format!("no {} binary for {}", problem, platform()))?
            .clone();
        let bin = self.blob(&sha)?;
        // a blob placed in the cache by hand (a pre-seeded far box) may lack the exec bit
        if fs::metadata(&bin).is_ok_and(|m| m.permissions().mode() & 0o111 == 0) {
            let _ = fs::set_permissions(&bin, fs::Permissions::from_mode(0o555));
        }
        let _g = self.check_lock.lock().unwrap();
        let mark = self.cfg.cache.join("checks").join(&sha);
        if let Ok(s) = fs::read_to_string(&mark) {
            // a pass is kept; a fail is retried after CHECK_RETRY_S (it may have been the machine, not the binary)
            let old = fs::metadata(&mark)
                .and_then(|m| m.modified())
                .is_ok_and(|t| t.elapsed().is_ok_and(|e| e.as_secs() >= CHECK_RETRY_S));
            if s.starts_with("pass") {
                return Ok(bin);
            } else if !old {
                return Err(format!("known-answer check failed earlier: {s}"));
            }
        }
        say(self, &format!("check {problem} {}: running", &sha[..12]));
        let argv: Vec<String> = p
            .check
            .argv
            .iter()
            .map(|a| a.replace("{bin}", &bin.display().to_string()))
            .collect();
        let t0 = Instant::now();
        let (code, _) = run_plain(&argv, p.check.timeout_s);
        let pass = code == 0;
        let detail = format!("exit {code}, {:.1} s", t0.elapsed().as_secs_f64());
        say(
            self,
            &format!("check {problem} {}: pass={pass} ({detail})", &sha[..12]),
        );
        fs::write(
            &mark,
            format!("{} {detail}", if pass { "pass" } else { "fail" }),
        )
        .ok();
        let _ = self.c.check(&CheckReport {
            worker: self.cfg.name.clone(),
            problem: problem.into(),
            bin: sha,
            pass,
            detail: detail.clone(),
        });
        if pass {
            Ok(bin)
        } else {
            Err(format!("known-answer check failed: {detail}"))
        }
    }

    /// Run one leased job; the result goes to the outbox first, then to the coordinator.
    fn run(&self, j: &Job1) {
        let l = &j.lease;
        let res = (|| -> R<JobResult> {
            let bin = self.bin(&l.job.problem)?;
            let mut ins = HashMap::new();
            for (k, sha) in &l.job.inputs {
                ins.insert(k.clone(), self.blob(sha)?);
            }
            let argv: Vec<String> = l
                .job
                .argv
                .iter()
                .map(|a| {
                    let mut s = a.replace("{bin}", &bin.display().to_string());
                    for (k, p) in &ins {
                        s = s.replace(&format!("{{in:{k}}}"), &p.display().to_string());
                    }
                    s
                })
                .collect();
            // the job's own scratch dir (its cwd): the guard caps its size, and it is removed afterwards
            let dir = job_dir(&self.cfg.cache, l.lease);
            fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
            let out = self.cfg.cache.join("run").join(format!("{}.out", l.lease));
            let child = Command::new(&argv[0])
                .args(&argv[1..])
                .current_dir(&dir)
                .stdin(Stdio::null())
                .stdout(fs::File::create(&out).map_err(|e| e.to_string())?)
                .stderr(Stdio::null())
                .process_group(0)
                .spawn()
                .map_err(|e| format!("spawn: {e}"))?;
            let pid = child.id() as i32;
            j.pgid.store(pid, SeqCst);
            let mark = self.cfg.cache.join("running").join(pid.to_string());
            fs::write(&mark, bin.display().to_string()).ok();
            // no sleep while the job runs (sleep with the lid shut is the OS's call). Kept and reaped below: a
            // dropped Child is never waited on, so each job left a zombie caffeinate until the user hit the
            // per-user process limit (886 zombies on one Mac, fork failures on another, 14 Dec 2026).
            #[cfg(target_os = "macos")]
            let mut caff = Command::new("caffeinate")
                .args(["-i", "-w", &pid.to_string()])
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .spawn()
                .ok();
            let t0 = Instant::now();
            let (mut ran, mut last) = (0.0f64, Instant::now());
            let (mut st, mut ru): (libc::c_int, libc::rusage) = (0, unsafe { std::mem::zeroed() });
            let timed_out = loop {
                let r = unsafe { libc::wait4(pid, &mut st, libc::WNOHANG, &mut ru) };
                if r == pid {
                    break false;
                }
                std::thread::sleep(Duration::from_millis(100));
                if !j.paused.load(SeqCst) {
                    ran += last.elapsed().as_secs_f64();
                }
                last = Instant::now();
                if ran > l.job.timeout_s as f64 {
                    kill_group(pid, libc::SIGKILL);
                    unsafe { libc::wait4(pid, &mut st, 0, &mut ru) };
                    break true;
                }
            };
            j.pgid.store(0, SeqCst);
            kill_group(pid, libc::SIGKILL); // leftovers of the group
            #[cfg(target_os = "macos")]
            if let Some(c) = caff.as_mut() {
                let _ = c.kill();
                let _ = c.wait();
            }
            let _ = fs::remove_file(&mark);
            let _ = fs::remove_dir_all(&dir);
            let peak_rss_mb = j.peak_mb.load(SeqCst);
            let killed = j.killed.lock().unwrap().to_string();
            let tv = |t: libc::timeval| t.tv_sec as f64 + t.tv_usec as f64 / 1e6;
            let cpu_s = tv(ru.ru_utime) + tv(ru.ru_stime);
            let exit = if timed_out {
                124
            } else if libc::WIFEXITED(st) {
                libc::WEXITSTATUS(st)
            } else {
                -libc::WTERMSIG(st)
            };
            let size = fs::metadata(&out).map(|m| m.len()).unwrap_or(0);
            let stdout = if size > l.job.max_output {
                let _ = fs::remove_file(&out);
                return Ok(JobResult {
                    exit: -1000,
                    stdout: format!("stdout over max_output ({size} bytes)"),
                    cpu_s,
                    wall_s: t0.elapsed().as_secs_f64(),
                    worker: self.cfg.name.clone(),
                    peak_rss_mb,
                    killed,
                });
            } else {
                String::from_utf8_lossy(&fs::read(&out).unwrap_or_default()).to_string()
            };
            let _ = fs::remove_file(&out);
            Ok(JobResult {
                exit,
                stdout,
                cpu_s,
                wall_s: t0.elapsed().as_secs_f64(),
                worker: self.cfg.name.clone(),
                peak_rss_mb,
                killed,
            })
        })();
        j.finished.store(true, SeqCst);
        if j.dropped.load(SeqCst) {
            return;
        }
        match res {
            Ok(r) => {
                say(
                    self,
                    &format!(
                        "lease {} done: exit {}, {:.1} cpu s, peak {} MB{}",
                        l.lease,
                        r.exit,
                        r.cpu_s,
                        r.peak_rss_mb,
                        if r.killed.is_empty() {
                            String::new()
                        } else {
                            format!(", killed: {}", r.killed)
                        }
                    ),
                );
                let d = Done {
                    lease: l.lease,
                    id: l.id.clone(),
                    result: r,
                };
                let ob = self
                    .cfg
                    .cache
                    .join("outbox")
                    .join(format!("{}.json", l.lease));
                fs::write(&ob, serde_json::to_vec(&d).unwrap()).ok();
                if self.c.done(&d).is_ok() {
                    let _ = fs::remove_file(&ob);
                }
            }
            Err(e) => {
                say(self, &format!("lease {} not run: {e}", l.lease));
                let _ = self.c.release(l.lease, &l.id, &e);
            }
        }
    }

    /// Results whose post failed (coordinator down, worker restarted): retried until accepted.
    fn flush_outbox(&self) {
        let Ok(rd) = fs::read_dir(self.cfg.cache.join("outbox")) else {
            return;
        };
        for f in rd.flatten() {
            let p = f.path();
            if let Ok(d) = serde_json::from_slice::<Done>(&fs::read(&p).unwrap_or_default()) {
                if self.c.done(&d).is_ok() {
                    let _ = fs::remove_file(&p);
                }
            }
        }
    }
}

fn job_dir(cache: &Path, lease: u64) -> PathBuf {
    cache.join("run").join(lease.to_string())
}

/// The power mode, then the memory and disk guard over it (free disk: the smaller of the cache volume and /,
/// on macOS, where it keeps swap). Also returns the probes for the beat and the RSS cap.
fn mode_now(
    w: &W,
    pol: &mut policy::Policy,
    swap_low: &mut u64,
) -> (policy::Mode, String, (res::Mem, Option<u64>)) {
    local_config(w, pol);
    let (m, d) = pol.decide(&policy::probe());
    let mem = res::mem();
    *swap_low = (*swap_low).min(mem.swap_mb);
    // macOS swaps on the / volume; elsewhere / may be a small RAM overlay (some NAS appliances) that says nothing
    let disk = [
        res::disk_free_mb(&w.cfg.cache),
        cfg!(target_os = "macos")
            .then(|| res::disk_free_mb(Path::new("/")))
            .flatten(),
    ]
    .into_iter()
    .flatten()
    .min();
    let (g, gd) = policy::guard(m, mem.ram_mb, mem.avail_mb, mem.swap_mb - *swap_low, disk);
    (g, format!("{d} {gd}"), (mem, disk))
}

/// `<cache>/config.json`, re-read every poll: settings the machine's user may change without root or a restart
/// (a worker installed as a system daemon has fixed arguments). Keys: "home_gw" (router MAC, or "" for anywhere).
fn local_config(w: &W, pol: &mut policy::Policy) {
    let Ok(b) = fs::read(w.cfg.cache.join("config.json")) else {
        return;
    };
    let Ok(v) = serde_json::from_slice::<serde_json::Value>(&b) else {
        say(w, "config.json: not valid JSON, ignored");
        return;
    };
    if let Some(g) = v["home_gw"].as_str() {
        let g = (!g.is_empty()).then(|| policy::norm_mac(g));
        if pol.cfg.home_gw != g {
            say(
                w,
                &format!("config.json: home_gw {}", g.as_deref().unwrap_or("any")),
            );
            pol.cfg.home_gw = g;
        }
    }
}

/// A short command with a wall timeout (the known-answer check).
fn run_plain(argv: &[String], timeout_s: u64) -> (i32, String) {
    let Ok(mut ch) = Command::new(&argv[0])
        .args(&argv[1..])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .process_group(0)
        .spawn()
    else {
        return (-1, "spawn failed".into());
    };
    let t0 = Instant::now();
    loop {
        if let Ok(Some(s)) = ch.try_wait() {
            return (s.code().unwrap_or(-1), String::new());
        }
        if t0.elapsed().as_secs() > timeout_s {
            kill_group(ch.id() as i32, libc::SIGKILL);
            let _ = ch.wait();
            return (124, "timeout".into());
        }
        std::thread::sleep(Duration::from_millis(100));
    }
}

/// Groups left running by a worker that was killed: stop them (only ours: their command is a cached binary).
fn reap_orphans(cache: &Path) {
    let Ok(rd) = fs::read_dir(cache.join("running")) else {
        return;
    };
    for f in rd.flatten() {
        let pg: i32 = f.file_name().to_string_lossy().parse().unwrap_or(0);
        let bin = fs::read_to_string(f.path()).unwrap_or_default();
        let cmd = Command::new("ps")
            .args(["-o", "command=", "-p", &pg.to_string()])
            .output()
            .map(|o| String::from_utf8_lossy(&o.stdout).to_string())
            .unwrap_or_default();
        if pg > 0 && !bin.is_empty() && cmd.starts_with(&bin) {
            eprintln!("killing orphan job group {pg} of an earlier worker");
            kill_group(pg, libc::SIGKILL);
        }
        let _ = fs::remove_file(f.path());
    }
}

pub fn run(mut cfg: Cfg) {
    // "server" in <cache>/config.json overrides --server at start (no root needed to change a daemon's address).
    // Used on macOS where Local Network privacy may deny the daemon the LAN but not a mesh VPN address.
    if let Some(s) = fs::read(cfg.cache.join("config.json"))
        .ok()
        .and_then(|b| serde_json::from_slice::<serde_json::Value>(&b).ok())
        .and_then(|v| v["server"].as_str().map(String::from))
        .filter(|s| !s.is_empty())
    {
        cfg.server = s;
    }
    for d in ["blobs", "checks", "run", "outbox", "running"] {
        fs::create_dir_all(cfg.cache.join(d)).unwrap();
    }
    reap_orphans(&cfg.cache);
    for e in fs::read_dir(cfg.cache.join("run"))
        .into_iter()
        .flatten()
        .flatten()
    {
        if e.file_type().is_ok_and(|t| t.is_dir()) {
            let _ = fs::remove_dir_all(e.path()); // scratch dirs of jobs from before a restart
        }
    }
    let w = Arc::new(W {
        c: Client::new(&cfg.server, &cfg.token),
        cfg,
        check_lock: Mutex::new(()),
        fetching: Mutex::default(),
        log: Mutex::new(()),
    });
    let threads = std::thread::available_parallelism()
        .map(|x| x.get())
        .unwrap_or(1);
    say(
        &w,
        &format!(
            "duper work {} as {} ({}, {threads} threads, {} slots) -> {}",
            env!("CARGO_PKG_VERSION"),
            w.cfg.name,
            platform(),
            w.cfg.slots,
            w.cfg.server
        ),
    );
    let mut pol = policy::Policy::new(w.cfg.policy.clone());
    let mut jobs: Vec<(Arc<Job1>, std::thread::JoinHandle<()>)> = vec![];
    let mut swap_low = u64::MAX;
    let (mut mode, mut detail, mut rs) = mode_now(&w, &mut pol, &mut swap_low);
    let mut last_poll = Instant::now();
    let mut last_beat: Option<Instant> = None;
    let mut no_lease_until = Instant::now();
    let mut paused_since: Option<Instant> = None;
    let mut idle_since = Instant::now();
    let mut down = false;
    let (mut last_rss, mut last_du) = (Instant::now(), Instant::now());
    let mut beat_s = 20u64; // lease_s / 4 once the coordinator has said its lease_s
    say(&w, &format!("mode {} ({detail})", mode.name()));
    loop {
        jobs.retain(|(j, _)| !j.finished.load(SeqCst));
        if last_poll.elapsed().as_secs() >= w.cfg.poll_s {
            last_poll = Instant::now();
            let (m, d, r2) = mode_now(&w, &mut pol, &mut swap_low);
            rs = r2;
            if m != mode {
                say(&w, &format!("mode {} -> {} ({d})", mode.name(), m.name()));
            }
            (mode, detail) = (m, d);
        }
        // apply the mode to running jobs
        for (j, _) in &jobs {
            let pg = j.pgid.load(SeqCst);
            let want_pause = !mode.runs();
            if want_pause != j.paused.load(SeqCst) && pg > 0 {
                kill_group(
                    pg,
                    if want_pause {
                        libc::SIGSTOP
                    } else {
                        libc::SIGCONT
                    },
                );
                j.paused.store(want_pause, SeqCst);
            }
            if !want_pause && pg > 0 {
                let low = mode == policy::Mode::AcLow;
                let mut a = j.low.lock().unwrap();
                if *a != Some(low) && (low || a.is_some()) {
                    priority(pg, low);
                }
                *a = Some(low);
            }
        }
        if mode.runs() {
            paused_since = None;
        } else if !jobs.is_empty() {
            let since = *paused_since.get_or_insert_with(Instant::now);
            if since.elapsed().as_secs() > w.cfg.release_after_s {
                for (j, _) in &jobs {
                    j.dropped.store(true, SeqCst);
                    kill_group(j.pgid.load(SeqCst), libc::SIGKILL);
                    let _ = w.c.release(j.lease.lease, &j.lease.id, mode.name());
                }
                say(
                    &w,
                    &format!(
                        "paused ({}) too long: {} jobs released",
                        mode.name(),
                        jobs.len()
                    ),
                );
                paused_since = None;
            }
        }
        // heartbeat
        if last_beat.is_none_or(|t| t.elapsed().as_secs() >= beat_s) {
            last_beat = Some(Instant::now());
            // a job that has posted its result is no longer the worker's: reporting it would read as lost
            let live: Vec<&Arc<Job1>> = jobs
                .iter()
                .map(|(j, _)| j)
                .filter(|j| !j.finished.load(SeqCst))
                .collect();
            let b = Beat {
                worker: w.cfg.name.clone(),
                platform: platform(),
                threads,
                slots: w.cfg.slots,
                mode: mode.name().into(),
                detail: detail.clone(),
                leases: live.iter().map(|j| j.lease.lease).collect(),
                version: env!("CARGO_PKG_VERSION").into(),
                held: live
                    .iter()
                    .map(|j| (j.lease.lease, j.lease.id.clone()))
                    .collect(),
                ram_mb: rs.0.ram_mb,
                avail_mb: rs.0.avail_mb,
                swap_mb: rs.0.swap_mb,
                disk_free_mb: rs.1.unwrap_or(0),
            };
            match w.c.beat(&b) {
                Ok((lost, ls)) => {
                    beat_s = (ls / 4).clamp(1, 30);
                    if down {
                        say(&w, "coordinator back");
                        down = false;
                    }
                    for (j, _) in &jobs {
                        if lost.contains(&j.lease.lease) {
                            say(&w, &format!("lease {} lost: job stopped", j.lease.lease));
                            j.dropped.store(true, SeqCst);
                            kill_group(j.pgid.load(SeqCst), libc::SIGKILL);
                        }
                    }
                    w.flush_outbox();
                }
                Err(e) => {
                    if !down {
                        say(&w, &format!("coordinator unreachable: {e}"));
                        down = true;
                    }
                }
            }
        }
        // memory and disk guard: RSS of every job's process group each 5 s, scratch dir size each 30 s
        if last_rss.elapsed().as_secs() >= 5 && !jobs.is_empty() {
            last_rss = Instant::now();
            let rss = res::group_rss_mb();
            let du = last_du.elapsed().as_secs() >= 30;
            if du {
                last_du = Instant::now();
            }
            for (j, _) in &jobs {
                let pg = j.pgid.load(SeqCst);
                if pg <= 0 || !j.killed.lock().unwrap().is_empty() {
                    continue;
                }
                let now = rss.get(&pg).copied().unwrap_or(0);
                j.peak_mb.fetch_max(now, SeqCst);
                let cap = match j.lease.job.max_rss_mb {
                    0 => (rs.0.ram_mb / 4).clamp(1, 4096),
                    c => c,
                };
                let tmp_cap = match j.lease.job.max_tmp_mb {
                    0 => 4096,
                    c => c,
                };
                let why = if rs.0.ram_mb > 0 && now > cap {
                    Some(("oom-cap", format!("RSS {now} MB > cap {cap} MB")))
                } else if du {
                    let t = res::dir_mb(&job_dir(&w.cfg.cache, j.lease.lease));
                    (t > tmp_cap)
                        .then(|| ("disk-cap", format!("scratch {t} MB > cap {tmp_cap} MB")))
                } else {
                    None
                };
                if let Some((k, msg)) = why {
                    say(&w, &format!("lease {} killed: {k} ({msg})", j.lease.lease));
                    *j.killed.lock().unwrap() = k;
                    kill_group(pg, libc::SIGKILL);
                }
            }
        }
        // lease while there is room
        while mode.takes_new()
            && !down
            && jobs.len() < w.cfg.slots
            && Instant::now() >= no_lease_until
        {
            let req = LeaseReq {
                worker: w.cfg.name.clone(),
                platform: platform(),
                mode: mode.name().into(),
                ram_mb: rs.0.ram_mb,
            };
            match w.c.lease(&req) {
                Ok(Some(l)) => {
                    let j = Arc::new(Job1 {
                        lease: l,
                        pgid: AtomicI32::new(0),
                        paused: AtomicBool::new(false),
                        dropped: AtomicBool::new(false),
                        finished: AtomicBool::new(false),
                        low: Mutex::new(None),
                        peak_mb: AtomicU64::new(0),
                        killed: Mutex::new(""),
                    });
                    let (w2, j2) = (w.clone(), j.clone());
                    let h = std::thread::spawn(move || w2.run(&j2));
                    jobs.push((j, h));
                }
                Ok(None) => {
                    no_lease_until = Instant::now() + Duration::from_secs(1);
                    break;
                }
                Err(e) => {
                    say(&w, &format!("lease failed: {e}"));
                    no_lease_until = Instant::now() + Duration::from_secs(10);
                    break;
                }
            }
        }
        if !jobs.is_empty() {
            idle_since = Instant::now();
        } else if w.cfg.exit_idle_s > 0 && idle_since.elapsed().as_secs() >= w.cfg.exit_idle_s {
            w.flush_outbox();
            say(&w, "idle: exit");
            return;
        }
        std::thread::sleep(Duration::from_millis(100));
    }
}

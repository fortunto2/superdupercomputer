//! duper: the wire contract (DESIGN.md) and the HTTP client adapters and workers use.
//! The pool knows no problem: a job is a binary's argv template over content-addressed input blobs.
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{collections::BTreeMap, time::Duration};

pub mod adapter;
pub mod policy;
#[cfg(unix)]
pub mod res;

/// A failed known-answer check is retried after this long (10 min): it may have been the machine, not the binary.
pub const CHECK_RETRY_S: u64 = 600;

/// A problem: one pinned binary per platform and its known-answer check.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct Problem {
    pub id: String,
    /// platform ("macos-aarch64", "linux-x86_64", ...) -> sha256 of the executable blob
    pub bins: BTreeMap<String, String>,
    pub check: Check,
}

/// Known-answer test: argv template ({bin} only); exit 0 = pass.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct Check {
    pub argv: Vec<String>,
    pub timeout_s: u64,
}

/// One unit of work. `key` is the adapter's stable id (idempotent submission).
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct Job {
    pub problem: String,
    pub key: String,
    /// {bin} = the problem's binary, {in:NAME} = the path of input blob NAME
    pub argv: Vec<String>,
    /// NAME -> sha256
    pub inputs: BTreeMap<String, String>,
    pub timeout_s: u64,
    #[serde(default = "default_max_output")]
    pub max_output: u64,
    /// Higher first; equal priorities go in submission order.
    #[serde(default)]
    pub priority: i32,
    /// RSS cap of the job's process group, MB; 0 = the worker's default, min(25% of its RAM, 4 GB)
    #[serde(default)]
    pub max_rss_mb: u64,
    /// size cap of the job's scratch dir (its cwd), MB; 0 = 4096
    #[serde(default)]
    pub max_tmp_mb: u64,
    /// lease only to workers with at least this RAM, MB; set by the coordinator after an oom-cap
    #[serde(default)]
    pub min_ram_mb: u64,
    /// The adapter's grouping for the dashboard (e.g. a parameter set or a batch name); shown in /status, never parsed.
    #[serde(default)]
    pub label: String,
}
fn default_max_output() -> u64 {
    16 << 20
}

/// `..Default::default()` for an adapter's job: the fields the adapter does not care about at their serde
/// defaults (a 16 MB stdout cap, priority 0, the worker's memory and disk caps), and a one-hour timeout.
impl Default for Job {
    fn default() -> Self {
        Self {
            problem: String::new(),
            key: String::new(),
            argv: Vec::new(),
            inputs: BTreeMap::new(),
            timeout_s: 3600,
            max_output: default_max_output(),
            priority: 0,
            max_rss_mb: 0,
            max_tmp_mb: 0,
            min_ram_mb: 0,
            label: String::new(),
        }
    }
}

/// The output schema, the same for every problem.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct JobResult {
    pub exit: i32,
    pub stdout: String,
    pub cpu_s: f64,
    pub wall_s: f64,
    pub worker: String,
    /// peak RSS of the job's process group, MB (sampled every few seconds)
    #[serde(default)]
    pub peak_rss_mb: u64,
    /// "" or why the worker killed it: "oom-cap" (RSS over max_rss_mb), "disk-cap" (scratch over max_tmp_mb)
    #[serde(default)]
    pub killed: String,
}

/// A leased job as the worker receives it.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Lease {
    pub lease: u64,
    /// coordinator's job id: sha256(problem + "\0" + key)
    pub id: String,
    pub job: Job,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct LeaseReq {
    pub worker: String,
    pub platform: String,
    pub mode: String,
    /// the worker's RAM, MB (0 = an old worker: only jobs without min_ram_mb)
    #[serde(default)]
    pub ram_mb: u64,
}

#[derive(Clone, Debug, Serialize, Deserialize, Default)]
pub struct Beat {
    pub worker: String,
    pub platform: String,
    pub threads: usize,
    pub slots: usize,
    pub mode: String,
    pub detail: String,
    pub leases: Vec<u64>,
    pub version: String,
    /// (lease, job id) for every lease held: a restarted coordinator re-adopts these instead of losing the work.
    #[serde(default)]
    pub held: Vec<(u64, String)>,
    /// machine resources at the last poll, MB: RAM, available memory, swap in use, free disk (cache volume)
    #[serde(default)]
    pub ram_mb: u64,
    #[serde(default)]
    pub avail_mb: u64,
    #[serde(default)]
    pub swap_mb: u64,
    #[serde(default)]
    pub disk_free_mb: u64,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Done {
    pub lease: u64,
    pub id: String,
    pub result: JobResult,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct CheckReport {
    pub worker: String,
    pub problem: String,
    pub bin: String,
    pub pass: bool,
    pub detail: String,
}

/// A finished job handed to the adapter.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Finished {
    pub key: String,
    pub result: JobResult,
}

pub fn sha256_hex(b: &[u8]) -> String {
    let d = Sha256::digest(b);
    d.iter().map(|x| format!("{x:02x}")).collect()
}

/// Coordinator's id of a job.
pub fn job_id(problem: &str, key: &str) -> String {
    sha256_hex(format!("{problem}\0{key}").as_bytes())
}

/// "macos-aarch64", "linux-x86_64", "windows-x86_64".
pub fn platform() -> String {
    format!("{}-{}", std::env::consts::OS, std::env::consts::ARCH)
}

pub fn now_s() -> f64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_secs_f64()
}

/// Token from the environment (DUPER_TOKEN) or a file; never from argv (ps shows argv).
pub fn token(file: Option<&std::path::Path>) -> Result<String, String> {
    if let Some(f) = file {
        return std::fs::read_to_string(f)
            .map(|s| s.trim().to_string())
            .map_err(|e| format!("token file {}: {e}", f.display()));
    }
    std::env::var("DUPER_TOKEN")
        .map(|s| s.trim().to_string())
        .map_err(|_| "set DUPER_TOKEN or --token-file".into())
}

/// HTTP client of the coordinator (adapters and workers).
#[derive(Clone)]
pub struct Client {
    base: String,
    auth: String,
    agent: ureq::Agent,
}

pub type R<T> = Result<T, String>;

impl Client {
    pub fn new(base: &str, token: &str) -> Self {
        let agent = ureq::AgentBuilder::new()
            .timeout_connect(Duration::from_secs(10))
            .timeout(Duration::from_secs(300))
            .build();
        Self {
            base: base.trim_end_matches('/').to_string(),
            auth: format!("Bearer {token}"),
            agent,
        }
    }
    fn url(&self, p: &str) -> String {
        format!("{}{p}", self.base)
    }
    fn post<T: Serialize>(&self, p: &str, body: &T) -> R<ureq::Response> {
        self.agent
            .post(&self.url(p))
            .set("Authorization", &self.auth)
            .send_json(serde_json::to_value(body).unwrap())
            .map_err(err)
    }
    fn json<T: for<'a> Deserialize<'a>>(r: ureq::Response) -> R<T> {
        r.into_json().map_err(|e| format!("bad json: {e}"))
    }
    pub fn has_blob(&self, sha: &str) -> R<bool> {
        match self
            .agent
            .head(&self.url(&format!("/blob/{sha}")))
            .set("Authorization", &self.auth)
            .call()
        {
            Ok(_) => Ok(true),
            Err(ureq::Error::Status(404, _)) => Ok(false),
            Err(e) => Err(err(e)),
        }
    }
    /// Upload unless present; returns the sha.
    pub fn put_blob(&self, data: &[u8]) -> R<String> {
        let sha = sha256_hex(data);
        if !self.has_blob(&sha)? {
            self.agent
                .put(&self.url(&format!("/blob/{sha}")))
                .set("Authorization", &self.auth)
                .send_bytes(data)
                .map_err(err)?;
        }
        Ok(sha)
    }
    pub fn get_blob(&self, sha: &str) -> R<Vec<u8>> {
        let r = self
            .agent
            .get(&self.url(&format!("/blob/{sha}")))
            .set("Authorization", &self.auth)
            .call()
            .map_err(err)?;
        let mut v = Vec::new();
        std::io::Read::read_to_end(&mut r.into_reader(), &mut v).map_err(|e| e.to_string())?;
        if sha256_hex(&v) != sha {
            return Err(format!("blob {sha}: hash mismatch"));
        }
        Ok(v)
    }
    pub fn put_problem(&self, p: &Problem) -> R<()> {
        self.post("/problem", p).map(|_| ())
    }
    pub fn problem(&self, id: &str) -> R<Problem> {
        let r = self
            .agent
            .get(&self.url(&format!("/problem/{id}")))
            .set("Authorization", &self.auth)
            .call()
            .map_err(err)?;
        Self::json(r)
    }
    /// Returns how many were new.
    pub fn submit(&self, jobs: &[Job]) -> R<usize> {
        let v: serde_json::Value = Self::json(self.post("/jobs", &jobs)?)?;
        Ok(v["added"].as_u64().unwrap_or(0) as usize)
    }
    /// Finished, not yet acked results of a problem (optionally only these keys).
    pub fn results(&self, problem: &str, keys: Option<&[String]>) -> R<Vec<Finished>> {
        let body = serde_json::json!({"problem": problem, "keys": keys});
        Self::json(self.post("/results", &body)?)
    }
    pub fn ack(&self, problem: &str, keys: &[String]) -> R<()> {
        let body = serde_json::json!({"problem": problem, "keys": keys});
        self.post("/ack", &body).map(|_| ())
    }
    /// Stop a problem now (or only its jobs with `label`): queued and running jobs are dropped; workers kill the
    /// running ones on their next beat. Returns (stopped, of them running).
    pub fn stop(&self, problem: &str, label: Option<&str>) -> R<(u64, u64)> {
        let body = serde_json::json!({"problem": problem, "label": label});
        let v: serde_json::Value = self
            .post("/stop", &body)?
            .into_json()
            .map_err(|e| e.to_string())?;
        Ok((
            v["stopped"].as_u64().unwrap_or(0),
            v["running"].as_u64().unwrap_or(0),
        ))
    }
    /// Name a campaign on the dashboard: the problem (label None) or one label of it; "" clears the title.
    pub fn title(&self, problem: &str, label: Option<&str>, title: &str) -> R<()> {
        let body =
            serde_json::json!({"problem": problem, "label": label.unwrap_or(""), "title": title});
        self.post("/title", &body).map(|_| ())
    }
    /// Drop queued jobs (the adapter gave up on them); leased ones finish and are dropped on arrival.
    pub fn cancel(&self, problem: &str, keys: &[String]) -> R<()> {
        let body = serde_json::json!({"problem": problem, "keys": keys});
        self.post("/cancel", &body).map(|_| ())
    }
    pub fn lease(&self, req: &LeaseReq) -> R<Option<Lease>> {
        let r = self.post("/lease", req)?;
        if r.status() == 204 {
            return Ok(None);
        }
        Self::json(r).map(Some)
    }
    /// Returns the leases the coordinator no longer holds for this worker (drop them) and its lease_s.
    pub fn beat(&self, b: &Beat) -> R<(Vec<u64>, u64)> {
        let v: serde_json::Value = Self::json(self.post("/beat", b)?)?;
        let lost = v["lost"]
            .as_array()
            .map(|a| a.iter().filter_map(|x| x.as_u64()).collect())
            .unwrap_or_default();
        Ok((lost, v["lease_s"].as_u64().unwrap_or(120)))
    }
    pub fn done(&self, d: &Done) -> R<()> {
        self.post("/done", d).map(|_| ())
    }
    pub fn release(&self, lease: u64, id: &str, reason: &str) -> R<()> {
        let body = serde_json::json!({"lease": lease, "id": id, "reason": reason});
        self.post("/release", &body).map(|_| ())
    }
    pub fn check(&self, c: &CheckReport) -> R<()> {
        self.post("/check", c).map(|_| ())
    }
    pub fn status(&self) -> R<serde_json::Value> {
        let r = self
            .agent
            .get(&self.url("/status"))
            .set("Authorization", &self.auth)
            .call()
            .map_err(err)?;
        Self::json(r)
    }
}

fn err(e: ureq::Error) -> String {
    match e {
        ureq::Error::Status(c, r) => format!("HTTP {c}: {}", r.into_string().unwrap_or_default()),
        e => e.to_string(),
    }
}

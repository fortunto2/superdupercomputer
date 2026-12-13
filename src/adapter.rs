//! The adapter's side, shared by every problem (docs/adapters.md): the binaries of a problem, driving a batch of
//! jobs to the end, and an append-only ledger for adapters that have no state format of their own.
use crate::{Client, Finished, Job, R};
use std::collections::{BTreeMap, HashMap, HashSet};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

/// A problem's binaries: `own` for this machine's platform, plus every `<prefix>-<platform>` file in `dir`
/// (e.g. `j13-linux-x86_64`), each uploaded once (content-addressed). Platform -> sha256.
pub fn bins(
    c: &Client,
    own: &Path,
    dir: Option<&Path>,
    prefix: &str,
) -> R<BTreeMap<String, String>> {
    let read = |p: &Path| std::fs::read(p).map_err(|e| format!("{}: {e}", p.display()));
    let mut b = BTreeMap::new();
    b.insert(crate::platform(), c.put_blob(&read(own)?)?);
    if let Some(d) = dir {
        let rd = std::fs::read_dir(d).map_err(|e| format!("{}: {e}", d.display()))?;
        for f in rd.flatten() {
            let name = f.file_name().to_string_lossy().to_string();
            if let Some(pl) = name.strip_prefix(&format!("{prefix}-")) {
                if pl != crate::platform() {
                    b.insert(pl.to_string(), c.put_blob(&read(&f.path())?)?);
                }
            }
        }
    }
    Ok(b)
}

/// What the adapter's merge made of one finished result.
pub enum Outcome {
    /// written into the adapter's state
    Merged,
    /// not usable (exit != 0, killed, bad output): the reason, for the log
    Failed(String),
}

/// How `drive` runs a batch.
pub struct Drive {
    pub problem: String,
    /// a failed job is submitted again this many times (0 = it comes back as left over)
    pub retries: u32,
    /// past it the jobs still open are cancelled and returned as left over
    pub deadline: Option<Instant>,
    /// a progress line on stderr this often (0 = never)
    pub progress_s: u64,
}

impl Drive {
    pub fn new(problem: &str) -> Self {
        Self {
            problem: problem.into(),
            retries: 0,
            deadline: None,
            progress_s: 60,
        }
    }
}

/// Submit `jobs` and hand each finished result to `merge` until every job is merged, has failed `retries + 1`
/// times, or the deadline passes. Submission is idempotent by key, so a restarted adapter calls this again with
/// whatever its state says is missing and picks up results that finished while it was away. A result is acked
/// after `merge` returns; one delivered again (a lost ack) is acked without a second merge. Coordinator errors
/// are retried every second. Returns the keys not merged (failed out, or open at the deadline: those are
/// cancelled).
pub fn drive(
    c: &Client,
    d: &Drive,
    jobs: Vec<Job>,
    mut merge: impl FnMut(&Finished) -> Outcome,
) -> R<Vec<String>> {
    let n = jobs.len();
    for chunk in jobs.chunks(500) {
        retry(|| c.submit(chunk))?;
    }
    let mut open: HashMap<String, Job> = jobs.into_iter().map(|j| (j.key.clone(), j)).collect();
    let (mut merged, mut failed) = (HashSet::new(), Vec::new());
    let mut tries: HashMap<String, u32> = HashMap::new();
    let (t0, mut last) = (Instant::now(), Instant::now());
    while !open.is_empty() {
        if d.deadline.is_some_and(|t| Instant::now() >= t) {
            let left: Vec<String> = open.keys().cloned().collect();
            retry(|| c.cancel(&d.problem, &left))?;
            eprintln!("  {}: deadline, {} jobs cancelled", d.problem, left.len());
            failed.extend(left);
            break;
        }
        let keys: Vec<String> = open.keys().cloned().collect();
        let fin = match c.results(&d.problem, Some(&keys)) {
            Ok(f) => f,
            Err(e) => {
                eprintln!("  {}: coordinator: {e} (retrying)", d.problem);
                std::thread::sleep(Duration::from_secs(1));
                continue;
            }
        };
        if fin.is_empty() {
            if d.progress_s > 0 && last.elapsed().as_secs() >= d.progress_s {
                last = Instant::now();
                eprintln!(
                    "  {}: {}/{n} back ({:.0} s)",
                    d.problem,
                    n - open.len(),
                    t0.elapsed().as_secs_f64()
                );
            }
            std::thread::sleep(Duration::from_millis(300));
            continue;
        }
        let (mut acked, mut again) = (Vec::new(), Vec::new());
        for f in fin {
            acked.push(f.key.clone());
            if merged.contains(&f.key) || !open.contains_key(&f.key) {
                continue; // delivered again after a lost ack, or not ours to merge
            }
            match merge(&f) {
                Outcome::Merged => {
                    open.remove(&f.key);
                    merged.insert(f.key.clone());
                }
                Outcome::Failed(why) => {
                    let t = tries.entry(f.key.clone()).or_default();
                    *t += 1;
                    eprintln!("  {}: {} failed ({why}), attempt {t}", d.problem, f.key);
                    let job = open.remove(&f.key).unwrap();
                    if *t <= d.retries {
                        again.push(job.clone());
                        open.insert(f.key.clone(), job);
                    } else {
                        failed.push(f.key.clone());
                    }
                }
            }
        }
        // ack before resubmitting: an acked key is free again, so the resubmit queues it anew
        retry(|| c.ack(&d.problem, &acked))?;
        if !again.is_empty() {
            retry(|| c.submit(&again))?;
        }
    }
    Ok(failed)
}

/// A coordinator call retried every second for up to 10 minutes (a coordinator restart takes seconds).
fn retry<T>(mut f: impl FnMut() -> R<T>) -> R<T> {
    let t0 = Instant::now();
    loop {
        match f() {
            Ok(v) => return Ok(v),
            Err(e) if t0.elapsed() < Duration::from_secs(600) => {
                eprintln!("  coordinator: {e} (retrying)");
                std::thread::sleep(Duration::from_secs(1));
            }
            Err(e) => return Err(e),
        }
    }
}

/// An adapter's state when it has no format of its own: one JSON line per merged key, `{"key": .., "value": ..}`,
/// appended and written through, so a crash loses at most the line being written (skipped on load, and closed
/// so the next record starts on a line of its own).
pub struct Ledger {
    pub path: PathBuf,
    pub done: BTreeMap<String, serde_json::Value>,
    file: std::fs::File,
}

impl Ledger {
    pub fn open(path: &Path) -> R<Self> {
        let done = std::fs::read_to_string(path)
            .unwrap_or_default()
            .lines()
            .filter_map(|l| serde_json::from_str::<serde_json::Value>(l).ok())
            .filter_map(|v| Some((v["key"].as_str()?.to_string(), v["value"].clone())))
            .collect();
        let mut file = std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(path)
            .map_err(|e| format!("{}: {e}", path.display()))?;
        // a torn last line (a crash mid-write) is closed, so the next record starts on its own line
        let text = std::fs::read(path).unwrap_or_default();
        if text.last().is_some_and(|b| *b != b'\n') {
            writeln!(file).map_err(|e| e.to_string())?;
        }
        Ok(Self {
            path: path.to_path_buf(),
            done,
            file,
        })
    }
    pub fn has(&self, key: &str) -> bool {
        self.done.contains_key(key)
    }
    /// Append one merged key (a key already there is kept as it was).
    pub fn record(&mut self, key: &str, value: serde_json::Value) -> R<()> {
        if self.has(key) {
            return Ok(());
        }
        let row = serde_json::json!({"key": key, "value": value});
        writeln!(self.file, "{row}").map_err(|e| format!("{}: {e}", self.path.display()))?;
        self.done.insert(key.to_string(), value);
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ledger_survives_reopen_and_a_torn_line() {
        let d = std::env::temp_dir().join(format!("duper-ledger-{}", std::process::id()));
        std::fs::create_dir_all(&d).unwrap();
        let p = d.join("done.jsonl");
        let _ = std::fs::remove_file(&p);
        let mut l = Ledger::open(&p).unwrap();
        l.record("a", serde_json::json!(1)).unwrap();
        l.record("a", serde_json::json!(2)).unwrap(); // kept as it was
        l.record("b", serde_json::json!({"x": 3})).unwrap();
        drop(l);
        std::fs::OpenOptions::new()
            .append(true)
            .open(&p)
            .unwrap()
            .write_all(b"{\"key\": \"c\", \"val")
            .unwrap(); // a crash mid-write
        let mut l = Ledger::open(&p).unwrap();
        assert_eq!(l.done.len(), 2);
        assert_eq!(l.done["a"], serde_json::json!(1));
        assert!(l.has("b") && !l.has("c"));
        l.record("c", serde_json::json!(4)).unwrap(); // after the torn line, on its own line
        drop(l);
        assert!(Ledger::open(&p).unwrap().has("c"));
        let _ = std::fs::remove_dir_all(&d);
    }
}

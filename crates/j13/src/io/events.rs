//! Events: one JSONL line per finished restart (`restart_finished`), new best (`new_best`) and
//! tight hit (`tight_hit`); the same row per restart into the dump file; the run summary.
use crate::domain::hypergraph::Cell;
use crate::search::{
    anneal::{Outcome, Restart},
    runner::{Chain, Sink},
};
use serde_json::{json, Value};
use std::{
    fs::{File, OpenOptions},
    io::{self, BufWriter, Write},
    path::Path,
};

pub fn append(path: &Path) -> io::Result<BufWriter<File>> {
    Ok(BufWriter::new(
        OpenOptions::new().create(true).append(true).open(path)?,
    ))
}
/// One JSON value as a line, flushed.
pub fn line(w: &mut dyn Write, v: &Value) -> io::Result<()> {
    serde_json::to_writer(&mut *w, v)?;
    w.write_all(b"\n")?;
    w.flush()
}
fn event(w: &mut dyn Write, kind: &str, mut row: Value) -> io::Result<()> {
    row["event"] = kind.into();
    line(w, &row)
}

/// The event writer and the running totals of the summary line.
pub struct Log {
    seed: u64,
    cell: Cell,
    dump: Option<BufWriter<File>>,
    events: Box<dyn Write + Send>,
    pub runs: usize,
    pub hits: usize,
    pub steps: usize,
    pub best: Option<f64>,
    pub sum: f64,
    pub top: Vec<f64>,
    pub first: Option<f64>,
}
impl Log {
    /// Events go to `events` (append) or stderr; best graphs of every restart to `dump`.
    pub fn open(
        seed: u64,
        cell: Cell,
        dump: Option<&Path>,
        events: Option<&Path>,
    ) -> io::Result<Self> {
        Ok(Self {
            seed,
            cell,
            dump: dump.map(append).transpose()?,
            events: match events {
                Some(p) => Box::new(append(p)?),
                None => Box::new(io::stderr()),
            },
            runs: 0,
            hits: 0,
            steps: 0,
            best: None,
            sum: 0.,
            top: Vec::new(),
            first: None,
        })
    }
    fn record(&self, chain: &Chain, best: &Restart, steps: usize, secs: f64) -> Value {
        json!({"chain":chain.id,"restart":chain.restart,"seed":self.seed,"n":self.cell.n,"m":self.cell.m,
            "steps":steps,"secs":secs,"score":best.score.value,"tau":best.score.tau,
            "covers":best.score.count,"edges":best.edges})
    }
}
impl Sink for Log {
    fn finished(&mut self, chain: &Chain, out: &Outcome, secs: f64) -> io::Result<()> {
        let row = self.record(chain, &out.best, out.steps, secs);
        if let Some(w) = &mut self.dump {
            line(w, &row)?;
        }
        event(&mut self.events, "restart_finished", row.clone())?;
        let score = out.best.score.value;
        if self.best.is_none_or(|v| score > v) {
            self.best = Some(score);
            event(&mut self.events, "new_best", row)?;
        }
        if let Some(hit) = &out.hit {
            self.hits += 1;
            self.first.get_or_insert(secs);
            let row = self.record(chain, hit, out.steps, secs);
            event(&mut self.events, "tight_hit", row)?;
        }
        self.sum += score;
        self.runs += 1;
        self.steps += out.steps;
        self.top.push(score);
        self.top.sort_unstable_by(|x, y| y.total_cmp(x));
        self.top.truncate(20);
        Ok(())
    }
}

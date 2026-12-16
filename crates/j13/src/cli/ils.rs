//! `j13nn-cli --mode ils`: the start graphs from dump files, new classes to the dump and events, one
//! summary line (including star polish).
use j13nn::{
    domain::hypergraph::{Cell, Triple},
    io::events::{append, line},
    search::ils::{ils, Found, IlsConfig, IlsSink},
};
use serde_json::{json, Value};
use std::{
    fs::File,
    io::{self, BufWriter, Write},
    path::{Path, PathBuf},
    sync::Mutex,
};

/// Edges of every row of the cell in the JSONL files.
pub fn read_starts(files: &[PathBuf], cell: Cell) -> Result<Vec<Vec<Triple>>, String> {
    let mut out = Vec::new();
    for f in files {
        let text = std::fs::read_to_string(f).map_err(|e| format!("{}: {e}", f.display()))?;
        for row in text.lines().filter(|l| !l.trim().is_empty()) {
            let v: Value =
                serde_json::from_str(row).map_err(|e| format!("{}: {e}", f.display()))?;
            if v["n"] == cell.n && v["m"] == cell.m {
                if let Ok(e) = serde_json::from_value(v["edges"].clone()) {
                    out.push(e);
                }
            }
        }
    }
    Ok(out)
}

/// Dump rows and events of new classes (ils and nrpa).
pub struct Writer {
    cell: Cell,
    seed: u64,
    dump: Option<BufWriter<File>>,
    events: Box<dyn Write + Send>,
}
impl Writer {
    pub fn open(
        cell: Cell,
        seed: u64,
        dump: Option<&Path>,
        events: Option<&Path>,
    ) -> io::Result<Self> {
        Ok(Writer {
            cell,
            seed,
            dump: dump.map(append).transpose()?,
            events: match events {
                Some(p) => Box::new(append(p)?),
                None => Box::new(io::stderr()),
            },
        })
    }
}
impl IlsSink for Writer {
    fn found(&mut self, f: &Found) -> io::Result<()> {
        let row = json!({"n":self.cell.n,"m":self.cell.m,"seed":self.seed,"worker":f.worker,"run":f.run,
            "secs":f.secs,"score":f.score.value,"tau":f.score.tau,"covers":f.score.count,
            "deficiency":f.deficiency,"star_moves":f.star_moves,"best":f.best,"key":f.key.to_string(),"edges":f.edges});
        if let Some(w) = &mut self.dump {
            line(w, &row)?;
        }
        let mut ev = row;
        ev["event"] = if f.tight { "tight_hit" } else { "new_class" }.into();
        line(&mut self.events, &ev)
    }
}

/// Run the ILS and print its summary line.
pub fn run(
    cfg: &IlsConfig,
    starts: &[PathBuf],
    dump: Option<&Path>,
    events: Option<&Path>,
) -> Result<(), Box<dyn std::error::Error>> {
    let cell = cfg.swap.cell;
    let graphs = read_starts(starts, cell)?;
    let sink = Mutex::new(Writer::open(cell, cfg.seed, dump, events)?);
    let r = ils(cfg, &graphs, &sink)?;
    let top: Vec<f64> = r.elite.iter().take(8).copied().collect();
    println!(
        "{}",
        json!({"mode":"ils","n":cell.n,"m":cell.m,"seed":cfg.seed,"kick":cfg.kick,"steps":cfg.swap.steps,
        "temp":cfg.swap.temp,"ecap":cfg.swap.ecap,"star":cfg.star,"threads":cfg.threads,"budget":cfg.budget,
        "starts":graphs.len(),"secs":r.secs,"runs":r.runs,"new_classes":r.new_classes,"new_best":r.new_best,
        "hits":r.hits,"tight_runs":r.tight_runs,"start_best":r.start_best,"best":r.best,"elite":top,"min_deficiency":r.min_deficiency,
        "star_gains":r.star_gains,"best_edges":r.best_edges})
    );
    Ok(())
}

//! Double star over a band: every class of the cell at or above --band in the JSONL files (deduped
//! by class key), every vertex pair (or only pairs of degree >= 3 with --deg3), exact double-star
//! move with the old stars as incumbent. One JSON line per class, then a summary.
//!   cargo run --release --example dstar -- --n 24 --m 19 --band 8.7843 --threads 2 FILES...
use clap::Parser;
use j13nn::{
    domain::{
        hypergraph::{Cell, Hypergraph, Triple},
        star::StarLimits,
        star2::double_star,
    },
    search::{canon::class_key, ils::target_tau},
};
use rayon::prelude::*;
use serde_json::{json, Value};
use std::{collections::HashSet, io::Write, path::PathBuf, time::Instant};

#[derive(Parser)]
struct Args {
    #[arg(long)]
    n: usize,
    #[arg(long)]
    m: usize,
    #[arg(long, default_value_t = 0.0)]
    band: f64,
    #[arg(long, default_value_t = 2)]
    threads: usize,
    /// only pairs of vertices of degree >= 3
    #[arg(long)]
    deg3: bool,
    /// at most this many classes, best first, after skipping --skip
    #[arg(long, default_value_t = usize::MAX)]
    classes: usize,
    #[arg(long, default_value_t = 0)]
    skip: usize,
    /// write each class's best G' (and any tight one) here
    #[arg(long)]
    out: Option<PathBuf>,
    /// no new class after this many seconds
    #[arg(long, default_value_t = 290.0)]
    budget: f64,
    #[arg(long, default_value_t = 20_000_000)]
    nodes: u64,
    /// fresh search (no incumbent): the known-answer mode
    #[arg(long)]
    fresh: bool,
    /// print one line per pair (v, w, tau_h, items, nodes, secs)
    #[arg(long)]
    trace: bool,
    files: Vec<PathBuf>,
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let a = Args::parse();
    let cell = Cell { n: a.n, m: a.m };
    let goal = target_tau(cell);
    let mut seen = HashSet::new();
    let mut graphs: Vec<(f64, Hypergraph)> = Vec::new();
    for f in &a.files {
        for row in std::fs::read_to_string(f)?
            .lines()
            .filter(|l| !l.trim().is_empty())
        {
            let v: Value = serde_json::from_str(row)?;
            if v["n"] != a.n || v["m"] != a.m {
                continue;
            }
            let Ok(e) = serde_json::from_value::<Vec<Triple>>(v["edges"].clone()) else {
                continue;
            };
            let g = Hypergraph::from_edges(a.n, &e)?;
            let s = g.score().value;
            if s >= a.band && seen.insert(class_key(&g).to_string()) {
                graphs.push((s, g));
            }
        }
    }
    graphs.sort_by(|x, y| y.0.total_cmp(&x.0));
    let total = graphs.len();
    let graphs: Vec<_> = graphs.into_iter().skip(a.skip).take(a.classes).collect();
    let mut out = a.out.as_ref().map(std::fs::File::create).transpose()?;
    let lim = StarLimits {
        covers: 1 << 18,
        nodes: a.nodes,
        incumbent: !a.fresh,
        connected: true,
    };
    let pool = rayon::ThreadPoolBuilder::new()
        .num_threads(a.threads)
        .build()?;
    let t0 = Instant::now();
    let (mut done, mut best_after, mut d2_min, mut tight) = (0, f64::MIN, u32::MAX, 0);
    for (score, g) in &graphs {
        if t0.elapsed().as_secs_f64() > a.budget {
            break;
        }
        let deg = |u: usize| g.edges().iter().filter(|e| e.contains(&u)).count();
        let mut pairs: Vec<(usize, usize)> = (0..a.n)
            .flat_map(|v| (v + 1..a.n).map(move |w| (v, w)))
            .filter(|&(v, w)| !a.deg3 || (deg(v) >= 3 && deg(w) >= 3))
            .collect();
        // heavy pairs (degree 4) first, one pair per task: the tail is one pair, not a chunk
        pairs.sort_by_key(|&(v, w)| std::cmp::Reverse(deg(v) + deg(w)));
        let t = Instant::now();
        let res: Vec<_> = pool.install(|| {
            pairs
                .par_iter()
                .with_max_len(1)
                .map(|&(v, w)| {
                    let t = Instant::now();
                    let s = double_star(g, v, w, goal, lim);
                    if a.trace {
                        let r = s
                            .as_ref()
                            .map(|s| (s.tau_h, s.items, s.nodes, s.survivors, s.exact));
                        eprintln!("pair {v} {w} {r:?} {:.3}s", t.elapsed().as_secs_f64());
                    }
                    (s, t.elapsed().as_secs_f64())
                })
                .collect()
        });
        let secs = t.elapsed().as_secs_f64();
        let mut by_tau = [0usize; 3];
        let (mut d2, mut best, mut exact, mut worst) = (u32::MAX, *score, true, 0f64);
        let mut best_edges = g.edges().to_vec();
        for (s, dt) in res.iter() {
            worst = worst.max(*dt);
            let Some(s) = s else { continue };
            by_tau[(s.tau_h + 2 - goal).min(2)] += 1;
            exact &= s.exact;
            d2 = d2.min(s.survivors);
            let g2 = Hypergraph::from_edges(a.n, &s.edges)?;
            let sc = g2.score();
            tight += usize::from(sc.tight(cell));
            if sc.tight(cell) {
                let row = json!({"event":"tight","n":a.n,"m":a.m,"edges":s.edges,"v":s.v,"w":s.w});
                println!("{row}");
                if let Some(f) = &mut out {
                    writeln!(f, "{row}")?;
                }
            }
            if sc.value > best {
                best = sc.value;
                best_edges = s.edges.clone();
            }
        }
        if let Some(f) = &mut out {
            let row = json!({"n":a.n,"m":a.m,"score":best,"from":score,"d2":d2,"edges":best_edges});
            writeln!(f, "{row}")?;
        }
        done += 1;
        best_after = best_after.max(best);
        d2_min = d2_min.min(d2);
        println!(
            "{}",
            json!({"score":score,"pairs":pairs.len(),"tau_h_goal-2":by_tau[0],"tau_h_goal-1":by_tau[1],
            "d2":d2,"best_after":best,"exact":exact,"secs":secs,"per_pair":secs * a.threads as f64 / pairs.len() as f64,
            "worst_pair":worst,"key":class_key(g).to_string(),"best_edges":best_edges})
        );
    }
    println!(
        "{}",
        json!({"summary":true,"n":a.n,"m":a.m,"goal":goal,"classes":total,"skip":a.skip,"done":done,
        "best_after":best_after,"d2_min":d2_min,"tight":tight,"secs":t0.elapsed().as_secs_f64()})
    );
    Ok(())
}

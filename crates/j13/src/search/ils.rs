//! Iterated local search around the best known graphs of a cell, tabu on class
//! keys: a step kicks a random elite member (remove `kick` random edges, refill at random), runs
//! the swap heat bath, optionally polishes the result with the exact star move, and a result of a
//! class not seen before replaces the worst elite member if it is not worse.
use super::{
    canon::{class_key, ClassKey},
    swap::{anneal_swap, SwapConfig, SwapTable},
};
use crate::domain::{
    hypergraph::{f7_with, triples, Cell, Hypergraph, Triple},
    score::Score,
    star::{star_move, StarLimits},
};
use rand::{seq::SliceRandom, Rng, SeedableRng};
use rand_xoshiro::Xoshiro256PlusPlus as SmallRng;
use std::{
    collections::HashSet,
    io,
    sync::{
        atomic::{AtomicBool, Ordering},
        Mutex,
    },
    time::Instant,
};

/// The tau a tight graph of the cell has.
pub fn target_tau(cell: Cell) -> usize {
    3 * (cell.n + cell.m) / 13 + 1
}

/// A graph after star polish.
pub struct Polish {
    pub graph: Hypergraph,
    pub score: Score,
    /// star deficiency of the final graph: the fewest minimum covers of G - v surviving v's best
    /// star, over the v with tau(G - v) = target - 1 (0 = a tight graph is one star away).
    /// None when no vertex has that tau.
    pub deficiency: Option<u32>,
    /// star moves applied (each raised the score)
    pub moves: usize,
    /// every star search was exact
    pub exact: bool,
}

/// Apply the best star move over all vertices while it raises the score.
pub fn star_polish(mut graph: Hypergraph, mut score: Score, cell: Cell, lim: StarLimits) -> Polish {
    let target = target_tau(cell);
    let mut moves = 0;
    loop {
        let mut deficiency: Option<u32> = None;
        let mut exact = true;
        let mut best: Option<(Score, Hypergraph)> = None;
        for v in 0..graph.n() {
            let Some(s) = star_move(&graph, v, lim) else {
                continue;
            };
            exact &= s.exact;
            if s.tau_h + 1 == target {
                deficiency = Some(deficiency.map_or(s.survivors, |d| d.min(s.survivors)));
            }
            let g =
                Hypergraph::from_edges(graph.n(), &s.edges).expect("a star keeps the invariant");
            let sc = g.score();
            if sc.value > best.as_ref().map_or(score.value, |b| b.0.value) + 1e-12 {
                best = Some((sc, g));
            }
        }
        match best {
            Some((sc, g)) => {
                (score, graph) = (sc, g);
                moves += 1;
            }
            None => {
                return Polish {
                    graph,
                    score,
                    deficiency,
                    moves,
                    exact,
                }
            }
        }
    }
}

#[derive(Clone, Debug)]
pub struct IlsConfig {
    /// cell, steps, start temperature and ecap of each anneal
    pub swap: SwapConfig,
    pub elite: usize,
    /// edges removed and refilled at random per kick
    pub kick: usize,
    /// star-polish every anneal result
    pub star: bool,
    pub limits: StarLimits,
    /// wall seconds to start new kicks
    pub budget: f64,
    pub threads: usize,
    pub seed: u64,
    pub stop_on_tight: bool,
    /// maximum kicks over all workers (tests)
    pub runs: Option<usize>,
}

/// A result of a class not seen before.
pub struct Found {
    pub worker: usize,
    pub run: usize,
    pub secs: f64,
    pub score: Score,
    pub edges: Vec<Triple>,
    pub key: ClassKey,
    pub deficiency: Option<u32>,
    /// star moves that raised the anneal's result
    pub star_moves: usize,
    pub tight: bool,
    /// above every score reported before it
    pub best: bool,
}
/// Where new classes go; called under a lock.
pub trait IlsSink: Send {
    fn found(&mut self, f: &Found) -> io::Result<()>;
}

#[derive(Clone, Debug, Default, serde::Serialize)]
pub struct IlsReport {
    pub runs: usize,
    pub new_classes: usize,
    pub new_best: usize,
    pub hits: usize,
    /// kicks whose result is tight, new class or not
    pub tight_runs: usize,
    pub start_best: f64,
    pub best: f64,
    pub best_edges: Vec<Triple>,
    /// elite scores, best first
    pub elite: Vec<f64>,
    pub min_deficiency: Option<u32>,
    /// anneal results the star polish improved
    pub star_gains: usize,
    pub secs: f64,
}

struct Shared {
    elite: Vec<(f64, Vec<Triple>)>,
    seen: HashSet<ClassKey>,
    report: IlsReport,
}

/// The best `size` distinct classes of the start graphs (those of the cell's size), best first,
/// and the keys of every class among the starts.
pub fn distinct_best(
    cell: Cell,
    starts: &[Vec<Triple>],
    size: usize,
) -> (Vec<(f64, Vec<Triple>)>, HashSet<ClassKey>) {
    let mut rows: Vec<(f64, Vec<Triple>, ClassKey)> = starts
        .iter()
        .filter(|e| e.len() == cell.m)
        .filter_map(|e| Hypergraph::from_edges(cell.n, e).ok())
        .filter(|g| {
            // Every F7 is detected at its last edge in input order.
            let masks = g.masks();
            masks
                .iter()
                .enumerate()
                .all(|(i, &e)| !f7_with(&masks[..i], e))
        })
        .map(|g| (g.score().value, g.edges().to_vec(), class_key(&g)))
        .collect();
    rows.sort_by(|x, y| y.0.total_cmp(&x.0));
    let mut seen = HashSet::new();
    let mut elite = Vec::new();
    for (s, e, k) in rows {
        if seen.insert(k) && elite.len() < size {
            elite.push((s, e));
        }
    }
    (elite, seen)
}

/// The elite: the best `size` distinct classes of the start graphs.
fn seed_elite(cell: Cell, starts: &[Vec<Triple>], size: usize) -> Shared {
    let (elite, seen) = distinct_best(cell, starts, size);
    let start_best = elite.first().map_or(f64::NEG_INFINITY, |x| x.0);
    Shared {
        elite,
        seen,
        report: IlsReport {
            start_best,
            best: start_best,
            ..Default::default()
        },
    }
}

/// Run the ILS until the budget, the run cap or (with stop_on_tight) a tight hit.
pub fn ils(
    cfg: &IlsConfig,
    starts: &[Vec<Triple>],
    sink: &Mutex<impl IlsSink>,
) -> Result<IlsReport, String> {
    let cell = cfg.swap.cell;
    cell.validate()?;
    if cfg.kick == 0 || cfg.kick > cell.m || cfg.threads == 0 || cfg.elite == 0 {
        return Err("kick must be in 1..=m, threads and elite positive".into());
    }
    let shared = Mutex::new(seed_elite(cell, starts, cfg.elite));
    if shared.lock().unwrap().elite.is_empty() {
        return Err(format!("no valid start graph at ({}, {})", cell.n, cell.m));
    }
    let stop = AtomicBool::new(false);
    let start = Instant::now();
    std::thread::scope(|s| {
        let handles: Vec<_> = (0..cfg.threads)
            .map(|id| {
                s.spawn({
                    let (shared, stop) = (&shared, &stop);
                    move || worker(cfg, id, shared, sink, stop, start)
                })
            })
            .collect();
        handles
            .into_iter()
            .try_for_each(|h| h.join().expect("worker panicked"))
    })
    .map_err(|e| e.to_string())?;
    let mut s = shared.into_inner().unwrap();
    s.elite.sort_by(|x, y| y.0.total_cmp(&x.0));
    s.report.best = s.elite[0].0;
    s.report.best_edges = s.elite[0].1.clone();
    s.report.elite = s.elite.iter().map(|x| x.0).collect();
    s.report.secs = start.elapsed().as_secs_f64();
    Ok(s.report)
}

/// The kicked and refilled copy of `base`, or None when the refill gets stuck.
fn kick(
    base: &[Triple],
    cfg: &IlsConfig,
    choices: &[Triple],
    rng: &mut SmallRng,
) -> Option<Hypergraph> {
    let mut keep = base.to_vec();
    keep.shuffle(rng);
    keep.truncate(base.len() - cfg.kick);
    let mut g = Hypergraph::from_edges(cfg.swap.cell.n, &keep).ok()?;
    while g.edges().len() < cfg.swap.cell.m {
        let e = g.random_edge(rng, choices)?;
        g.insert(g.edges().len(), e);
    }
    Some(g)
}

fn worker(
    cfg: &IlsConfig,
    id: usize,
    shared: &Mutex<Shared>,
    sink: &Mutex<impl IlsSink>,
    stop: &AtomicBool,
    start: Instant,
) -> io::Result<()> {
    let cell = cfg.swap.cell;
    let choices = triples(cell.n);
    let mut rng = SmallRng::seed_from_u64(
        cfg.seed
            .wrapping_add((id as u64).wrapping_mul(0x9e3779b97f4a7c15)),
    );
    let mut table = SwapTable::default();
    while !stop.load(Ordering::Relaxed) && start.elapsed().as_secs_f64() < cfg.budget {
        let base = {
            let mut s = shared.lock().unwrap();
            if cfg.runs.is_some_and(|r| s.report.runs >= r) {
                break;
            }
            s.report.runs += 1;
            let i = rng.gen_range(0..s.elite.len());
            s.elite[i].1.clone()
        };
        let Some(g) = kick(&base, cfg, &choices, &mut rng) else {
            continue;
        };
        let cancelled = || stop.load(Ordering::Relaxed);
        let Some(out) = anneal_swap(
            g,
            &cfg.swap,
            &mut table,
            &mut rng,
            cfg.stop_on_tight,
            cancelled,
        ) else {
            break;
        };
        let r = out.hit.unwrap_or(out.best);
        let g = Hypergraph::from_edges(cell.n, &r.edges).expect("anneal keeps the invariant");
        let (g, score, deficiency, star_moves) = if cfg.star {
            let p = star_polish(g, r.score, cell, cfg.limits);
            (p.graph, p.score, p.deficiency, p.moves)
        } else {
            (g, r.score, None, 0)
        };
        let key = class_key(&g);
        let mut s = shared.lock().unwrap();
        let run = s.report.runs;
        s.report.tight_runs += usize::from(score.tight(cell));
        if !s.seen.insert(key) {
            continue;
        }
        let tight = score.tight(cell);
        let rep = &mut s.report;
        rep.new_classes += 1;
        rep.hits += usize::from(tight);
        rep.star_gains += usize::from(star_moves > 0);
        if let Some(d) = deficiency {
            rep.min_deficiency = Some(rep.min_deficiency.map_or(d, |x| x.min(d)));
        }
        s.elite.sort_by(|x, y| x.0.total_cmp(&y.0));
        let best = score.value > s.elite.last().unwrap().0 + 1e-4;
        if score.value >= s.elite[0].0 {
            s.report.new_best += usize::from(best);
            s.elite[0] = (score.value, g.edges().to_vec());
        }
        let found = Found {
            worker: id,
            run,
            secs: start.elapsed().as_secs_f64(),
            score,
            edges: g.edges().to_vec(),
            key,
            deficiency,
            star_moves,
            tight,
            best,
        };
        drop(s);
        sink.lock().unwrap().found(&found)?;
        if tight && cfg.stop_on_tight {
            stop.store(true, Ordering::Relaxed);
        }
    }
    Ok(())
}

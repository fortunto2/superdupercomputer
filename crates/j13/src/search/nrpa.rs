//! Nested rollout policy adaptation (Rosin 2011) over the exact swap heat bath.
//! A nest starts from one fixed elite graph. A rollout makes `length`
//! swaps; each step draws one swap of the full table from the softmax of
//! table score / T + W[inn] - W[out] + F[phi(swap)], the first F7-free draw is applied (no
//! Metropolis). W is labelled by triples (fresh per nest: labels mean something only because the
//! start is fixed); F is indexed by a small invariant feature code `phi` and persists across the
//! nests of a worker. The value of a rollout is the best score along it (star-polished for new
//! band classes with `star`), the start's and the other starts' classes excluded; only the prefix
//! up to that best state is credited. `freeze` keeps W and F at zero: the same rollouts without
//! adaptation, the control.
use super::{
    canon::{class_key, ClassKey},
    ils::{distinct_best, star_polish, target_tau, Found, IlsSink},
    policy::{adapt, code, Cand, Policy, Seq, Step, FEATURES},
    swap::{SwapConfig, SwapTable},
};
use crate::domain::{
    hypergraph::{mask, Hypergraph, Triple, N},
    score::Score,
    star::StarLimits,
};
use rand::{Rng, SeedableRng};
use rand_xoshiro::Xoshiro256PlusPlus as SmallRng;
use std::{
    collections::{HashMap, HashSet},
    sync::{
        atomic::{AtomicBool, Ordering},
        Mutex,
    },
    time::Instant,
};

/// Default band: tau one below tight and roughly <= 18 minimum covers (8.7843 at (24, 19)).
pub const BAND_BELOW_TIGHT: f64 = 1.2157;

#[derive(Clone, Debug)]
pub struct NrpaConfig {
    /// cell, ecap and T of the rollouts (steps and temp: `length` and the fixed temperature)
    pub swap: SwapConfig,
    pub level: usize,
    /// iterations per level
    pub iters: usize,
    pub alpha: f64,
    pub freeze: bool,
    /// scores at or above it count as the top band (new classes reported, star-polished)
    pub band: f64,
    pub star: bool,
    pub limits: StarLimits,
    /// distinct start classes, best first
    pub elite: usize,
    pub budget: f64,
    pub threads: usize,
    pub seed: u64,
    pub stop_on_tight: bool,
    /// maximum nests over all workers (tests)
    pub nests: Option<usize>,
}

#[derive(Clone, Debug, Default, serde::Serialize)]
pub struct NrpaReport {
    pub nests: usize,
    pub rollouts: usize,
    /// rollouts that reached a tight graph
    pub hits: usize,
    pub tight_classes: usize,
    /// classes in the band not among the starts
    pub band_classes: usize,
    pub new_best: usize,
    pub start_best: f64,
    pub best: f64,
    pub best_edges: Vec<Triple>,
    pub min_deficiency: Option<u32>,
    pub star_gains: usize,
    /// mean rollout value at each level-1 iteration (over all level-1 calls), in 10 bins
    pub level1_curve: Vec<f64>,
    pub level1_first10: f64,
    pub level1_last10: f64,
    /// level-1 calls completed (all `iters` iterations)
    pub level1_calls: usize,
    pub secs: f64,
}

struct Shared {
    /// band and tight classes found: value after the star polish
    seen: HashMap<ClassKey, f64>,
    report: NrpaReport,
    /// per level-1 iteration: value sum, count
    trace: Vec<(f64, usize)>,
}

struct Ctx<'a, S> {
    cfg: &'a NrpaConfig,
    tabu: &'a HashSet<ClassKey>,
    shared: &'a Mutex<Shared>,
    sink: &'a Mutex<S>,
    stop: &'a AtomicBool,
    start: Instant,
}
impl<S: IlsSink> Ctx<'_, S> {
    fn done(&self) -> bool {
        self.stop.load(Ordering::Relaxed) || self.start.elapsed().as_secs_f64() >= self.cfg.budget
    }
}

/// One worker's nest state.
struct Walker<'a, S> {
    ctx: &'a Ctx<'a, S>,
    id: usize,
    g0: Hypergraph,
    s0: Score,
    table: SwapTable,
    rng: SmallRng,
    weights: Vec<f64>,
    share: [f64; N],
    cur: Seq,
    /// best sequence of each level
    bests: Vec<Seq>,
    trace: Vec<(f64, usize)>,
    rollouts: usize,
    hits: usize,
    level1_calls: usize,
}

impl<S: IlsSink> Walker<'_, S> {
    fn nest(&mut self, level: usize, pol: &mut Policy) -> f64 {
        let cfg = self.ctx.cfg;
        (self.bests[level].len, self.bests[level].value) = (0, f64::NEG_INFINITY);
        let mut complete = true;
        let mut call = Vec::new();
        for _ in 0..cfg.iters {
            if self.ctx.done() {
                complete = false;
                break;
            }
            let v = if level == 1 {
                self.rollout(pol)
            } else {
                let mut p = pol.clone();
                self.nest(level - 1, &mut p)
            };
            if level == 1 {
                call.push(v);
            }
            if v >= self.bests[level].value {
                // swap, not copy: the loser's buffers are reused by the next rollout or call
                let (lo, hi) = self.bests.split_at_mut(level);
                let src = if level == 1 {
                    &mut self.cur
                } else {
                    &mut lo[level - 1]
                };
                std::mem::swap(src, &mut hi[0]);
            }
            if !cfg.freeze {
                adapt(pol, &self.bests[level], cfg.alpha, &mut self.weights);
            }
        }
        if level == 1 && complete {
            // only complete calls enter the curve: a call cut by the budget would bias the start
            self.level1_calls += 1;
            for (t, v) in self.trace.iter_mut().zip(call).filter(|x| x.1.is_finite()) {
                t.0 += v;
                t.1 += 1;
            }
        }
        self.bests[level].value
    }

    /// Fill the candidates of the current table for step t.
    fn candidates(&mut self, g: &Hypergraph, t: usize, prev: (u32, u32)) {
        let base = self.table.base();
        let total = base.count.max(1) as f64;
        for (v, share) in self.share.iter_mut().enumerate().take(g.n) {
            *share = base.with_vertex(v) as f64 / total;
        }
        if self.cur.steps.len() <= t {
            self.cur.steps.resize_with(t + 1, Step::default);
        }
        let step = &mut self.cur.steps[t];
        step.cands.clear();
        let temp = self.ctx.cfg.swap.temp;
        for s in &self.table.swaps {
            let out = g.edges[s.out as usize];
            let inn = s.inn();
            let m = mask(inn);
            let mut d = inn.map(|v| {
                g.degree[v]
                    .saturating_sub(u8::from(out.contains(&v)))
                    .min(3)
            });
            d.sort_unstable();
            let deg = usize::from(d[0]) * 16 + usize::from(d[1]) * 4 + usize::from(d[2]);
            let share: f64 = inn.iter().map(|&v| self.share[v]).sum();
            let bucket = ((share * 2.) as usize).min(3);
            let near = (m & prev.0).count_ones() as usize * 4 + (m & prev.1).count_ones() as usize;
            step.cands.push(Cand {
                base: self.table.score(s) / temp,
                inn: code(inn),
                out: code(out),
                feat: ((near * 64 + deg) * 4 + bucket) as u16,
            });
        }
    }

    /// One rollout from the start under `pol`; leaves it in `self.cur`, returns its value.
    fn rollout(&mut self, pol: &Policy) -> f64 {
        let cfg = self.ctx.cfg;
        self.rollouts += 1;
        let mut g = self.g0.clone();
        let mut cur = self.s0;
        let mut prev = (0u32, 0u32);
        let (mut value, mut best_at, mut hit) = (f64::NEG_INFINITY, None, false);
        for t in 0..cfg.swap.steps {
            self.table.fill(&mut g, cur.tau, cfg.swap.ecap);
            self.candidates(&g, t, prev);
            let cands = &self.cur.steps[t].cands;
            let top = cands
                .iter()
                .map(|c| pol.logit(c))
                .fold(f64::NEG_INFINITY, f64::max);
            self.weights.clear();
            self.weights
                .extend(cands.iter().map(|c| (pol.logit(c) - top).exp()));
            let mut mass: f64 = self.weights.iter().sum();
            let applied = loop {
                if mass <= 0. || !mass.is_finite() {
                    break None;
                }
                let mut pivot = self.rng.gen::<f64>() * mass;
                let mut j = None;
                for (k, &w) in self.weights.iter().enumerate() {
                    if w > 0. {
                        j = Some(k);
                        pivot -= w;
                        if pivot < 0. {
                            break;
                        }
                    }
                }
                let Some(j) = j else { break None };
                match self.table.apply(&mut g, j) {
                    Some((sc, old)) => break Some((j, sc, old)),
                    None => {
                        mass -= self.weights[j];
                        self.weights[j] = 0.;
                    }
                }
            };
            let Some((j, sc, old)) = applied else { break };
            self.cur.steps[t].chosen = j;
            prev = (mask(old), mask(self.table.swaps[j].inn()));
            cur = sc;
            hit |= sc.tight(cfg.swap.cell);
            if let Some(v) = self.visit(&g, sc, value) {
                (value, best_at) = (v, Some(t));
            }
            if self.ctx.stop.load(Ordering::Relaxed) {
                break;
            }
        }
        self.hits += usize::from(hit);
        self.cur.len = best_at.map_or(0, |t| t + 1);
        self.cur.value = value;
        value
    }

    /// The value of a state if it beats `value`: excluded classes give None, band and tight
    /// classes are looked up (and on first sight reported and star-polished).
    fn visit(&mut self, g: &Hypergraph, sc: Score, value: f64) -> Option<f64> {
        let cfg = self.ctx.cfg;
        let tight = sc.tight(cfg.swap.cell);
        let band = tight || sc.value >= cfg.band;
        if !band && sc.value <= value {
            return None;
        }
        let key = class_key(g);
        if self.ctx.tabu.contains(&key) {
            return None;
        }
        let v = if band {
            self.band_class(g, sc, key, tight)
        } else {
            sc.value
        };
        (v > value).then_some(v)
    }

    fn band_class(&mut self, g: &Hypergraph, sc: Score, key: ClassKey, tight: bool) -> f64 {
        let ctx = self.ctx;
        if let Some(&v) = ctx.shared.lock().unwrap().seen.get(&key) {
            return v;
        }
        let (graph, score, deficiency, star_moves) = if ctx.cfg.star && !tight {
            let p = star_polish(g.clone(), sc, ctx.cfg.swap.cell, ctx.cfg.limits);
            (p.graph, p.score, p.deficiency, p.moves)
        } else {
            (g.clone(), sc, None, 0)
        };
        let tight = score.tight(ctx.cfg.swap.cell);
        let mut s = ctx.shared.lock().unwrap();
        if let Some(&v) = s.seen.get(&key) {
            return v;
        }
        s.seen.insert(key, score.value);
        let r = &mut s.report;
        r.band_classes += 1;
        r.tight_classes += usize::from(tight);
        r.star_gains += usize::from(star_moves > 0);
        if let Some(d) = deficiency {
            r.min_deficiency = Some(r.min_deficiency.map_or(d, |x| x.min(d)));
        }
        let best = score.value > r.best + 1e-9;
        if best {
            r.new_best += 1;
            r.best = score.value;
            r.best_edges = graph.edges().to_vec();
        }
        let found = Found {
            worker: self.id,
            run: self.rollouts,
            secs: ctx.start.elapsed().as_secs_f64(),
            score,
            edges: graph.edges().to_vec(),
            key,
            deficiency,
            star_moves,
            tight,
            best,
        };
        drop(s);
        if let Err(e) = ctx.sink.lock().unwrap().found(&found) {
            eprintln!("nrpa: event write failed: {e}");
        }
        if tight && ctx.cfg.stop_on_tight {
            ctx.stop.store(true, Ordering::Relaxed);
        }
        score.value
    }
}

/// Run nests from the best distinct start classes until the budget, the nest cap or (with
/// stop_on_tight) a tight graph.
pub fn nrpa(
    cfg: &NrpaConfig,
    starts: &[Vec<Triple>],
    sink: &Mutex<impl IlsSink>,
) -> Result<NrpaReport, String> {
    let cell = cfg.swap.cell;
    cell.validate()?;
    if cfg.level == 0 || cfg.iters == 0 || cfg.threads == 0 || cfg.elite == 0 {
        return Err("level, iters, threads and elite must be positive".into());
    }
    if cfg.swap.steps == 0 || !(cfg.alpha.is_finite() && cfg.alpha >= 0.) {
        return Err("length must be positive, alpha finite and >= 0".into());
    }
    let (elite, tabu) = distinct_best(cell, starts, cfg.elite);
    if elite.is_empty() {
        return Err(format!("no valid start graph at ({}, {})", cell.n, cell.m));
    }
    let start_best = elite[0].0;
    let shared = Mutex::new(Shared {
        seen: HashMap::new(),
        report: NrpaReport {
            start_best,
            best: f64::NEG_INFINITY,
            ..Default::default()
        },
        trace: vec![(0., 0); cfg.iters],
    });
    let stop = AtomicBool::new(false);
    let start = Instant::now();
    let ctx = Ctx {
        cfg,
        tabu: &tabu,
        shared: &shared,
        sink,
        stop: &stop,
        start,
    };
    let nests = Mutex::new(0usize);
    std::thread::scope(|s| {
        for id in 0..cfg.threads {
            let (ctx, elite, nests) = (&ctx, &elite, &nests);
            s.spawn(move || worker(ctx, id, elite, nests));
        }
    });
    let secs = start.elapsed().as_secs_f64();
    let mut s = shared.into_inner().unwrap();
    let r = &mut s.report;
    r.secs = secs;
    let mean = |xs: &[(f64, usize)]| {
        let (v, c) = xs.iter().fold((0., 0), |a, x| (a.0 + x.0, a.1 + x.1));
        if c == 0 {
            f64::NAN
        } else {
            v / c as f64
        }
    };
    let k = cfg.iters.min(10);
    r.level1_first10 = mean(&s.trace[..k]);
    r.level1_last10 = mean(&s.trace[cfg.iters - k..]);
    let bin = cfg.iters.div_ceil(10);
    r.level1_curve = s.trace.chunks(bin).map(mean).collect();
    Ok(s.report)
}

fn worker<S: IlsSink>(ctx: &Ctx<S>, id: usize, elite: &[(f64, Vec<Triple>)], nests: &Mutex<usize>) {
    let cfg = ctx.cfg;
    let seed = cfg
        .seed
        .wrapping_add((id as u64).wrapping_mul(0x9e3779b97f4a7c15));
    let mut feat = vec![0.; FEATURES];
    let mut w = Walker {
        ctx,
        id,
        g0: Hypergraph::empty(cfg.swap.cell.n),
        s0: Hypergraph::empty(cfg.swap.cell.n).score(),
        table: SwapTable::default(),
        rng: SmallRng::seed_from_u64(seed),
        weights: Vec::new(),
        share: [0.; N],
        cur: Seq::default(),
        bests: vec![Seq::default(); cfg.level + 1],
        trace: vec![(0., 0); cfg.iters],
        rollouts: 0,
        hits: 0,
        level1_calls: 0,
    };
    while !ctx.done() {
        let k = {
            let mut n = nests.lock().unwrap();
            if cfg.nests.is_some_and(|cap| *n >= cap) {
                break;
            }
            *n += 1;
            *n - 1
        };
        // rotate the start: nest k of all workers takes elite member k mod |elite|
        let edges = &elite[k % elite.len()].1;
        w.g0 = Hypergraph::from_edges(cfg.swap.cell.n, edges).expect("elite graphs are valid");
        w.s0 = w.g0.score();
        let mut pol = Policy {
            w: vec![0.; N * N * N],
            feat: std::mem::take(&mut feat),
        };
        w.nest(cfg.level, &mut pol);
        feat = pol.feat;
        ctx.shared.lock().unwrap().report.nests += 1;
    }
    let mut s = ctx.shared.lock().unwrap();
    s.report.rollouts += w.rollouts;
    s.report.hits += w.hits;
    s.report.level1_calls += w.level1_calls;
    for (t, x) in s.trace.iter_mut().zip(&w.trace) {
        t.0 += x.0;
        t.1 += x.1;
    }
}

/// The tight tau of the cell minus `BAND_BELOW_TIGHT`.
pub fn default_band(cell: crate::domain::hypergraph::Cell) -> f64 {
    target_tau(cell) as f64 - BAND_BELOW_TIGHT
}

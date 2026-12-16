//! Large neighbourhood search (remove a random edge, add one drawn from a Proposal),
//! followed by best-improvement descent.
use super::proposal::Proposal;
use crate::domain::{
    cover::Covers,
    hypergraph::{mask, Cell, Hypergraph, Triple},
    score::Score,
};
use rand::Rng;

#[derive(Clone, Debug)]
pub struct Config {
    pub cell: Cell,
    pub steps: usize,
    pub cands: usize,
    pub cond: f32,
}
impl Config {
    pub fn validate(&self) -> Result<(), String> {
        if self.cell.validate().is_err() || self.cands == 0 || !self.cond.is_finite() {
            return Err("invalid cell, candidates or condition".into());
        }
        Ok(())
    }
}
/// A graph of a chain with its score: the best of a restart, or its first tight one.
#[derive(Clone)]
pub struct Restart {
    pub score: Score,
    pub edges: Vec<Triple>,
}
impl Restart {
    pub(crate) fn new(g: &Hypergraph, score: Score) -> Self {
        Self {
            score,
            edges: g.edges().to_vec(),
        }
    }
}
/// What one Chain run returns.
pub struct Outcome {
    pub best: Restart,
    pub hit: Option<Restart>,
    pub steps: usize,
}

struct Sampler {
    ids: Vec<usize>,
    weights: Vec<f64>,
}
impl Sampler {
    fn new(cap: usize) -> Self {
        Self {
            ids: Vec::with_capacity(cap),
            weights: Vec::with_capacity(cap),
        }
    }
    fn prepare(&mut self, logits: &[f32], choices: &[Triple], cover: u32) {
        self.ids.clear();
        self.weights.clear();
        let max = logits.iter().copied().fold(f32::NEG_INFINITY, f32::max);
        let mut restricted = false;
        for (i, (&l, &e)) in logits.iter().zip(choices).enumerate() {
            if l == -1e9 {
                continue;
            }
            let w = (l - max).exp() as f64;
            if w > 0. {
                self.ids.push(i);
                self.weights.push(w);
                restricted |= mask(e) & cover == 0;
            }
        }
        if cover != 0 && restricted {
            for j in (0..self.ids.len()).rev() {
                if mask(choices[self.ids[j]]) & cover != 0 {
                    self.ids.swap_remove(j);
                    self.weights.swap_remove(j);
                }
            }
        }
    }
    fn draw(&mut self, rng: &mut impl Rng) -> Option<usize> {
        if self.ids.is_empty() {
            return None;
        }
        // Successive conditional softmax draws are multinomial without replacement.
        let sum: f64 = self.weights.iter().sum();
        let mut pivot = rng.gen::<f64>() * sum;
        let j = self
            .weights
            .iter()
            .position(|&w| {
                pivot -= w;
                pivot < 0.
            })
            .unwrap_or(self.ids.len() - 1);
        self.weights.swap_remove(j);
        Some(self.ids.swap_remove(j))
    }
}

pub fn anneal(
    mut g: Hypergraph,
    cfg: &Config,
    choices: &[Triple],
    model: &mut dyn Proposal,
    rng: &mut impl Rng,
    stop_on_tight: bool,
    cancelled: impl Fn() -> bool,
) -> Option<Outcome> {
    let mut cur = g.score();
    let mut best = Restart::new(&g, cur);
    let mut hit = cur.tight(cfg.cell).then(|| best.clone());
    let mut logits = vec![0.; choices.len()];
    let mut sampler = Sampler::new(choices.len());
    let mut steps = 0;
    for s in 0..cfg.steps {
        if hit.is_some() && stop_on_tight {
            break;
        }
        if cancelled() {
            return None;
        }
        steps += 1;
        let pos = rng.gen_range(0..g.edges.len());
        let old = g.remove(pos);
        let mut covers = g.cover_search();
        let tau = covers.tau();
        let cover = if rng.gen_bool(0.7) && !g.edges.is_empty() {
            covers.find(tau, rng.gen_range(0..g.edges.len())).unwrap()
        } else {
            0
        };
        model.logits(&g, cfg.cell.m, cfg.cond, choices, &mut logits);
        sampler.prepare(&logits, choices, cover);
        let mut chosen: Option<(Score, Triple)> = None;
        let mut valid = 0;
        for _ in 0..8.max(cfg.cands.saturating_mul(2)).min(sampler.ids.len()) {
            let e = choices[sampler.draw(rng).unwrap()];
            if !g.can_add(e) {
                continue;
            }
            let score = trial(&mut g, &mut covers, tau, e);
            if chosen.is_none_or(|(prev, t)| (score.value, e) > (prev.value, t)) {
                chosen = Some((score, e))
            }
            valid += 1;
            if valid == cfg.cands {
                break;
            }
        }
        if chosen.is_none() {
            chosen = g
                .random_edge(rng, choices)
                .map(|e| (trial(&mut g, &mut covers, tau, e), e));
        }
        if let Some((new, e)) = chosen {
            let temp = 0.08 * (1. - s as f64 / cfg.steps as f64) + 1e-4;
            if new.value >= cur.value || rng.gen::<f64>() < ((new.value - cur.value) / temp).exp() {
                g.insert(g.edges.len(), e);
                cur = new;
                if cur.value > best.score.value {
                    best = Restart::new(&g, cur)
                }
                if hit.is_none() && cur.tight(cfg.cell) {
                    hit = Some(Restart::new(&g, cur))
                }
                continue;
            }
        }
        g.insert(pos, old);
    }
    Some(Outcome { best, hit, steps })
}
fn trial(g: &mut Hypergraph, covers: &mut Covers, tau: usize, e: Triple) -> Score {
    let i = g.edges.len();
    g.insert(i, e);
    covers.push(mask(e));
    let score = g.evaluate(covers, tau);
    covers.pop(e);
    g.remove(i);
    score
}

/// Exhaustive best-improvement single swap, with the original implementation's enumeration and ties.
pub fn descend(mut g: Hypergraph, choices: &[Triple]) -> Restart {
    let mut current = g.score();
    loop {
        let mut best = current;
        let mut change = None;
        for i in 0..g.edges.len() {
            let old = g.remove(i);
            let mut covers = g.cover_search();
            let tau = covers.tau();
            for &e in choices {
                if old == e || !g.can_add(e) {
                    continue;
                }
                let new = trial(&mut g, &mut covers, tau, e);
                if new.value > best.value {
                    best = new;
                    change = Some((i, e));
                }
            }
            g.insert(i, old);
        }
        if best.value <= current.value + 1e-9 {
            break;
        }
        let (i, e) = change.unwrap();
        g.remove(i);
        g.insert(g.edges.len(), e);
        current = best;
    }
    Restart::new(&g, current)
}

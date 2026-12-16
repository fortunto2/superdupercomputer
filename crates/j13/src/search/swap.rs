//! Exact heat bath over the whole single-edge swap neighbourhood.
use super::anneal::{Outcome, Restart};
use crate::domain::{
    cover::{CoverStats, CAP},
    hypergraph::{mask, Cell, Hypergraph, Triple, N},
    score::Score,
};
use rand::Rng;

/// Remove the edge at position `out`, add the triple `inn`.
#[derive(Copy, Clone, Debug)]
pub struct Swap {
    /// position of the removed edge
    pub out: u8,
    inn: [u8; 3],
    /// score class: covers left, and in the top bit whether tau(E - e_i) is tau - 1
    key: u32,
}
const DROP: u32 = 1 << 31;
impl Swap {
    pub fn inn(&self) -> Triple {
        self.inn.map(usize::from)
    }
    /// minimum covers of E - e_i (of the at most `ecap` enumerated) that survive adding the triple
    pub fn left(&self) -> u32 {
        self.key & !DROP
    }
}
#[derive(Copy, Clone, Debug)]
pub struct Row {
    /// tau(E - e_i)
    pub tau: usize,
    /// minimum covers of E - e_i enumerated (== ecap: a DFS-ordered sample)
    pub count: u32,
}

/// Scratch of one chain: the scores of every legal swap of the current graph.
#[derive(Default)]
pub struct SwapTable {
    /// minimum covers of the whole graph
    base: CoverStats,
    /// per triple (a*N + b)*N + c: covers of `base` it misses
    base_miss: Vec<u32>,
    /// the further minimum covers of E - e_i, or all of them on the capped path
    extra: CoverStats,
    pub rows: Vec<Row>,
    pub swaps: Vec<Swap>,
    ecap: u32,
    /// tau of the graph the table was filled for
    tau: usize,
    /// log1p(left) / log1p(CAP) for left <= ecap
    penalty: Vec<f64>,
    /// The swaps take few distinct scores (tau or tau - 1, covers left), so sampling works on
    /// score classes: `classes` lists the keys present, `members[drop][left]` how many swaps
    /// are still undrawn, `weights` (parallel to `classes`) exp((score - best) / temp).
    classes: Vec<u32>,
    members: [Vec<u32>; 2],
    weights: Vec<f64>,
    drawn: Vec<usize>,
}
impl SwapTable {
    /// `tau` is tau(g). Leaves g as it was.
    ///
    /// A cover of E - e_i that meets e_i covers E, so the minimum covers of E - e_i are the
    /// minimum covers of E (if tau stays) plus the ones disjoint from e_i. The first set is
    /// enumerated once per step, the second per removed edge with three vertices deleted, which
    /// also settles tau(E - e_i). When a pass reaches `ecap` the count is a sample that depends
    /// on the enumeration order, and the edge is redone in the order of the C implementation.
    pub fn fill(&mut self, g: &mut Hypergraph, tau: usize, ecap: u32) {
        if self.ecap != ecap || self.penalty.is_empty() {
            self.ecap = ecap;
            let scale = (CAP as f64).ln_1p();
            self.penalty = (0..=ecap)
                .map(|left| (left as f64).ln_1p() / scale)
                .collect();
            self.base_miss = vec![0; N * N * N];
            self.members = [vec![0; ecap as usize + 1], vec![0; ecap as usize + 1]];
            self.classes.clear();
        }
        for key in self.classes.drain(..) {
            self.members[(key >> 31) as usize][(key & !DROP) as usize] = 0;
        }
        self.tau = tau;
        self.rows.clear();
        self.swaps.clear();
        self.drawn.clear();
        let (base, extra, swaps) = (&mut self.base, &mut self.extra, &mut self.swaps);
        let (classes, members) = (&mut self.classes, &mut self.members);
        base.collect(&g.cover_search(), tau, ecap);
        let shared = base.count < ecap;
        if shared {
            for a in 0..g.n {
                for b in a + 1..g.n {
                    for c in b + 1..g.n {
                        self.base_miss[(a * N + b) * N + c] = base.miss([a, b, c]);
                    }
                }
            }
        }
        let base_miss = &self.base_miss;
        for i in 0..g.edges.len() {
            let old = g.remove(i);
            let covers = g.cover_search();
            let mut exact = None;
            if shared {
                // Most removals lower tau (the edge is critical), so look for covers of size
                // tau - 1 first: a much smaller tree than the one for size tau.
                extra.clear(ecap);
                let mut pass = |k| {
                    covers
                        .visit_min_avoiding(k, ecap, mask(old), &mut |pick| extra.push(pick))
                        .1
                };
                let mut visited = if tau > 0 { pass(tau - 1) } else { 0 };
                let t = if visited > 0 { tau - 1 } else { tau };
                if visited == 0 {
                    visited = pass(tau);
                }
                let kept = if t == tau { base.count } else { 0 };
                if visited < ecap && kept + extra.count < ecap {
                    exact = Some((t, kept));
                }
            }
            let (t, kept) = exact.unwrap_or_else(|| {
                // removing one edge lowers tau by at most one
                let t = tau - usize::from(tau > 0 && covers.find(tau - 1, 0).is_some());
                extra.collect(&covers, t, ecap);
                (t, 0)
            });
            let count = kept + extra.count;
            self.rows.push(Row { tau: t, count });
            g.legal_triples(|add| {
                if add != old {
                    let [a, b, c] = add;
                    let lost = if kept > 0 {
                        base_miss[(a * N + b) * N + c]
                    } else {
                        0
                    };
                    let left = count - lost - extra.miss(add);
                    let key = left | if t < tau { DROP } else { 0 };
                    let class = &mut members[usize::from(t < tau)][left as usize];
                    if *class == 0 {
                        classes.push(key);
                    }
                    *class += 1;
                    swaps.push(Swap {
                        out: i as u8,
                        inn: add.map(|v| v as u8),
                        key,
                    });
                }
            });
            g.insert(i, old);
        }
    }
    /// Minimum covers of the whole graph seen by the last fill (== ecap: capped).
    pub fn base_count(&self) -> u32 {
        self.base.count
    }
    /// The minimum covers of the whole graph of the last fill (at most ecap).
    pub fn base(&self) -> &CoverStats {
        &self.base
    }
    /// The table score: tau(E - e_i) - log1p(covers left) / log1p(CAP). F7, components and the
    /// cover count after a tau increase are not in it (as in C swap scores).
    pub fn score(&self, c: &Swap) -> f64 {
        self.class_score(c.key)
    }
    fn class_score(&self, key: u32) -> f64 {
        (self.tau - (key >> 31) as usize) as f64 - self.penalty[(key & !DROP) as usize]
    }
    /// Apply candidate j if it is F7-free and return the true score and the removed
    /// edge; the new triple is appended. None leaves g untouched.
    pub fn apply(&self, g: &mut Hypergraph, j: usize) -> Option<(Score, Triple)> {
        let c = self.swaps[j];
        let row = self.rows[c.out as usize];
        let old = g.remove(c.out as usize);
        if !g.can_add(c.inn()) {
            g.insert(c.out as usize, old);
            return None;
        }
        g.insert(g.edges.len(), c.inn());
        let score = if row.count < self.ecap && c.left() > 0 {
            // the pass was complete, so `left` is the exact count at the same tau
            let (components, used) = g.components();
            Score {
                tau: row.tau,
                count: c.left(),
                components,
                used,
                value: self.score(&c) - (components as f64 - 1.0),
            }
        } else {
            g.evaluate(&g.cover_search(), row.tau)
        };
        Some((score, old))
    }
    pub fn undo(g: &mut Hypergraph, i: usize, old: Triple) {
        g.remove(g.edges.len() - 1);
        g.insert(i, old);
    }
    /// Class weights exp((score - best score) / temp) for the draws of this step.
    pub fn weigh(&mut self, temp: f64) {
        let top = self
            .classes
            .iter()
            .map(|&k| self.class_score(k))
            .fold(f64::NEG_INFINITY, f64::max);
        self.weights.clear();
        for &key in &self.classes {
            self.weights
                .push(((self.class_score(key) - top) / temp).exp());
        }
    }
    /// Next swap of a draw without replacement from exp(score / temp): the Gumbel top-k order
    /// of the original swap annealer. When every remaining weight underflows, the best remaining score.
    pub fn draw(&mut self, rng: &mut impl Rng) -> Option<usize> {
        let left = |key: u32| self.members[(key >> 31) as usize][(key & !DROP) as usize];
        let mass = |(&key, &w): (&u32, &f64)| left(key) as f64 * w;
        let sum: f64 = self.classes.iter().zip(&self.weights).map(mass).sum();
        let mut pick = None;
        if sum > 0. {
            let mut pivot = rng.gen::<f64>() * sum;
            for (&key, &w) in self.classes.iter().zip(&self.weights) {
                if mass((&key, &w)) > 0. {
                    pick = Some(key);
                    pivot -= mass((&key, &w));
                    if pivot < 0. {
                        break;
                    }
                }
            }
        } else {
            let open = self.classes.iter().filter(|&&k| left(k) > 0);
            pick = open
                .copied()
                .max_by(|&x, &y| self.class_score(x).total_cmp(&self.class_score(y)));
        }
        let key = pick?;
        let class = &mut self.members[(key >> 31) as usize][(key & !DROP) as usize];
        let mut nth = rng.gen_range(0..*class);
        *class -= 1;
        for (j, c) in self.swaps.iter().enumerate() {
            if c.key == key && !self.drawn.contains(&j) {
                if nth == 0 {
                    self.drawn.push(j);
                    return Some(j);
                }
                nth -= 1;
            }
        }
        unreachable!("class count and members disagree")
    }
}

#[derive(Clone, Debug)]
pub struct SwapConfig {
    pub cell: Cell,
    pub steps: usize,
    /// start temperature, linear to 1e-4
    pub temp: f64,
    /// minimum covers enumerated per removed edge
    pub ecap: u32,
}

/// The original swap annealer: each step scores every legal swap, takes up to 8 draws from
/// exp(score / T) and keeps the first that is F7-free and passes the Metropolis test on its
/// true score.
pub fn anneal_swap(
    mut g: Hypergraph,
    cfg: &SwapConfig,
    table: &mut SwapTable,
    rng: &mut impl Rng,
    stop_on_tight: bool,
    cancelled: impl Fn() -> bool,
) -> Option<Outcome> {
    let mut cur = g.score();
    let mut best = Restart::new(&g, cur);
    let mut hit = cur.tight(cfg.cell).then(|| best.clone());
    let mut steps = 0;
    for s in 0..cfg.steps {
        if hit.is_some() && stop_on_tight {
            break;
        }
        if cancelled() {
            return None;
        }
        steps += 1;
        let temp = cfg.temp * (1. - s as f64 / cfg.steps as f64) + 1e-4;
        table.fill(&mut g, cur.tau, cfg.ecap);
        table.weigh(temp);
        for _ in 0..8 {
            let Some(j) = table.draw(rng) else { break };
            let Some((new, old)) = table.apply(&mut g, j) else {
                continue;
            };
            if new.value >= cur.value || rng.gen::<f64>() < ((new.value - cur.value) / temp).exp() {
                cur = new;
                if cur.value > best.score.value {
                    best = Restart::new(&g, cur)
                }
                if hit.is_none() && cur.tight(cfg.cell) {
                    hit = Some(Restart::new(&g, cur))
                }
                break;
            }
            SwapTable::undo(&mut g, table.swaps[j].out as usize, old);
        }
    }
    Some(Outcome { best, hit, steps })
}

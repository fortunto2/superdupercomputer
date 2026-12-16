//! Proposal: a distribution over legal triples for the lns anneal. Uniform, Heat (exact cover
//! gain), Cram (table), EqNet / PairNet (neural.rs). Each chain owns its scratch space.
use super::neural::{EqNet, PairNet};
use crate::domain::{
    cover::{CoverStats, CAP},
    hypergraph::{Hypergraph, Triple, N},
};

pub trait Proposal: Send {
    /// Write one logit per sorted triple, with -1e9 for the degree/linearity/padding mask.
    /// The sampler applies the cover restriction and exact F7 test separately.
    fn logits(&mut self, g: &Hypergraph, m: usize, cond: f32, choices: &[Triple], out: &mut [f32]);
}
#[derive(Clone, Default)]
pub struct Uniform;
impl Proposal for Uniform {
    fn logits(&mut self, g: &Hypergraph, _: usize, _: f32, choices: &[Triple], out: &mut [f32]) {
        for (&e, y) in choices.iter().zip(out) {
            *y = if g.masked_in(e) { 0.0 } else { -1e9 };
        }
    }
}
/// No learning: exp(exact one-step cover gain / temp).
pub struct Heat {
    temp: f32,
    stats: CoverStats,
}
impl Heat {
    /// Maximum number of covers counted.
    pub const CAP: u32 = 4096;
    pub fn new(temp: f32) -> Self {
        Self {
            temp,
            stats: Default::default(),
        }
    }
}
impl Clone for Heat {
    fn clone(&self) -> Self {
        Self::new(self.temp)
    }
}
impl Proposal for Heat {
    fn logits(&mut self, g: &Hypergraph, _: usize, _: f32, choices: &[Triple], out: &mut [f32]) {
        gains(g, &mut self.stats, Self::CAP, choices, out);
        for y in out.iter_mut().filter(|y| **y != -1e9) {
            *y /= self.temp;
        }
    }
}
#[derive(Clone)]
pub struct Cram {
    table: Box<[f32; 1024]>,
}
impl Cram {
    pub(crate) fn new(values: Vec<f32>, beta: f32) -> Result<Self, String> {
        let mut table: Box<[f32; 1024]> = values
            .into_boxed_slice()
            .try_into()
            .map_err(|_| "expected 1024 CRAM entries")?;
        for w in table.iter_mut() {
            *w *= beta;
            if !w.is_finite() {
                return Err("invalid scaled CRAM weight".into());
            }
        }
        Ok(Self { table })
    }
}
impl Proposal for Cram {
    fn logits(&mut self, g: &Hypergraph, _: usize, _: f32, choices: &[Triple], out: &mut [f32]) {
        let features = Pairs::of(g);
        let mut pairs = [[0; N]; N];
        for (a, row) in pairs.iter_mut().take(g.n).enumerate() {
            for (b, x) in row.iter_mut().enumerate().take(g.n).skip(a + 1) {
                *x = features.class(g, a, b)
            }
        }
        for (&e, y) in choices.iter().zip(out) {
            if !g.masked_in(e) {
                *y = -1e9;
                continue;
            }
            let [a, b, c] = e;
            let mut d = e.map(|v| g.degree[v] as usize);
            d.sort_unstable();
            *y = self.table
                [(16 * d[0] + 4 * d[1] + d[2]) * 16 + pairs[a][b] + pairs[a][c] + pairs[b][c]];
        }
    }
}

/// Every proposal behind one type; `Model::load` (io::weights) reads a checkpoint.
#[derive(Clone)]
pub enum Model {
    Uniform(Uniform),
    Heat(Heat),
    Cram(Cram),
    Eq(Box<EqNet>),
    Pair(Box<PairNet>),
}
impl Model {
    pub fn proposal(&mut self) -> &mut dyn Proposal {
        match self {
            Self::Uniform(p) => p,
            Self::Heat(p) => p,
            Self::Cram(p) => p,
            Self::Eq(p) => p.as_mut(),
            Self::Pair(p) => p.as_mut(),
        }
    }
    pub fn kind(&self) -> &'static str {
        match self {
            Self::Uniform(_) => "uniform",
            Self::Heat(_) => "heat",
            Self::Cram(_) => "cram",
            Self::Eq(_) => "eq",
            Self::Pair(_) => "pair",
        }
    }
}

/// Pair features of the model proposals. `common[a]` has bit b (a != b) when a and b have a
/// common neighbour: the off-diagonal support of A^2.
pub(crate) struct Pairs {
    common: [u32; N],
}
impl Pairs {
    pub(crate) fn of(g: &Hypergraph) -> Self {
        let mut common = [0; N];
        for (v, row) in common.iter_mut().enumerate().take(g.n) {
            for j in 0..g.n {
                if j != v && g.adj[v] & g.adj[j] != 0 {
                    *row |= 1 << j;
                }
            }
        }
        Self { common }
    }
    /// CRAM pair class.
    pub(crate) fn class(&self, g: &Hypergraph, a: usize, b: usize) -> usize {
        (((self.common[a] >> b) & 1) * 4 + u32::from(self.common[a] & g.adj[b] != 0)) as usize
    }
    /// Four input channels compressed to a small set of possible pair embeddings.
    pub(crate) fn code(&self, g: &Hypergraph, a: usize, b: usize) -> usize {
        if a == b {
            return 16;
        }
        let adj = (g.adj[a] >> b) & 1;
        let common = (g.adj[a] & g.adj[b]).count_ones().min(3);
        let walk = adj != 0 || self.common[a] & g.adj[b] != 0;
        (adj * 8 + common * 2 + u32::from(walk)) as usize
    }
}

/// The `heat` proposal's logit numerator: the score gain of adding a
/// triple, [log1p(C) - log1p(C - miss)] / log1p(CAP), from one pass capped at `cap` covers.
pub fn gains(
    g: &Hypergraph,
    stats: &mut CoverStats,
    cap: u32,
    choices: &[Triple],
    out: &mut [f32],
) {
    let covers = g.cover_search();
    if covers.is_empty() {
        for (&e, y) in choices.iter().zip(out) {
            *y = if g.masked_in(e) { 0. } else { -1e9 };
        }
        return;
    }
    stats.collect(&covers, covers.tau(), cap);
    let c = stats.count as f32;
    for (&e, y) in choices.iter().zip(out) {
        *y = if g.masked_in(e) {
            (c.ln_1p() - (c - stats.miss(e) as f32).ln_1p()) / (CAP as f64).ln_1p() as f32
        } else {
            -1e9
        };
    }
}

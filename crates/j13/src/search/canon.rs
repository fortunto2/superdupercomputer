//! Class key without nauty (the ILS tabu): colour refinement on the vertex-edge incidence graph,
//! then depth-1 individualisation (each used vertex in turn gets its own colour, refine, hash the
//! stable colouring); the key is the sorted multiset of those hashes as 128 bits, with tau, the
//! minimum-cover count and the degree counts. Isomorphic graphs get equal keys; the converse is
//! measured against pynauty canonical labelling on pooled dumps, not assumed.
use crate::domain::hypergraph::{Hypergraph, N};
use std::fmt;

#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct ClassKey {
    pub hash: u128,
    pub tau: u8,
    /// minimum covers, capped at CAP
    pub covers: u32,
    /// used vertices of degree 1, 2, 3, 4
    pub degrees: [u8; 4],
}
impl fmt::Display for ClassKey {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        let [a, b, c, d] = self.degrees;
        write!(
            f,
            "{:032x}-{}-{}-{a}.{b}.{c}.{d}",
            self.hash, self.tau, self.covers
        )
    }
}

fn mix(mut x: u64) -> u64 {
    // splitmix64 finaliser
    x = (x ^ (x >> 30)).wrapping_mul(0xbf58476d1ce4e5b9);
    x = (x ^ (x >> 27)).wrapping_mul(0x94d049bb133111eb);
    x ^ (x >> 31)
}
fn fold(seed: u64, items: &[u64]) -> u64 {
    items
        .iter()
        .fold(mix(seed), |h, &x| mix(h.rotate_left(5) ^ x))
}

/// Colours of the incidence graph: vertices 0..n, then edges.
struct Refiner<'a> {
    g: &'a Hypergraph,
    /// edges through each vertex
    incident: Vec<Vec<usize>>,
    used: Vec<usize>,
}
impl Refiner<'_> {
    fn distinct(&self, c: &[u64]) -> usize {
        let mut v: Vec<u64> = self.used.iter().map(|&u| c[u]).collect();
        v.extend(&c[self.g.n()..]);
        v.sort_unstable();
        v.dedup();
        v.len()
    }
    /// Refine to the stable partition. Colours are hashes of their history, so the same in
    /// isomorphic graphs; the round count (partition stops growing) is invariant too.
    fn refine(&self, c: &mut Vec<u64>) {
        let n = self.g.n();
        let mut classes = self.distinct(c);
        let mut next = c.clone();
        let mut buf = Vec::with_capacity(8);
        loop {
            for &u in &self.used {
                buf.clear();
                buf.extend(self.incident[u].iter().map(|&i| c[n + i]));
                buf.sort_unstable();
                next[u] = fold(c[u], &buf);
            }
            for (i, e) in self.g.edges().iter().enumerate() {
                buf.clear();
                buf.extend(e.iter().map(|&u| c[u]));
                buf.sort_unstable();
                next[n + i] = fold(c[n + i], &buf);
            }
            std::mem::swap(c, &mut next);
            let now = self.distinct(c);
            if now == classes {
                return;
            }
            classes = now;
        }
    }
    fn digest(&self, c: &[u64]) -> u64 {
        let mut v: Vec<u64> = self.used.iter().map(|&u| c[u]).collect();
        v.extend(&c[self.g.n()..]);
        v.sort_unstable();
        fold(7, &v)
    }
}

/// The class key of g. Isolated vertices are ignored, as in pynauty canonical labelling.
pub fn class_key(g: &Hypergraph) -> ClassKey {
    let n = g.n();
    let mut incident = vec![Vec::new(); n];
    for (i, e) in g.edges().iter().enumerate() {
        for &u in e {
            incident[u].push(i);
        }
    }
    let used: Vec<usize> = (0..n).filter(|&u| !incident[u].is_empty()).collect();
    let r = Refiner { g, incident, used };
    let mut base = vec![1u64; n + g.edges().len()];
    base[n..].fill(2);
    r.refine(&mut base);
    let mut hashes: Vec<u64> = r
        .used
        .iter()
        .map(|&u| {
            let mut c = base.clone();
            c[u] = mix(c[u] ^ 0x5eed);
            r.refine(&mut c);
            r.digest(&c)
        })
        .collect();
    hashes.sort_unstable();
    let hash = (u128::from(fold(11, &hashes)) << 64) | u128::from(fold(13, &hashes));
    let score = g.score();
    let mut degrees = [0u8; 4];
    for &u in &r.used {
        degrees[usize::from(g.degree[u]) - 1] += 1;
    }
    debug_assert!(n <= N);
    ClassKey {
        hash,
        tau: score.tau as u8,
        covers: score.count,
        degrees,
    }
}

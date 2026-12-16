//! Hypergraph: a linear 3-graph on at most N vertex slots, max degree 4 (DESIGN.md glossary).
use rand::Rng;

/// Vertex slots of the checkpoints; vertex masks are u32.
pub const N: usize = 26;
/// 0..n-1. usize allows direct indexing in hot loops.
pub type Vertex = usize;
/// A 3-set of vertices, ascending: a candidate edge.
pub type Triple = [Vertex; 3];
/// Largest vertex degree of a J13 graph.
pub const DMAX: u8 = 4;

/// The (n, m) target size of a search.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub struct Cell {
    pub n: usize,
    pub m: usize,
}
impl Cell {
    pub fn validate(self) -> Result<(), String> {
        let Cell { n, m } = self;
        if !(3..=N).contains(&n) || m == 0 || m > n * (n - 1) / 6 || m > 4 * n / 3 {
            return Err("invalid cell".into());
        }
        Ok(())
    }
}

/// Every triple of 0..n in lexicographic order.
pub fn triples(n: usize) -> Vec<Triple> {
    (0..n)
        .flat_map(|a| (a + 1..n).flat_map(move |b| (b + 1..n).map(move |c| [a, b, c])))
        .collect()
}
pub fn mask([a, b, c]: Triple) -> u32 {
    (1 << a) | (1 << b) | (1 << c)
}

/// Is there an F7 (five pairwise-linear edges on seven vertices, degrees 3,2,2,2,2,2,2) that uses
/// `added`, the other four taken from `others`? The graph is assumed linear.
pub fn f7_with(others: &[u32], added: u32) -> bool {
    // Five edges cover seven vertices with multiplicities 3,2,2,2,2,2,2 exactly when every one of
    // seven vertices is seen at least twice. Track vertices seen at least twice.
    fn search(edges: &[u32], left: usize, used: u32, twice: u32) -> bool {
        if left == 0 {
            return used.count_ones() == 7 && used == twice;
        }
        for (i, &e) in edges
            .iter()
            .enumerate()
            .take(edges.len().saturating_add(1).saturating_sub(left))
        {
            let next = used | e;
            if next.count_ones() <= 7 && search(&edges[i + 1..], left - 1, next, twice | (used & e))
            {
                return true;
            }
        }
        false
    }
    search(others, 4, added, 0)
}

#[derive(Clone)]
pub struct Hypergraph {
    pub(crate) n: usize,
    pub(crate) edges: Vec<Triple>,
    masks: Vec<u32>,
    pub(crate) degree: [u8; N],
    pub(crate) adj: [u32; N],
}
impl Hypergraph {
    pub fn empty(n: usize) -> Self {
        assert!((3..=N).contains(&n));
        Self {
            n,
            edges: Vec::with_capacity(36),
            masks: Vec::with_capacity(36),
            degree: [0; N],
            adj: [0; N],
        }
    }
    /// The invariant checked: vertices below n, three distinct per edge, degree <= 4, every two
    /// edges share at most one vertex. F7 is not checked. Each triple is sorted; edge order kept.
    pub fn from_edges(n: usize, edges: &[Triple]) -> Result<Self, String> {
        if !(3..=N).contains(&n) {
            return Err(format!("n = {n} outside 3..={N}"));
        }
        if edges.len() > 64 {
            return Err("more than 64 edges".into());
        }
        let mut g = Self::empty(n);
        for &e in edges {
            let mut t = e;
            t.sort_unstable();
            let [a, b, c] = t;
            if c >= n || a == b || b == c {
                return Err(format!("edge {e:?} is not a triple of 0..{n}"));
            }
            if t.iter().any(|&v| g.degree[v] >= DMAX) {
                return Err(format!("edge {e:?} raises a degree above {DMAX}"));
            }
            if g.adj[a] & ((1 << b) | (1 << c)) != 0 || g.adj[b] & (1 << c) != 0 {
                return Err(format!("edge {e:?} breaks linearity"));
            }
            g.insert(g.edges.len(), t);
        }
        Ok(g)
    }
    pub fn edges(&self) -> &[Triple] {
        &self.edges
    }
    pub fn n(&self) -> usize {
        self.n
    }
    pub fn masks(&self) -> &[u32] {
        &self.masks
    }
    /// Addable by degree and linearity (no F7 test).
    pub fn masked_in(&self, [a, b, c]: Triple) -> bool {
        c < self.n
            && a < b
            && b < c
            && self.degree[a] < DMAX
            && self.degree[b] < DMAX
            && self.degree[c] < DMAX
            && self.adj[a] & ((1 << b) | (1 << c)) == 0
            && self.adj[b] & (1 << c) == 0
    }
    pub fn can_add(&self, e: Triple) -> bool {
        self.masked_in(e) && !f7_with(&self.masks, mask(e))
    }
    /// Triples addable by degree and linearity (no F7 test), in lexicographic order.
    pub fn legal_triples(&self, mut f: impl FnMut(Triple)) {
        let open = (0..self.n).fold(0u32, |s, v| s | (u32::from(self.degree[v] < DMAX) << v));
        let above = |v: usize| !((2u32 << v) - 1);
        let mut a_bits = open;
        while a_bits != 0 {
            let a = a_bits.trailing_zeros() as usize;
            a_bits &= a_bits - 1;
            let mut b_bits = open & above(a) & !self.adj[a];
            while b_bits != 0 {
                let b = b_bits.trailing_zeros() as usize;
                b_bits &= b_bits - 1;
                let mut c_bits = b_bits & !self.adj[b];
                while c_bits != 0 {
                    f([a, b, c_bits.trailing_zeros() as usize]);
                    c_bits &= c_bits - 1;
                }
            }
        }
    }
    fn toggle(&mut self, e: Triple, add: bool) {
        let bits = mask(e);
        for v in e {
            if add {
                self.degree[v] += 1
            } else {
                self.degree[v] -= 1
            }
            self.adj[v] ^= bits ^ (1 << v);
        }
    }
    pub fn try_add(&mut self, e: Triple) -> bool {
        if !self.can_add(e) {
            return false;
        }
        self.insert(self.edges.len(), e);
        true
    }
    /// Unchecked: the caller knows `e` is addable (an edge taken out before, or tested by can_add).
    pub fn insert(&mut self, i: usize, e: Triple) {
        self.toggle(e, true);
        self.edges.insert(i, e);
        self.masks.insert(i, mask(e));
    }
    pub fn remove(&mut self, i: usize) -> Triple {
        let e = self.edges.remove(i);
        self.masks.remove(i);
        self.toggle(e, false);
        e
    }
    pub fn random_edge(&self, rng: &mut impl Rng, choices: &[Triple]) -> Option<Triple> {
        (0..60)
            .map(|_| choices[rng.gen_range(0..choices.len())])
            .find(|&e| self.can_add(e))
    }
    pub fn fill(n: usize, m: usize, rng: &mut impl Rng, choices: &[Triple]) -> Option<Self> {
        let mut g = Self::empty(n);
        for _ in 0..m {
            let e = g.random_edge(rng, choices)?;
            g.insert(g.edges.len(), e);
        }
        Some(g)
    }
    /// (connected components over used vertices, used vertices)
    pub fn components(&self) -> (usize, usize) {
        let mut remaining = (0..self.n).fold(0u32, |s, v| s | (u32::from(self.degree[v] > 0) << v));
        let used = remaining.count_ones() as usize;
        let mut components = 0;
        while remaining != 0 {
            components += 1;
            let mut todo = 1u32 << remaining.trailing_zeros();
            while todo != 0 {
                let bit = todo.isolate_lowest_one();
                remaining &= !bit;
                todo = (todo ^ bit) | (self.adj[bit.trailing_zeros() as usize] & remaining);
            }
        }
        (components, used)
    }
}

/// Connected components of the edges given as vertex masks (two edges touch when they share a
/// vertex): connected components, for edge sets that need not be linear.
pub fn components_of(masks: &[u32]) -> usize {
    let mut adj = [0u32; N];
    let mut remaining = 0u32;
    for &e in masks {
        remaining |= e;
        let mut vs = e;
        while vs != 0 {
            adj[vs.trailing_zeros() as usize] |= e;
            vs &= vs - 1;
        }
    }
    let mut components = 0;
    while remaining != 0 {
        components += 1;
        let mut todo = 1u32 << remaining.trailing_zeros();
        while todo != 0 {
            let bit = todo.isolate_lowest_one();
            remaining &= !bit;
            todo = (todo ^ bit) | (adj[bit.trailing_zeros() as usize] & remaining);
        }
    }
    components
}

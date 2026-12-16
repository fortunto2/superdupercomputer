//! Star re-attachment: delete a vertex v of degree d, keep H = G - v,
//! and give v back d edges {v, a, b} on disjoint pairs so that as few minimum covers of H as
//! possible survive. v is in no minimum cover of H, so a cover S of H of size tau(H) covers G'
//! iff S meets every new pair: tau(G') = tau(H) + 1 iff no cover survives, and otherwise the
//! survivors are exactly the minimum covers of G'. A 3-edge move the swap bath cannot see.
//!
//! Exact branch and bound: take a surviving cover S; either some new pair lies inside V - S
//! (branch over those pairs, each sibling forbidding the ones before it) or none does (S is
//! accepted as a survivor and every pair inside V - S is forbidden below). Every star is in
//! exactly one branch. F7 is monotone, so a pair closing an F7 is cut where it appears.
use super::{
    cover::Covers,
    hypergraph::{components_of, f7_with, mask, Hypergraph, Triple, Vertex, DMAX},
};

/// Hard caps; past either the result is the best found, marked not exact.
#[derive(Copy, Clone, Debug)]
pub struct StarLimits {
    /// minimum covers of H enumerated
    pub covers: usize,
    /// search nodes
    pub nodes: u64,
    /// start from v's own star as the incumbent (polish); off, the search must find its own
    pub incumbent: bool,
    /// only stars that leave G' connected (a tight graph is): checked at the leaves
    pub connected: bool,
}
impl Default for StarLimits {
    fn default() -> Self {
        Self {
            covers: 1 << 16,
            nodes: 20_000_000,
            incumbent: true,
            connected: true,
        }
    }
}

/// The best F7-free star of v.
#[derive(Clone, Debug)]
pub struct StarMove {
    pub v: Vertex,
    pub tau_h: usize,
    /// minimum covers of H enumerated (all of them when `exact`)
    pub covers: usize,
    /// every minimum cover enumerated and the search finished
    pub exact: bool,
    /// minimum covers of H that meet every new pair; 0: tau(G') = tau(H) + 1
    pub survivors: u32,
    pub pairs: Vec<[Vertex; 2]>,
    /// G': the edges of H in their order, then the star
    pub edges: Vec<Triple>,
    pub nodes: u64,
}

const PAIR_WORDS: usize = 5;
type PairSet = [u64; PAIR_WORDS];
fn has_bit(s: &PairSet, i: usize) -> bool {
    s[i / 64] >> (i % 64) & 1 == 1
}
fn set_bit(s: &mut PairSet, i: usize) {
    s[i / 64] |= 1 << (i % 64)
}
fn popcount(x: &[u64]) -> u32 {
    x.iter().map(|w| w.count_ones()).sum()
}

struct Search<'a> {
    v: Vertex,
    d: usize,
    pairs: Vec<[Vertex; 2]>,
    /// vertex mask of each pair
    pmask: Vec<u32>,
    sets: &'a [u32],
    /// per vertex, the covers that contain it
    has: Vec<u64>,
    words: usize,
    /// edges of H and the star so far, for the F7 test
    others: Vec<u32>,
    chosen: Vec<usize>,
    best: u32,
    best_pairs: Vec<usize>,
    nodes: u64,
    node_cap: u64,
    aborted: bool,
    connected: bool,
}

impl Search<'_> {
    fn edge(&self, p: usize) -> u32 {
        self.pmask[p] | (1 << self.v)
    }
    fn f7_free(&self, p: usize) -> bool {
        !f7_with(&self.others, self.edge(p))
    }
    /// alive covers that meet pair p (the ones adding it keeps)
    fn keep(&self, alive: &[u64], p: usize, out: &mut Vec<u64>) {
        let [a, b] = self.pairs[p];
        let (ha, hb) = (&self.has[a * self.words..], &self.has[b * self.words..]);
        out.clear();
        out.extend((0..self.words).map(|w| alive[w] & (ha[w] | hb[w])));
    }
    fn kills(&self, alive: &[u64], p: usize) -> u32 {
        let [a, b] = self.pairs[p];
        let (ha, hb) = (&self.has[a * self.words..], &self.has[b * self.words..]);
        (0..self.words)
            .map(|w| (alive[w] & !(ha[w] | hb[w])).count_ones())
            .sum()
    }
    fn push(&mut self, p: usize) {
        self.chosen.push(p);
        self.others.push(self.edge(p));
    }
    fn pop(&mut self) {
        self.chosen.pop();
        self.others.pop();
    }
    /// The star is complete: is G' acceptable (connected, when asked)?
    fn whole(&self) -> bool {
        !self.connected || components_of(&self.others) == 1
    }
    fn record(&mut self, value: u32) {
        if value < self.best && self.whole() {
            self.best = value;
            self.best_pairs = self.chosen.clone();
        }
    }
    /// r more disjoint F7-free pairs from `allowed` (any: they cannot change the value).
    fn complete(&mut self, used: u32, allowed: &[usize], r: usize) -> bool {
        self.nodes += 1;
        if r == 0 || self.nodes > self.node_cap {
            self.aborted |= self.nodes > self.node_cap;
            return r == 0 && self.whole();
        }
        for (i, &p) in allowed.iter().enumerate() {
            if self.pmask[p] & used == 0 && self.f7_free(p) {
                self.push(p);
                let done = self.complete(used | self.pmask[p], &allowed[i + 1..], r - 1);
                if done {
                    return true;
                }
                self.pop();
            }
        }
        false
    }
    fn dfs(&mut self, used: u32, alive: &[u64], acc: u32, forbid: PairSet) {
        self.nodes += 1;
        if self.nodes > self.node_cap {
            self.aborted = true;
        }
        if self.aborted || self.best == 0 || acc >= self.best {
            return;
        }
        let r = self.d - self.chosen.len();
        let unresolved = popcount(alive);
        if r == 0 {
            return self.record(acc + unresolved);
        }
        let mut allowed: Vec<(u32, usize)> = (0..self.pairs.len())
            .filter(|&p| !has_bit(&forbid, p) && self.pmask[p] & used == 0)
            .map(|p| (self.kills(alive, p), p))
            .collect();
        allowed.sort_unstable_by(|x, y| y.0.cmp(&x.0).then(x.1.cmp(&y.1)));
        // r pairs kill at most the r largest kill counts between them
        let top: u32 = allowed.iter().take(r).map(|x| x.0).sum();
        if acc + unresolved.saturating_sub(top) >= self.best {
            return;
        }
        if unresolved == 0 {
            let ids: Vec<usize> = allowed.iter().map(|x| x.1).collect();
            let depth = self.chosen.len();
            if self.complete(used, &ids, r) {
                self.record(acc);
            }
            while self.chosen.len() > depth {
                self.pop();
            }
            return;
        }
        if r == 1 {
            for &(k, p) in &allowed {
                if acc + unresolved - k >= self.best {
                    break;
                }
                if self.f7_free(p) {
                    self.push(p);
                    let whole = self.whole();
                    self.record(acc + unresolved - k);
                    self.pop();
                    if whole {
                        break;
                    }
                }
            }
            return;
        }
        let s = self.pick(alive, &allowed);
        let mut forbid = forbid;
        let mut next = Vec::with_capacity(self.words);
        let inside: Vec<usize> = allowed
            .iter()
            .map(|x| x.1)
            .filter(|&p| self.pmask[p] & self.sets[s] == 0)
            .collect();
        for p in inside {
            if self.best == 0 || acc >= self.best || self.aborted {
                return;
            }
            if self.f7_free(p) {
                self.keep(alive, p, &mut next);
                self.push(p);
                self.dfs(used | self.pmask[p], &next, acc, forbid);
                self.pop();
            }
            set_bit(&mut forbid, p);
        }
        // no new pair inside V - S: S survives
        let mut rest = alive.to_vec();
        rest[s / 64] &= !(1 << (s % 64));
        self.dfs(used, &rest, acc + 1, forbid);
    }
    /// Among a few surviving covers, the one with the fewest allowed pairs inside its complement.
    fn pick(&self, alive: &[u64], allowed: &[(u32, usize)]) -> usize {
        let mut best = (usize::MAX, 0);
        let mut seen = 0;
        for (w, &word) in alive.iter().enumerate() {
            let mut bits = word;
            while bits != 0 && seen < 32 {
                let s = w * 64 + bits.trailing_zeros() as usize;
                bits &= bits - 1;
                seen += 1;
                let inside = allowed
                    .iter()
                    .filter(|x| self.pmask[x.1] & self.sets[s] == 0)
                    .count();
                if inside < best.0 {
                    best = (inside, s);
                    if inside <= 1 {
                        return s;
                    }
                }
            }
        }
        best.1
    }
}

/// The best F7-free star of v in g (the one leaving fewest minimum covers of g - v), or None when
/// v has no edge or no F7-free star exists. Max degree 4 and linearity are kept.
pub fn star_move(g: &Hypergraph, v: Vertex, lim: StarLimits) -> Option<StarMove> {
    let n = g.n();
    let (star, rest): (Vec<Triple>, Vec<Triple>) = g.edges().iter().partition(|e| e.contains(&v));
    let d = star.len();
    if d == 0 {
        return None;
    }
    let h = Hypergraph::from_edges(n, &rest).expect("a subgraph of a valid graph");
    let covers = Covers::new(h.masks());
    let tau_h = covers.tau();
    let mut sets = Vec::new();
    let cap = lim.covers.min(u32::MAX as usize - 1);
    covers.visit(tau_h, cap as u32 + 1, &mut |s| sets.push(s));
    let complete = sets.len() <= cap;
    sets.truncate(cap);
    let words = sets.len().div_ceil(64).max(1);
    let mut has = vec![0u64; n * words];
    for (i, &s) in sets.iter().enumerate() {
        let mut bits = s;
        while bits != 0 {
            has[bits.trailing_zeros() as usize * words + i / 64] |= 1 << (i % 64);
            bits &= bits - 1;
        }
    }
    let open = |u: Vertex| u != v && h.degree[u] < DMAX;
    let mut pairs = Vec::new();
    for a in (0..n).filter(|&a| open(a)) {
        for b in (a + 1..n).filter(|&b| open(b) && h.adj[a] >> b & 1 == 0) {
            if !f7_with(h.masks(), mask([a, b, v])) {
                pairs.push([a, b]);
            }
        }
    }
    assert!(pairs.len() <= 64 * PAIR_WORDS, "too many pairs");
    let mut alive = vec![0u64; words];
    for i in 0..sets.len() {
        alive[i / 64] |= 1 << (i % 64);
    }
    let mut search = Search {
        v,
        d,
        pmask: pairs.iter().map(|&[a, b]| (1 << a) | (1 << b)).collect(),
        pairs,
        sets: &sets,
        has,
        words,
        others: h.masks().to_vec(),
        chosen: Vec::new(),
        best: u32::MAX,
        best_pairs: Vec::new(),
        nodes: 0,
        node_cap: lim.nodes,
        aborted: false,
        connected: lim.connected,
    };
    if lim.incumbent {
        incumbent(&mut search, &star, &alive);
    }
    search.dfs(0, &alive, 0, [0; PAIR_WORDS]);
    if search.best == u32::MAX {
        return None;
    }
    let pairs: Vec<[Vertex; 2]> = search.best_pairs.iter().map(|&p| search.pairs[p]).collect();
    let mut edges = rest;
    edges.extend(pairs.iter().map(|&[a, b]| {
        let mut t = [v, a, b];
        t.sort_unstable();
        t
    }));
    Some(StarMove {
        v,
        tau_h,
        covers: sets.len(),
        exact: complete && !search.aborted,
        survivors: search.best,
        pairs,
        edges,
        nodes: search.nodes,
    })
}

/// v's own star as the first incumbent, when it is F7-free.
fn incumbent(search: &mut Search, star: &[Triple], alive: &[u64]) {
    let mut alive = alive.to_vec();
    let mut next = Vec::new();
    for e in star {
        let pm = mask(*e) & !(1 << search.v);
        let Some(p) = search.pmask.iter().position(|&x| x == pm) else {
            break;
        };
        if !search.f7_free(p) {
            break;
        }
        search.keep(&alive, p, &mut next);
        std::mem::swap(&mut alive, &mut next);
        search.push(p);
    }
    if search.chosen.len() == star.len() {
        search.record(popcount(&alive));
    }
    while !search.chosen.is_empty() {
        search.pop();
    }
}

//! The branch and bound of the double star: pairs of two kinds (v-pairs, w-pairs) chosen to kill
//! items. Either the fewest survivors (`best`, connectivity at the leaves) or, with `collect`,
//! every choice of at most `best - 1` survivors (one kind at a time, for the join in `mod.rs`).
use crate::domain::hypergraph::{components_of, f7_with, Vertex, N};

pub(super) const PAIR_WORDS: usize = 9;
pub(super) type PairSet = [u64; PAIR_WORDS];
fn has_bit(s: &PairSet, i: usize) -> bool {
    s[i / 64] >> (i % 64) & 1 == 1
}
fn set_bit(s: &mut PairSet, i: usize) {
    s[i / 64] |= 1 << (i % 64)
}
pub(super) fn popcount(x: &[u64]) -> u32 {
    x.iter().map(|w| w.count_ones()).sum()
}

/// A candidate edge {owner, a, b}; kind 0 = a v-pair, 1 = a w-pair.
pub(super) struct Cand {
    pub kind: usize,
    pub pair: [Vertex; 2],
    pub pm: u32,
    pub edge: u32,
}

/// The items as bit sets: `has[u]` = items whose set contains u, `kill[kind]` = items that a pair
/// of that kind can kill, `neither` = items with C inside V(H) (they must contain x').
pub(super) struct Items {
    pub sets: Vec<u32>,
    pub words: usize,
    pub has: Vec<u64>,
    pub kill: [Vec<u64>; 2],
    pub neither: Vec<u64>,
}
impl Items {
    pub fn new(n: usize, full: &[u32], part: &[u32]) -> Self {
        let mut sets = full.to_vec();
        sets.extend_from_slice(part); // C = S + v: killed by w-pairs
        sets.extend_from_slice(part); // C = S + w: killed by v-pairs
        let words = sets.len().div_ceil(64).max(1);
        let mut has = vec![0u64; n * words];
        let mut kill = [vec![0u64; words], vec![0u64; words]];
        let mut neither = vec![0u64; words];
        let (f, p) = (full.len(), part.len());
        for (i, &s) in sets.iter().enumerate() {
            let bit = 1u64 << (i % 64);
            let mut bits = s;
            while bits != 0 {
                has[bits.trailing_zeros() as usize * words + i / 64] |= bit;
                bits &= bits - 1;
            }
            if i < f {
                neither[i / 64] |= bit;
                kill[0][i / 64] |= bit;
                kill[1][i / 64] |= bit;
            } else if i < f + p {
                kill[1][i / 64] |= bit;
            } else {
                kill[0][i / 64] |= bit;
            }
        }
        Items {
            sets,
            words,
            has,
            kill,
            neither,
        }
    }
    /// alive items that pair p of that kind kills
    pub fn killed(&self, alive: &[u64], kind: usize, [a, b]: [Vertex; 2], w: usize) -> u64 {
        let (ha, hb) = (self.has[a * self.words + w], self.has[b * self.words + w]);
        alive[w] & self.kill[kind][w] & !(ha | hb)
    }
}

pub(super) struct Search<'a> {
    pub items: &'a Items,
    pub cands: Vec<Cand>,
    pub need: [usize; 2],
    pub count: [usize; 2],
    pub used: [u32; 2],
    pub cap: [u8; N],
    pub others: Vec<u32>,
    pub chosen: Vec<usize>,
    pub best: u32,
    pub best_pairs: Option<Vec<usize>>,
    /// collect mode: every leaf of value < best as (value, chosen), best fixed
    pub collect: Option<Vec<(u32, Vec<usize>)>>,
    pub nodes: u64,
    pub node_cap: u64,
    pub aborted: bool,
    pub connected: bool,
}

impl Search<'_> {
    pub fn left(&self) -> [usize; 2] {
        [self.need[0] - self.count[0], self.need[1] - self.count[1]]
    }
    /// p fits the star so far: its kind still open, disjoint from its kind's pairs, capacity,
    /// and not the same pair as one of the other kind (two edges would share two vertices).
    pub fn fits(&self, p: usize) -> bool {
        let c = &self.cands[p];
        let [a, b] = c.pair;
        self.count[c.kind] < self.need[c.kind]
            && c.pm & self.used[c.kind] == 0
            && self.cap[a] > 0
            && self.cap[b] > 0
            && !self.chosen.iter().any(|&q| self.cands[q].pm == c.pm)
    }
    pub fn f7_free(&self, p: usize) -> bool {
        !f7_with(&self.others, self.cands[p].edge)
    }
    fn kills(&self, alive: &[u64], p: usize) -> u32 {
        let c = &self.cands[p];
        (0..self.items.words)
            .map(|w| self.items.killed(alive, c.kind, c.pair, w).count_ones())
            .sum()
    }
    pub fn keep(&self, alive: &[u64], p: usize, out: &mut Vec<u64>) {
        let c = &self.cands[p];
        out.clear();
        out.extend(
            (0..self.items.words).map(|w| alive[w] & !self.items.killed(alive, c.kind, c.pair, w)),
        );
    }
    pub fn push(&mut self, p: usize) {
        let c = &self.cands[p];
        let [a, b] = c.pair;
        self.count[c.kind] += 1;
        self.used[c.kind] |= c.pm;
        self.cap[a] -= 1;
        self.cap[b] -= 1;
        self.others.push(c.edge);
        self.chosen.push(p);
    }
    pub fn pop(&mut self) {
        let p = self.chosen.pop().unwrap();
        let c = &self.cands[p];
        let [a, b] = c.pair;
        self.count[c.kind] -= 1;
        self.used[c.kind] &= !c.pm;
        self.cap[a] += 1;
        self.cap[b] += 1;
        self.others.pop();
    }
    fn whole(&self) -> bool {
        !self.connected || components_of(&self.others) == 1
    }
    pub fn record(&mut self, value: u32) {
        if let Some(out) = &mut self.collect {
            if value < self.best {
                out.push((value, self.chosen.clone()));
            }
            return;
        }
        if value < self.best && self.whole() {
            self.best = value;
            self.best_pairs = Some(self.chosen.clone());
        }
    }
    fn tick(&mut self) -> bool {
        self.nodes += 1;
        self.aborted |= self.nodes > self.node_cap;
        self.aborted
    }
    /// The remaining pairs from `ids` (any: they cannot change the value), F7-free and whole; in
    /// collect mode every completion is recorded at `acc` and the answer is false.
    fn complete(&mut self, ids: &[usize], acc: u32) -> bool {
        if self.tick() {
            return false;
        }
        if self.left() == [0, 0] {
            if self.collect.is_some() {
                self.record(acc);
                return false;
            }
            return self.whole();
        }
        for (i, &p) in ids.iter().enumerate() {
            if self.fits(p) && self.f7_free(p) {
                self.push(p);
                if self.complete(&ids[i + 1..], acc) {
                    return true;
                }
                self.pop();
            }
        }
        false
    }
    pub fn dfs(&mut self, alive: &[u64], acc: u32, forbid: PairSet) {
        if self.tick() || self.best == 0 || acc >= self.best {
            return;
        }
        let r = self.left();
        let unresolved = popcount(alive);
        if r == [0, 0] {
            return self.record(acc + unresolved);
        }
        let mut allowed: Vec<(u32, usize)> = (0..self.cands.len())
            .filter(|&p| !has_bit(&forbid, p) && self.fits(p))
            .map(|p| (self.kills(alive, p), p))
            .collect();
        allowed.sort_unstable_by(|x, y| y.0.cmp(&x.0).then(x.1.cmp(&y.1)));
        // r[kind] pairs of a kind kill at most its r[kind] largest kill counts
        let top: u32 = (0..2)
            .map(|k| {
                let kind = allowed.iter().filter(|x| self.cands[x.1].kind == k);
                kind.take(r[k]).map(|x| x.0).sum::<u32>()
            })
            .sum();
        if acc + unresolved.saturating_sub(top) >= self.best {
            return;
        }
        if unresolved == 0 {
            let ids: Vec<usize> = allowed.iter().map(|x| x.1).collect();
            let depth = self.chosen.len();
            if self.complete(&ids, acc) {
                self.record(acc);
            }
            while self.chosen.len() > depth {
                self.pop();
            }
            return;
        }
        if r[0] + r[1] == 1 {
            for &(k, p) in &allowed {
                if acc + unresolved - k >= self.best {
                    break;
                }
                if self.f7_free(p) {
                    self.push(p);
                    let whole = self.whole() && self.collect.is_none();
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
        let inside: Vec<usize> = allowed
            .iter()
            .map(|x| x.1)
            .filter(|&p| self.can_kill(p, s))
            .collect();
        let mut forbid = forbid;
        let mut next = Vec::with_capacity(self.items.words);
        for p in inside {
            if self.best == 0 || acc >= self.best || self.aborted {
                return;
            }
            if self.f7_free(p) {
                self.keep(alive, p, &mut next);
                self.push(p);
                self.dfs(&next, acc, forbid);
                self.pop();
            }
            set_bit(&mut forbid, p);
        }
        // no chosen pair kills item s: it survives
        let mut rest = alive.to_vec();
        rest[s / 64] &= !(1 << (s % 64));
        self.dfs(&rest, acc + 1, forbid);
    }
    fn can_kill(&self, p: usize, s: usize) -> bool {
        let c = &self.cands[p];
        self.items.kill[c.kind][s / 64] >> (s % 64) & 1 == 1 && c.pm & self.items.sets[s] == 0
    }
    /// Among a few surviving items, the one with the fewest allowed pairs that kill it.
    fn pick(&self, alive: &[u64], allowed: &[(u32, usize)]) -> usize {
        let mut best = (usize::MAX, 0);
        let mut seen = 0;
        for (w, &word) in alive.iter().enumerate() {
            let mut bits = word;
            while bits != 0 && seen < 32 {
                let s = w * 64 + bits.trailing_zeros() as usize;
                bits &= bits - 1;
                seen += 1;
                let inside = allowed.iter().filter(|x| self.can_kill(x.1, s)).count();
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

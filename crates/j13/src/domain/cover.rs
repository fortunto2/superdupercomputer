//! Covers: vertex sets meeting every edge. tau, minimum-cover counts and enumeration, CoverStats.
//! Every search prunes with "a vertex meets at most 4 edges", so graphs must keep max degree 4.
use super::hypergraph::{Hypergraph, Triple, N};

/// Cover counts are capped here; the score divides by log1p(CAP).
pub const CAP: u32 = 1_000_000;

impl Hypergraph {
    pub fn cover_search(&self) -> Covers {
        Covers::new(self.masks())
    }
}

/// Edge incidence as bit sets, so a DFS branch covers every incident edge in one AND.
pub struct Covers {
    edges: [u32; 64],
    incident: [u64; N],
    full: u64,
    len: usize,
}
impl Covers {
    pub fn new(masks: &[u32]) -> Self {
        let mut c = Self {
            edges: [0; 64],
            incident: [0; N],
            full: 0,
            len: 0,
        };
        for &e in masks {
            c.push(e)
        }
        c
    }
    pub(crate) fn push(&mut self, e: u32) {
        let bit = 1 << self.len;
        self.edges[self.len] = e;
        self.len += 1;
        self.full |= bit;
        let mut vs = e;
        while vs != 0 {
            let v = vs.trailing_zeros() as usize;
            vs &= vs - 1;
            self.incident[v] |= bit;
        }
    }
    pub(crate) fn pop(&mut self, e: Triple) {
        self.len -= 1;
        let bit = !(1 << self.len);
        self.full &= bit;
        for v in e {
            self.incident[v] &= bit;
        }
    }
    /// The allowed vertices that lie on every edge of `left`: the ways to finish with one more
    /// vertex. Replaces the last level of the search tree, where most of its nodes are.
    #[inline]
    fn closers(&self, mut left: u64, forbid: u32) -> u32 {
        let mut common = !forbid;
        while left != 0 && common != 0 {
            common &= self.edges[left.trailing_zeros() as usize];
            left &= left - 1;
        }
        common
    }
    pub fn tau(&self) -> usize {
        (self.len.div_ceil(4)..=self.len)
            .find(|&k| self.find(k, 0).is_some())
            .unwrap()
    }
    /// One hitting set of size <= k as a vertex mask, the first in the DFS order of the C implementation
    /// find_cover with the edge order rotated by `rotation`.
    pub fn find(&self, k: usize, rotation: usize) -> Option<u32> {
        let high = u64::MAX.checked_shl(rotation as u32).unwrap_or(0);
        self.first(self.full, k, high)
    }
    fn first(&self, left: u64, k: usize, high: u64) -> Option<u32> {
        if left == 0 {
            return Some(0);
        }
        if k == 0 || left.count_ones() as usize > 4 * k {
            return None;
        }
        if k == 1 {
            let common = self.closers(left, 0);
            return (common != 0).then(|| common.isolate_lowest_one());
        }
        let next = if left & high != 0 { left & high } else { left };
        let mut vs = self.edges[next.trailing_zeros() as usize];
        while vs != 0 {
            let v = vs.trailing_zeros() as usize;
            vs &= vs - 1;
            if let Some(s) = self.first(left & !self.incident[v], k - 1, high) {
                return Some(s | (1 << v));
            }
        }
        None
    }
    pub fn len(&self) -> usize {
        self.len
    }
    pub fn is_empty(&self) -> bool {
        self.len == 0
    }
    /// Call `f` with the vertex mask of every hitting set of size <= k, each once, at most
    /// `limit` of them, in the order of the C implementation (first uncovered edge, vertices
    /// ascending), so a capped pass sees the same sample as the C. Returns how many.
    pub fn visit(&self, k: usize, limit: u32, f: &mut impl FnMut(u32)) -> u32 {
        let mut count = 0;
        self.walk(self.full, k, 0, 0, limit, &mut count, f);
        count
    }
    #[allow(clippy::too_many_arguments)]
    fn walk(
        &self,
        left: u64,
        k: usize,
        mut forbid: u32,
        pick: u32,
        limit: u32,
        count: &mut u32,
        f: &mut impl FnMut(u32),
    ) {
        if *count >= limit {
            return;
        }
        if left == 0 {
            *count += 1;
            return f(pick);
        }
        if k == 0 || left.count_ones() as usize > 4 * k {
            return;
        }
        if k == 1 {
            let mut last = self.closers(left, forbid);
            while last != 0 && *count < limit {
                *count += 1;
                f(pick | last.isolate_lowest_one());
                last &= last - 1;
            }
            return;
        }
        let mut vs = self.edges[left.trailing_zeros() as usize] & !forbid;
        while vs != 0 {
            let v = vs.trailing_zeros() as usize;
            vs &= vs - 1;
            self.walk(
                left & !self.incident[v],
                k - 1,
                forbid,
                pick | (1 << v),
                limit,
                count,
                f,
            );
            forbid |= 1 << v;
        }
    }
    /// Call `f` once with every set of exactly k vertices of `universe` that meets every edge,
    /// minimal or not, at most `limit` calls; returns how many. The edges must lie in `universe`.
    /// A set C is reached once: at the first uncovered edge take its lowest vertex in C (the
    /// lower ones are forbidden from then on), and when every edge is met, add the rest of C
    /// from the vertices neither picked nor forbidden.
    pub fn visit_exact(&self, k: usize, universe: u32, limit: u32, f: &mut impl FnMut(u32)) -> u32 {
        let mut count = 0;
        self.walk_exact(self.full, k, universe, 0, limit, &mut count, f);
        count
    }
    #[allow(clippy::too_many_arguments)]
    fn walk_exact(
        &self,
        left: u64,
        k: usize,
        mut free: u32,
        pick: u32,
        limit: u32,
        count: &mut u32,
        f: &mut impl FnMut(u32),
    ) {
        if *count >= limit {
            return;
        }
        if left == 0 {
            return subsets(free, k, pick, limit, count, f);
        }
        if k == 0 || left.count_ones() as usize > 4 * k {
            return;
        }
        let mut vs = self.edges[left.trailing_zeros() as usize] & free;
        while vs != 0 {
            let v = vs.trailing_zeros() as usize;
            vs &= vs - 1;
            free &= !(1 << v);
            self.walk_exact(
                left & !self.incident[v],
                k - 1,
                free,
                pick | (1 << v),
                limit,
                count,
                f,
            );
        }
    }
    /// Like `visit`, for the hitting sets of size <= k that avoid every vertex of `avoid`, in
    /// no promised order (it branches on the most constrained edge). The bound drops to the
    /// smallest size seen, so after the first set of the minimum size only sets of that size
    /// follow (the caller drops the larger ones seen before). Returns (that size or k, sets
    /// visited); at most `limit` visits.
    pub fn visit_min_avoiding(
        &self,
        k: usize,
        limit: u32,
        avoid: u32,
        f: &mut impl FnMut(u32),
    ) -> (usize, u32) {
        let mut state = (k, 0, limit);
        self.walk_min(self.full, 0, avoid, 0, &mut state, f);
        (state.0, state.1)
    }
    fn walk_min(
        &self,
        left: u64,
        depth: usize,
        mut forbid: u32,
        pick: u32,
        state: &mut (usize, u32, u32),
        f: &mut impl FnMut(u32),
    ) {
        if state.1 >= state.2 {
            return;
        }
        if left == 0 {
            state.0 = depth;
            state.1 += 1;
            return f(pick);
        }
        if depth >= state.0 || left.count_ones() as usize > 4 * (state.0 - depth) {
            return;
        }
        if state.0 - depth == 1 {
            let mut last = self.closers(left, forbid);
            while last != 0 && state.1 < state.2 {
                state.1 += 1;
                f(pick | last.isolate_lowest_one());
                last &= last - 1;
            }
            return;
        }
        // Branch on the uncovered edge with the fewest allowed vertices: none is a dead end,
        // one is forced. Any choice visits each set once; the order is free here.
        let (mut vs, mut options) = (0, 4);
        let mut rest = left;
        while rest != 0 {
            let open = self.edges[rest.trailing_zeros() as usize] & !forbid;
            rest &= rest - 1;
            if open.count_ones() < options {
                (vs, options) = (open, open.count_ones());
                if options <= 1 {
                    break;
                }
            }
        }
        while vs != 0 {
            let v = vs.trailing_zeros() as usize;
            vs &= vs - 1;
            self.walk_min(
                left & !self.incident[v],
                depth + 1,
                forbid,
                pick | (1 << v),
                state,
                f,
            );
            forbid |= 1 << v;
        }
    }
    /// Hitting sets of size <= k, capped at CAP.
    pub fn count(&self, k: usize) -> u32 {
        self.count_capped(k, CAP)
    }
    /// Hitting sets of size <= k, capped at `cap`.
    pub fn count_capped(&self, k: usize, cap: u32) -> u32 {
        self.enumerate(self.full, k, 0, cap)
    }
    fn enumerate(&self, left: u64, k: usize, mut forbid: u32, limit: u32) -> u32 {
        if left == 0 {
            return 1;
        }
        if k == 0 || left.count_ones() as usize > 4 * k {
            return 0;
        }
        if k == 1 {
            return self.closers(left, forbid).count_ones().min(limit);
        }
        let mut vs = self.edges[left.trailing_zeros() as usize] & !forbid;
        let mut count = 0;
        while vs != 0 {
            let v = vs.trailing_zeros() as usize;
            vs &= vs - 1;
            count += self.enumerate(left & !self.incident[v], k - 1, forbid, limit - count);
            if count >= limit {
                break;
            }
            forbid |= 1 << v;
        }
        count
    }
}

/// `pick` plus every k-subset of `free`, each once, while `count < limit`.
fn subsets(free: u32, k: usize, pick: u32, limit: u32, count: &mut u32, f: &mut impl FnMut(u32)) {
    if *count >= limit || (free.count_ones() as usize) < k {
        return;
    }
    if k == 0 {
        *count += 1;
        return f(pick);
    }
    let mut rest = free;
    while rest != 0 && *count < limit {
        let v = rest.trailing_zeros();
        rest &= rest - 1;
        subsets(rest, k - 1, pick | (1 << v), limit, count, f);
    }
}

/// A set of covers kept as one bit set per vertex: the covers that contain it. The covers
/// disjoint from a triple (the ones adding it destroys) are those outside the union of three
/// sets: one OR and popcount per 64 covers, where the C implementation does C(n - tau, 3)
/// increments per cover.
#[derive(Default)]
pub struct CoverStats {
    pub count: u32,
    /// 64-cover words per vertex in `has`
    width: usize,
    has: Vec<u64>,
}
impl CoverStats {
    fn used(&self) -> usize {
        (self.count as usize).div_ceil(64)
    }
    pub(crate) fn clear(&mut self, cap: u32) {
        let width = (cap as usize).div_ceil(64);
        if width != self.width {
            self.width = width;
            self.count = 0;
            self.has = vec![0; N * width];
        }
        let used = self.used();
        for v in 0..N {
            self.has[v * width..v * width + used].fill(0);
        }
        self.count = 0;
    }
    pub(crate) fn push(&mut self, mut pick: u32) {
        let (word, bit) = (self.count as usize / 64, 1u64 << (self.count % 64));
        while pick != 0 {
            self.has[pick.trailing_zeros() as usize * self.width + word] |= bit;
            pick &= pick - 1;
        }
        self.count += 1;
    }
    /// The hitting sets of size <= k, at most `cap`, in the order of the C implementation.
    pub fn collect(&mut self, covers: &Covers, k: usize, cap: u32) {
        self.clear(cap);
        covers.visit(k, cap, &mut |pick| self.push(pick));
    }
    fn row(&self, v: usize) -> &[u64] {
        &self.has[v * self.width..][..self.used()]
    }
    /// Covers of the set that miss all of a, b, c.
    pub fn miss(&self, [a, b, c]: Triple) -> u32 {
        let w = self.width;
        let hit: u32 = (0..self.used())
            .map(|i| (self.has[a * w + i] | self.has[b * w + i] | self.has[c * w + i]).count_ones())
            .sum();
        self.count - hit
    }
    /// Covers of the set that contain v.
    pub fn with_vertex(&self, v: usize) -> u32 {
        self.row(v).iter().map(|x| x.count_ones()).sum()
    }
    /// Covers of the set that contain both a and b.
    pub fn with_pair(&self, a: usize, b: usize) -> u32 {
        (self.row(a).iter().zip(self.row(b)))
            .map(|(x, y)| (x & y).count_ones())
            .sum()
    }
}

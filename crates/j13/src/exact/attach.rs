//! H1 attach: G = H + v with d edges {v, a, b} on disjoint legal pairs. A (t-1)-cover of G
//! cannot contain v (tau(H) >= t-1), so tau(G) >= t iff no (t-1)-cover of H meets every pair. Exact:
//! every star of d disjoint legal pairs that no (t-1)-cover of H meets entirely is enumerated.
use super::{cnf::combinations, ffi, verify, Graph};
use crate::domain::{
    hypergraph::{f7_with, Hypergraph},
    star::{star_move, StarLimits},
};
use std::collections::{HashMap, HashSet};

/// Bitset over the covers of H.
#[derive(Clone)]
struct Bits(Vec<u64>);
impl Bits {
    fn full(len: usize) -> Self {
        let mut v = vec![u64::MAX; len.div_ceil(64)];
        if !len.is_multiple_of(64) {
            *v.last_mut().unwrap() = (1u64 << (len % 64)) - 1;
        }
        Bits(v)
    }
    fn lowest(&self) -> Option<usize> {
        self.0
            .iter()
            .enumerate()
            .find(|(_, w)| **w != 0)
            .map(|(i, w)| i * 64 + w.trailing_zeros() as usize)
    }
    fn has(&self, i: usize) -> bool {
        self.0[i / 64] >> (i % 64) & 1 == 1
    }
    fn and(&self, o: &Bits) -> Bits {
        Bits(self.0.iter().zip(&o.0).map(|(a, b)| a & b).collect())
    }
}

fn degrees(h: &Graph, nh: usize) -> Vec<usize> {
    let mut deg = vec![0; nh];
    for e in h {
        for &x in e {
            deg[x] += 1;
        }
    }
    deg
}

fn inside(h: &Graph) -> HashSet<(usize, usize)> {
    h.iter()
        .flat_map(|e| [(e[0], e[1]), (e[0], e[2]), (e[1], e[2])])
        .collect()
}

/// Pairs {a, b} not inside an edge of H whose endpoints can take one more edge (degree < cap).
fn legal_pairs(h: &Graph, nh: usize, cap: usize) -> Vec<(usize, usize)> {
    let deg = degrees(h, nh);
    let used = inside(h);
    let ok: Vec<usize> = (0..nh).filter(|&x| deg[x] < cap).collect();
    let mut out = Vec::new();
    for (i, &a) in ok.iter().enumerate() {
        for &b in &ok[i + 1..] {
            if !used.contains(&(a, b)) {
                out.push((a, b));
            }
        }
    }
    out
}

/// All k-subsets of V(H) (bitmasks, itertools order) that meet every edge of H.
fn covers(h: &Graph, nh: usize, k: usize) -> Vec<u64> {
    let masks: Vec<u64> = h
        .iter()
        .map(|e| e.iter().fold(0u64, |a, &v| a | 1 << v))
        .collect();
    let mut out = Vec::new();
    combinations(nh, k, |c| {
        let s = c.iter().fold(0u64, |a, &v| a | 1 << v);
        if masks.iter().all(|&e| e & s != 0) {
            out.push(s);
        }
    });
    out
}

/// Component id of every vertex of H (isolated vertices are their own components) and the count.
fn components(h: &Graph, nh: usize) -> (Vec<usize>, usize) {
    let mut p: Vec<usize> = (0..nh).collect();
    fn f(p: &mut [usize], mut x: usize) -> usize {
        while p[x] != x {
            p[x] = p[p[x]];
            x = p[x];
        }
        x
    }
    for e in h {
        for &x in &e[1..] {
            let (a, b) = (f(&mut p, x), f(&mut p, e[0]));
            p[a] = b;
        }
    }
    let mut roots: Vec<usize> = (0..nh)
        .map(|x| f(&mut p, x))
        .collect::<HashSet<_>>()
        .into_iter()
        .collect();
    roots.sort();
    let cid: HashMap<usize, usize> = roots.iter().enumerate().map(|(i, &r)| (r, i)).collect();
    ((0..nh).map(|x| cid[&f(&mut p, x)]).collect(), roots.len())
}

/// Enumerate every set of d pairwise disjoint legal pairs such that
/// no cover in `cov` meets all of them and the star touches every component of H. Hitting-set branching on
/// the lowest surviving cover, then on the lowest untouched component.
fn stars(
    h: &Graph,
    nh: usize,
    d: usize,
    cov: &[u64],
    cap: usize,
    emit: &mut impl FnMut(&[(usize, usize)]),
) {
    let pairs = legal_pairs(h, nh, cap);
    let (comp, nc) = components(h, nh);
    let pm: Vec<u64> = pairs.iter().map(|&(a, b)| 1 << a | 1 << b).collect();
    let pc: Vec<u64> = pairs
        .iter()
        .map(|&(a, b)| 1 << comp[a] | 1 << comp[b])
        .collect();
    let bsets: Vec<Bits> = pm
        .iter()
        .map(|&p| {
            let mut b = Bits(vec![0; cov.len().div_ceil(64)]);
            for (i, &c) in cov.iter().enumerate() {
                if c & p != 0 {
                    b.0[i / 64] |= 1 << (i % 64);
                }
            }
            b
        })
        .collect();
    let req: u64 = if nc >= 64 { u64::MAX } else { (1u64 << nc) - 1 };
    struct S<'a> {
        d: usize,
        req: u64,
        pairs: &'a [(usize, usize)],
        pm: &'a [u64],
        pc: &'a [u64],
        b: &'a [Bits],
        seen: HashSet<Vec<usize>>,
    }
    fn out(s: &mut S, chosen: &[usize], emit: &mut impl FnMut(&[(usize, usize)])) {
        let mut key = chosen.to_vec();
        key.sort();
        if s.seen.insert(key.clone()) {
            let st: Vec<(usize, usize)> = key.iter().map(|&i| s.pairs[i]).collect();
            emit(&st);
        }
    }
    fn rec(
        s: &mut S,
        chosen: &mut Vec<usize>,
        used: u64,
        x: &Bits,
        touched: u64,
        emit: &mut impl FnMut(&[(usize, usize)]),
    ) {
        let r = s.d - chosen.len();
        let untouched = s.req & !touched;
        if untouched.count_ones() as usize > 2 * r {
            return;
        }
        if let Some(low) = x.lowest() {
            if r == 0 {
                return;
            }
            for i in 0..s.pairs.len() {
                if !s.b[i].has(low) && s.pm[i] & used == 0 {
                    let nx = x.and(&s.b[i]);
                    chosen.push(i);
                    rec(s, chosen, used | s.pm[i], &nx, touched | s.pc[i], emit);
                    chosen.pop();
                }
            }
        } else if untouched != 0 {
            if r == 0 {
                return;
            }
            let low = untouched.isolate_lowest_one();
            for i in 0..s.pairs.len() {
                if s.pc[i] & low != 0 && s.pm[i] & used == 0 {
                    chosen.push(i);
                    rec(s, chosen, used | s.pm[i], x, touched | s.pc[i], emit);
                    chosen.pop();
                }
            }
        } else if r == 0 {
            out(s, chosen, emit);
        } else {
            let free: Vec<usize> = (0..s.pairs.len())
                .filter(|&i| s.pm[i] & used == 0)
                .collect();
            let mut rests = Vec::new();
            combinations(free.len(), r, |c| rests.push(c.to_vec()));
            for rest in rests {
                let mut u = used;
                let mut okk = true;
                for &j in &rest {
                    let i = free[j];
                    if s.pm[i] & u != 0 {
                        okk = false;
                        break;
                    }
                    u |= s.pm[i];
                }
                if okk {
                    let mut all = chosen.clone();
                    all.extend(rest.iter().map(|&j| free[j]));
                    out(s, &all, emit);
                }
            }
        }
    }
    let mut s = S {
        d,
        req,
        pairs: &pairs,
        pm: &pm,
        pc: &pc,
        b: &bsets,
        seen: HashSet::new(),
    };
    rec(&mut s, &mut Vec::new(), 0, &Bits::full(cov.len()), 0, emit);
}

/// Any d disjoint legal pairs (not inside an edge of H, endpoint degree < 3), first in itertools order.
fn greedy_star(h: &Graph, nh: usize, d: usize) -> Option<Vec<(usize, usize)>> {
    let deg = degrees(h, nh);
    let used = inside(h);
    let (mut out, mut busy) = (Vec::new(), 0u64);
    for a in 0..nh {
        for b in a + 1..nh {
            if out.len() == d {
                return Some(out);
            }
            if busy >> a & 1 == 1
                || busy >> b & 1 == 1
                || deg[a] > 2
                || deg[b] > 2
                || used.contains(&(a, b))
            {
                continue;
            }
            out.push((a, b));
            busy |= 1 << a | 1 << b;
        }
    }
    (out.len() == d).then_some(out)
}

/// false when j13nn's exact star move proves that no connected F7-free star of v
/// reaches tau >= t (its degree cap 4 is >= ours, so its "none" is ours too).
fn h1_prefilter(h: &Graph, n: usize, d: usize, t: usize) -> bool {
    let v = n - 1;
    let Some(s) = greedy_star(h, n - 1, d) else {
        return true;
    };
    let mut g0: Vec<[usize; 3]> = h.clone();
    g0.extend(s.iter().map(|&(a, b)| sorted([v, a, b])));
    let Ok(g) = Hypergraph::from_edges(n, &g0) else {
        return true;
    }; // degree > 4 or n > 26: no filter
    let lim = StarLimits {
        covers: 65536,
        nodes: 20_000_000,
        incumbent: false,
        connected: true,
    };
    match star_move(&g, v, lim) {
        None => false,
        Some(r) => !r.exact || r.tau_h >= t || r.survivors == 0,
    }
}

fn sorted(mut e: [usize; 3]) -> [usize; 3] {
    e.sort();
    e
}

/// Candidate graphs -> exact class -> verifier once per class.
pub struct Sink {
    n: usize,
    t: usize,
    verdict: HashMap<Vec<u64>, bool>,
    pub tried: usize,
}
impl Sink {
    pub fn new(n: usize, t: usize) -> Self {
        Self {
            n,
            t,
            verdict: HashMap::new(),
            tried: 0,
        }
    }
    /// G = a linear graph whose last `new` edges are the attached ones (the rest is F7-free).
    fn add(&mut self, g: Graph, new: usize, found: &mut Found) {
        self.tried += 1;
        let masks: Vec<u32> = g
            .iter()
            .map(|e| e.iter().fold(0u32, |a, &v| a | 1 << v))
            .collect();
        let max_deg = degrees(&g, self.n).into_iter().max().unwrap_or(0);
        if max_deg <= 4 && self.n <= 26 {
            for k in 0..new {
                let i = g.len() - 1 - k;
                let others: Vec<u32> = masks
                    .iter()
                    .enumerate()
                    .filter(|(j, _)| *j != i)
                    .map(|(_, &m)| m)
                    .collect();
                if f7_with(&others, masks[i]) {
                    return;
                }
            }
        }
        let key = ffi::canon(self.n, &g);
        if self.verdict.contains_key(&key) {
            return;
        }
        let (ok, tt) = verify::hunt_ok(self.n, self.t, &g);
        if let Ok(tt) = tt {
            if tt < self.t {
                super::util::die(&format!(
                    "cover argument wrong: tau {tt} < {} for {g:?}",
                    self.t
                ));
            }
        }
        self.verdict.insert(key.clone(), ok);
        if ok {
            found.entry(key).or_insert(g);
        }
    }
}

/// Classes found so far: canonical form -> one graph.
pub type Found = HashMap<Vec<u64>, Graph>;

/// every star of d pairs on every H; returns (stars tried, finished before the deadline).
#[allow(clippy::too_many_arguments)]
pub fn attach(
    hs: &[Graph],
    n: usize,
    t: usize,
    d: usize,
    cap: usize,
    found: &mut Found,
    deadline: std::time::Instant,
) -> (usize, bool) {
    let mut sink = Sink::new(n, t);
    let v = n - 1;
    for h in hs {
        if std::time::Instant::now() > deadline {
            return (sink.tried, false);
        }
        if !h1_prefilter(h, n, d, t) {
            continue;
        }
        let cov = covers(h, n - 1, t - 1);
        let mut cands = Vec::new();
        stars(h, n - 1, d, &cov, cap, &mut |st| {
            let mut g = h.clone();
            g.extend(st.iter().map(|&(a, b)| sorted([v, a, b])));
            cands.push(g);
        });
        for g in cands {
            sink.add(g, d, found);
        }
    }
    (sink.tried, true)
}

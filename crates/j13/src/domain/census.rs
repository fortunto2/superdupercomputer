//! Exhaustive census of connected graphs in the progression-like class C:
//! linear 3-graphs, F7-free, every edge set S with e(S) <= |V(S)| - 2 (No3Reg follows: a 3-regular
//! S has e(S) = |V(S)|). Growth by one edge on 0/1/2 new vertices
//! from a single edge, exact dedup by individualisation-refinement, per graph tau, the number of
//! free vertices (in no minimum transversal) and the most witnesses of one non-adjacent pair.
//! No degree cap (the `Covers` search assumes max degree 4; census graphs can exceed it).
use super::hypergraph::f7_with;
use std::collections::HashSet;

pub type Edge = [u8; 3];

fn mask(e: &Edge) -> u32 {
    e.iter().fold(0, |m, &v| m | 1 << v)
}

/// A census graph with its statistics.
#[derive(Clone, Debug)]
pub struct Graph {
    pub n: usize,
    pub edges: Vec<Edge>,
    pub tau: usize,
    pub free: usize,
    pub maxwit: usize,
}

/// Children of (edges, n) by one new edge on 0, 1 or 2 new vertices, keeping linearity
/// (the old vertices of the new edge pairwise not in a common edge).
pub fn moves(edges: &[Edge], n: usize, mut f: impl FnMut(Vec<Edge>, usize)) {
    let mut adj = [0u32; 32];
    for e in edges {
        let m = mask(e);
        for &v in e {
            adj[v as usize] |= m;
        }
    }
    let add = |old: &[u8], j: usize, f: &mut dyn FnMut(Vec<Edge>, usize)| {
        let mut e = [0u8; 3];
        e[..old.len()].copy_from_slice(old);
        for (i, slot) in e[old.len()..].iter_mut().enumerate() {
            *slot = (n + i) as u8;
        }
        let mut g = edges.to_vec();
        g.push(e);
        f(g, n + j);
    };
    for a in 0..n as u8 {
        add(&[a], 2, &mut f);
        for b in a + 1..n as u8 {
            if adj[a as usize] >> b & 1 == 1 {
                continue;
            }
            add(&[a, b], 1, &mut f);
            for c in b + 1..n as u8 {
                if adj[a as usize] >> c & 1 == 1 || adj[b as usize] >> c & 1 == 1 {
                    continue;
                }
                add(&[a, b, c], 0, &mut f);
            }
        }
    }
}

/// Is the graph, whose edges but the last are known to be in C, in C? Checks only what the last
/// edge can break: an F7 through it, and e(S) <= |V(S)| - 2 for edge sets S containing it.
pub fn in_c_last(edges: &[Edge]) -> bool {
    let (last, rest) = edges.split_last().expect("nonempty");
    let ms: Vec<u32> = rest.iter().map(mask).collect();
    let lm = mask(last);
    if f7_with(&ms, lm) {
        return false;
    }
    // excess: |S| - |V(S)| <= -2 for every S containing `last`; brute force over subsets of the rest
    // restricted to edges meeting the closure is not needed for small m.
    let k = ms.len();
    assert!(k < 26, "census sizes only");
    for sub in 0u32..(1 << k) {
        let mut vs = lm;
        let mut s = sub;
        while s != 0 {
            vs |= ms[s.trailing_zeros() as usize];
            s &= s - 1;
        }
        if sub.count_ones() as i32 + 1 - vs.count_ones() as i32 > -2 {
            return false;
        }
    }
    true
}

/// tau and all minimum transversals (vertex masks), each once.
pub fn tau_sets(edges: &[Edge]) -> (usize, Vec<u32>) {
    let ms: Vec<u32> = edges.iter().map(mask).collect();
    if ms.is_empty() {
        return (0, vec![0]);
    }
    fn rec(ms: &[u32], t: u32, excl: u32, k: usize, out: &mut Vec<u32>) {
        let Some(&e) = ms.iter().find(|&&e| e & t == 0) else {
            out.push(t);
            return;
        };
        if k == 0 {
            return;
        }
        let mut cand = e & !excl;
        let mut ex = excl;
        while cand != 0 {
            let b = cand.isolate_lowest_one();
            rec(ms, t | b, ex, k - 1, out);
            ex |= b;
            cand ^= b;
        }
    }
    for t in 1..=ms.len() {
        let mut out = Vec::new();
        rec(&ms, 0, 0, t, &mut out);
        if !out.is_empty() {
            out.retain(|s| s.count_ones() as usize == t);
            return (t, out);
        }
    }
    unreachable!()
}

/// (tau, free vertices, most witnesses of a non-adjacent pair). A witness of {a,b} is a vertex c
/// outside it that lies in some tau-set but in none that meets {a,b}.
#[allow(clippy::needless_range_loop)]
pub fn stats(edges: &[Edge], n: usize) -> (usize, usize, usize) {
    let (t, ts) = tau_sets(edges);
    let mut co = vec![0u32; n]; // co[u] = vertices sharing a tau-set with u (u itself if covered)
    let mut cov = 0u32;
    for &s in &ts {
        cov |= s;
        let mut x = s;
        while x != 0 {
            co[x.trailing_zeros() as usize] |= s;
            x &= x - 1;
        }
    }
    let mut adj = vec![0u32; n];
    for e in edges {
        for &v in e {
            adj[v as usize] |= mask(e);
        }
    }
    let mut mw = 0;
    for a in 0..n {
        for b in a + 1..n {
            if adj[a] >> b & 1 == 1 {
                continue;
            }
            let w = (0..n)
                .filter(|&c| {
                    c != a
                        && c != b
                        && cov >> c & 1 == 1
                        && co[c] >> a & 1 == 0
                        && co[c] >> b & 1 == 0
                })
                .count();
            mw = mw.max(w);
        }
    }
    (t, n - cov.count_ones() as usize, mw)
}

/// Canonical form: colour refinement on vertices, then individualise the first
/// non-singleton cell, twin leaves of one edge branched once; the least relabelled edge list.
pub fn canon(edges: &[Edge], n: usize) -> Vec<Edge> {
    let mut inc = vec![Vec::new(); n];
    for (i, e) in edges.iter().enumerate() {
        for &v in e {
            inc[v as usize].push(i);
        }
    }
    let refine = |mut col: Vec<u32>| -> Vec<u32> {
        let mut k = {
            let mut s = col.clone();
            s.sort_unstable();
            s.dedup();
            s.len()
        };
        loop {
            let sig: Vec<(u32, Vec<[u32; 2]>)> = (0..n)
                .map(|v| {
                    let mut l: Vec<[u32; 2]> = inc[v]
                        .iter()
                        .map(|&i| {
                            let mut p = [0u32; 2];
                            let mut j = 0;
                            for &u in &edges[i] {
                                if u as usize != v {
                                    p[j] = col[u as usize];
                                    j += 1;
                                }
                            }
                            p.sort_unstable();
                            p
                        })
                        .collect();
                    l.sort_unstable();
                    (col[v], l)
                })
                .collect();
            let mut uniq = sig.clone();
            uniq.sort();
            uniq.dedup();
            col = sig
                .iter()
                .map(|s| uniq.binary_search(s).unwrap() as u32)
                .collect();
            if uniq.len() == k {
                return col;
            }
            k = uniq.len();
        }
    };
    fn search(
        col: Vec<u32>,
        n: usize,
        edges: &[Edge],
        inc: &[Vec<usize>],
        refine: &dyn Fn(Vec<u32>) -> Vec<u32>,
    ) -> Vec<Edge> {
        let col = refine(col);
        let mut cells: Vec<Vec<usize>> = vec![Vec::new(); n];
        for (v, &c) in col.iter().enumerate() {
            cells[c as usize].push(v);
        }
        let Some(c) = (0..n).find(|&c| cells[c].len() > 1) else {
            let mut out: Vec<Edge> = edges
                .iter()
                .map(|e| {
                    let mut r = e.map(|v| col[v as usize] as u8);
                    r.sort_unstable();
                    r
                })
                .collect();
            out.sort_unstable();
            return out;
        };
        let mut best: Option<Vec<Edge>> = None;
        let mut twins = HashSet::new();
        for &v in &cells[c] {
            if inc[v].len() == 1 && !twins.insert(inc[v][0]) {
                continue;
            }
            let mut c2: Vec<u32> = col.iter().map(|&x| 2 * x + 1).collect();
            c2[v] -= 1;
            let r = search(c2, n, edges, inc, refine);
            if best.as_ref().is_none_or(|b| r < *b) {
                best = Some(r);
            }
        }
        best.unwrap()
    }
    search(vec![0; n], n, edges, &inc, &refine)
}

/// One census level: every connected C graph with one more edge than the parents, n <= nmax,
/// up to isomorphism, with stats. Returns (children in C, children generated).
pub fn grow(parents: &[(Vec<Edge>, usize)], nmax: usize) -> (Vec<Graph>, usize) {
    let mut seen: HashSet<Vec<Edge>> = HashSet::new();
    let mut out = Vec::new();
    let mut gen = 0;
    for (edges, n) in parents {
        moves(edges, *n, |g, n2| {
            if n2 > nmax || g.len() + 2 > n2 {
                return;
            }
            gen += 1;
            let key = canon(&g, n2);
            if !seen.insert(key) {
                return;
            }
            if !in_c_last(&g) {
                return;
            }
            let (tau, free, maxwit) = stats(&g, n2);
            out.push(Graph {
                n: n2,
                edges: g,
                tau,
                free,
                maxwit,
            });
        });
    }
    (out, gen)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn loose_triangle_has_two_witnesses() {
        let t: Vec<Edge> = vec![[0, 1, 2], [2, 4, 5], [1, 3, 4]];
        let (tau, free, mw) = stats(&t, 6);
        assert_eq!((tau, free, mw), (2, 0, 2));
    }

    #[test]
    fn canon_is_label_free() {
        let a: Vec<Edge> = vec![[0, 1, 2], [2, 3, 4], [4, 5, 0]];
        let b: Vec<Edge> = vec![[5, 3, 1], [1, 0, 2], [2, 4, 5]];
        assert_eq!(canon(&a, 6), canon(&b, 6));
    }
}

//! Search tools on top of the public `sunflower` checker (49a): addable sets, k-out moves, best addition,
//! the labelled profile model.
use rayon::prelude::*;
use sunflower::{Family, Node};

pub mod profile;

/// rho(M) as f64 (for search objectives only, never for claims).
pub fn rho_f64(n: [[u64; 2]; 2]) -> f64 {
    let (n00, n01, n10, n11) = (
        n[0][0] as f64,
        n[0][1] as f64,
        n[1][0] as f64,
        n[1][1] as f64,
    );
    let t = n01 + n10;
    let d = n01 * n10 - n00 * n11;
    (t + (t * t - 4.0 * d).sqrt()) / 2.0
}

/// True if F ∪ {x} (x not in F) is still strongly sunflower-free, given F is.
/// Bad iff some (y, z) in F^2 makes (x, y, z) admissible on every bit (y = z covers y ⊂ x),
/// or x ⊂ y for some y in F (the triple (x, x, y)).
pub fn addable(f: &Family, x: u32) -> bool {
    conflict(f, x, &[]).is_none()
}

/// First conflict of x with F \ excl (excl = indices into f.masks): the indices of the one or
/// two members (y, z) in it (y = z for a comparable member), or None if x can be added.
pub fn conflict(f: &Family, x: u32, excl: &[u32]) -> Option<[u32; 2]> {
    let r = f.root();
    let top = f.nbits as i32 - 1;
    if let Some(y) = superset_hit(f, x, r, top, excl) {
        return Some([y, y]);
    }
    pair_hit(f, x, r, r, top, excl)
}

fn superset_hit(f: &Family, x: u32, n: Node, bit: i32, excl: &[u32]) -> Option<u32> {
    if bit < 0 {
        return (!excl.contains(&n.lo)).then_some(n.lo);
    }
    let (n0, n1) = f.split(n, bit as u32);
    n1.and_then(|n1| superset_hit(f, x, n1, bit - 1, excl))
        .or_else(|| {
            if (x >> bit) & 1 == 0 {
                n0.and_then(|n0| superset_hit(f, x, n0, bit - 1, excl))
            } else {
                None
            }
        })
}

fn pair_hit(f: &Family, x: u32, b: Node, c: Node, bit: i32, excl: &[u32]) -> Option<[u32; 2]> {
    if bit < 0 {
        // leaves are single masks (F is deduplicated)
        return (!excl.contains(&b.lo) && !excl.contains(&c.lo)).then_some([b.lo, c.lo]);
    }
    let bit_u = bit as u32;
    let (b0, b1) = f.split(b, bit_u);
    let (c0, c1) = f.split(c, bit_u);
    let go = |b: Option<Node>, c: Option<Node>| match (b, c) {
        (Some(b), Some(c)) => pair_hit(f, x, b, c, bit - 1, excl),
        _ => None,
    };
    if (x >> bit_u) & 1 == 1 {
        // patterns 100, 111
        go(b0, c0).or_else(|| go(b1, c1))
    } else {
        // patterns 000, 001, 010
        go(b0, c0).or_else(|| go(b0, c1)).or_else(|| go(b1, c0))
    }
}

/// k-out moves: (R, x) with x not in F, R a set of at most k member indices (sorted), such that
/// (F \ R) ∪ {x} is strongly SF. Bounded search tree: every conflict of x must lose a member, so
/// branch on the (at most two) members of the first conflict left; complete for |R| <= k.
/// Each x reports every R the tree reaches (supersets of a smaller R are not explored).
pub fn k_out(f: &Family, k: usize) -> Vec<(Vec<u32>, u32)> {
    k_out_range(f, k, 0, 1u64 << f.nbits)
}

/// k_out restricted to candidates x in [lo, hi) (pool jobs split the cube into ranges).
pub fn k_out_range(f: &Family, k: usize, lo: u64, hi: u64) -> Vec<(Vec<u32>, u32)> {
    let mut out: Vec<(Vec<u32>, u32)> = (lo..hi)
        .into_par_iter()
        .flat_map_iter(|x| {
            let x = x as u32;
            let mut v = Vec::new();
            if f.masks.binary_search(&x).is_err() {
                let mut r = Vec::new();
                hit_tree(f, x, k, &mut r, &mut v);
            }
            v.into_iter()
        })
        .collect();
    out.sort_unstable();
    out.dedup();
    out
}

fn hit_tree(f: &Family, x: u32, k: usize, r: &mut Vec<u32>, out: &mut Vec<(Vec<u32>, u32)>) {
    match conflict(f, x, r) {
        None => {
            let mut s = r.clone();
            s.sort_unstable();
            out.push((s, x));
        }
        Some([y, z]) => {
            if r.len() == k {
                return;
            }
            for m in if y == z { vec![y] } else { vec![y, z] } {
                r.push(m);
                hit_tree(f, x, k, r, out);
                r.pop();
            }
        }
    }
}

/// All x in [0, 2^nbits) \ F with F ∪ {x} strongly sunflower-free (parallel, exhaustive).
pub fn all_addable(f: &Family) -> Vec<u32> {
    let n: u64 = 1u64 << f.nbits;
    let mut out: Vec<u32> = (0..n)
        .into_par_iter()
        .filter_map(|x| {
            let x = x as u32;
            (f.masks.binary_search(&x).is_err() && addable(f, x)).then_some(x)
        })
        .collect();
    out.sort_unstable();
    out
}

/// Best subset S of `cands` (each addable to F alone) with F ∪ S strongly SF, maximising rho of the
/// port counts (exact branch and bound on the candidate conflict hypergraph: pairs tested against F,
/// triples of candidates tested directly). Returns (rho, S).
pub fn best_addition(f: &Family, cands: &[u32]) -> (f64, Vec<u32>) {
    // pair-compatible: b addable to F ∪ {a}
    let ok: Vec<Vec<bool>> = cands
        .par_iter()
        .map(|&a| {
            let mut m = f.masks.clone();
            m.push(a);
            let fa = Family::new(m, f.nbits);
            cands.iter().map(|&b| b != a && addable(&fa, b)).collect()
        })
        .collect();
    let tri = |a: u32, b: u32, c: u32| (a & b) == (a & c) && (a & b) == (b & c);
    let base = f.port_counts();
    let mut best = (rho_f64(base), Vec::new());
    fn rec(
        i: usize,
        cands: &[u32],
        ok: &[Vec<bool>],
        tri: &dyn Fn(u32, u32, u32) -> bool,
        cur: &mut Vec<usize>,
        ports: [[u64; 2]; 2],
        best: &mut (f64, Vec<u32>),
    ) {
        let n = cands.len();
        let r = rho_f64(ports);
        if r > best.0 + 1e-9 {
            *best = (r, cur.iter().map(|&j| cands[j]).collect());
        }
        // bound: all remaining pair-compatible with cur
        let mut up = ports;
        for j in i..n {
            if cur.iter().all(|&k| ok[k][j]) {
                up[(cands[j] & 1) as usize][((cands[j] >> 1) & 1) as usize] += 1;
            }
        }
        if i == n || rho_f64(up) <= best.0 + 1e-9 {
            return;
        }
        let x = cands[i];
        if cur.iter().all(|&k| ok[k][i])
            && !cur
                .iter()
                .enumerate()
                .any(|(p, &a)| cur[p + 1..].iter().any(|&b| tri(cands[a], cands[b], x)))
        {
            let mut np = ports;
            np[(x & 1) as usize][((x >> 1) & 1) as usize] += 1;
            cur.push(i);
            rec(i + 1, cands, ok, tri, cur, np, best);
            cur.pop();
        }
        rec(i + 1, cands, ok, tri, cur, ports, best);
    }
    let mut cur = Vec::new();
    rec(0, cands, &ok, &tri, &mut cur, base, &mut best);
    best
}

#[cfg(test)]
mod tests;

//! A 4-slice modulus for the conditional-moment (Jensen) form of Tomar's bound.
//!
//! The modulus is the 71-prime L_4S of Eriksson (AIRR ARR-2026-67SVA6J4588YQS5T), rebuilt from the paper's text only:
//! ten slice groups G (exponent a mod m_G, m_G = 4 n_G, H16 with m = 64) whose odd parts are pairwise coprime, and
//! 21 clusters of primes whose order p is a prime coprime to everything else. For a residue k and a slice r = a mod 4
//! the surviving exponents factor by CRT:
//!   |U_k ∩ (4Z + r)| = prod_G |S^G_r(k)| * prod_p s_p(k),
//! and the pairs with a = a' mod g (g | P_base) factor the same way:
//!   S_{k,g} / P^2 = 1/16 sum_{r,r'} prod_G C^G_{r,r'}(gcd(g, m_G)) / n_G^2 * prod_p (s_p/p)^2,
//! with C^G_{r,r'}(d) = #{x in S_r, y in S_r' : x = y mod d}. So a group's state only needs s_r and C(d) for the
//! divisors d it can meet; those are kept as exact integers, keyed and counted.
//!
//! States are built prime by prime: a prime q of order e removes the class a = log_2 k mod e for the e residues k in
//! <2> mod q and nothing for the other q - e. Rotating a by a multiple of 4 maps the option set to itself and keeps
//! s_r and C(d), so masks are kept up to that rotation.
use rayon::prelude::*;
use serde::Serialize;
use std::collections::HashMap;

/// (n_G, m_G, primes, coprime): a coprime group's order shares only 4 with P_base, so only d | 4 is needed
pub const GROUPS: [(u64, u64, &[u64], bool); 10] = [
    (16, 64, &[3, 5, 17, 257, 641], false),
    (9, 36, &[7, 13, 73, 19, 37, 109], false),
    (25, 100, &[31, 11, 41, 601, 251], false),
    (7, 28, &[127, 43, 29, 113], false),
    (11, 44, &[23, 89, 683, 397, 2113], false),
    (13, 52, &[8191, 2731, 53, 157, 1613], false),
    (17, 68, &[131071, 43691, 137, 953], false),
    (19, 76, &[524287, 229, 457], true),
    (23, 92, &[47, 178481, 277], true),
    (47, 188, &[2351, 4513, 283], true),
];

/// primes whose order is a prime p coprime to the base period (21 clusters by p)
pub const CLUSTER_PRIMES: [u64; 28] = [
    233, 1103, 2089, 223, 13367, 431, 9719, 6361, 439, 2687, 167, 11447, 3391, 263, 359, 1433, 383,
    1399, 479, 1913, 5737, 503, 719, 839, 863, 3449, 887, 983,
];

/// P_base = 64 * 9 * 25 * 7 * 11 * 13 * 17
pub const P_BASE: u64 = 245_044_800;

pub fn all_primes() -> Vec<u64> {
    Spec::l4s().primes()
}

/// A modulus of this shape: slice groups (n, m = 4n or a multiple of 4, primes, coprime) and cluster primes.
/// `l4s()` is the 71-prime one; small ones are for the brute-force check.
#[derive(Clone, Debug, serde::Deserialize, Serialize)]
pub struct Spec {
    pub groups: Vec<(u64, u64, Vec<u64>, bool)>,
    pub clusters: Vec<u64>,
}

impl Spec {
    pub fn l4s() -> Spec {
        Spec {
            groups: GROUPS
                .iter()
                .map(|&(n, m, ps, c)| (n, m, ps.to_vec(), c))
                .collect(),
            clusters: CLUSTER_PRIMES.to_vec(),
        }
    }
    pub fn primes(&self) -> Vec<u64> {
        let mut v: Vec<u64> = self
            .groups
            .iter()
            .flat_map(|g| g.2.iter().copied())
            .collect();
        v.extend(&self.clusters);
        v.sort_unstable();
        v
    }
}

pub fn ord(q: u64) -> u64 {
    let small = crate::r0::primes_below(1 << 12);
    crate::r0::ord2(q, &small)
}

pub fn divisors(n: u64) -> Vec<u64> {
    (1..=n).filter(|d| n.is_multiple_of(*d)).collect()
}

/// the divisors d of m_G a g | P_base can give: all of them, or 1, 2, 4 for a coprime group
pub fn group_ds(sp: &Spec, i: usize) -> Vec<u64> {
    let (_, m, _, cop) = sp.groups[i];
    if cop {
        vec![1, 2, 4]
    } else {
        divisors(m)
    }
}

type Mask = [u64; 3];

fn bit(m: &Mask, a: usize) -> bool {
    m[a / 64] >> (a % 64) & 1 == 1
}

fn rotate(x: &Mask, t: usize, m: usize) -> Mask {
    let mut r = [0u64; 3];
    for a in 0..m {
        if bit(x, a) {
            let b = (a + t) % m;
            r[b / 64] |= 1 << (b % 64);
        }
    }
    r
}

fn canon(x: &Mask, m: usize) -> Mask {
    if m > 128 {
        return (0..m).step_by(4).map(|t| rotate(x, t, m)).min().unwrap();
    }
    let v = x[0] as u128 | (x[1] as u128) << 64;
    let full = if m == 128 {
        u128::MAX
    } else {
        (1u128 << m) - 1
    };
    let mut best = v;
    for t in (4..m).step_by(4) {
        let r = ((v << t) | (v >> (m - t))) & full;
        best = best.min(r);
    }
    [best as u64, (best >> 64) as u64, 0]
}

/// One state of a group: how many residues k (mod the product of its primes) have it, |S_r|, and C_{r,r'}(d) for
/// each d of `group_ds` (row-major 4x4).
#[derive(Clone, Debug, Serialize)]
pub struct GState {
    pub cnt: u128,
    pub s: [u32; 4],
    pub c: Vec<[u32; 16]>,
}

pub fn group_states(sp: &Spec, i: usize) -> Vec<GState> {
    let (_, m, ref primes, _) = sp.groups[i];
    let m = m as usize;
    let mut full = [0u64; 3];
    for a in 0..m {
        full[a / 64] |= 1 << (a % 64);
    }
    let mut cur: HashMap<Mask, u128> = HashMap::from([(full, 1u128)]);
    for &q in primes.iter() {
        let e = ord(q) as usize;
        assert_eq!(m % e, 0, "order {e} of {q} does not divide {m}");
        let rm: Vec<Mask> = (0..e)
            .map(|c| {
                let mut r = [0u64; 3];
                for a in (c..m).step_by(e) {
                    r[a / 64] |= 1 << (a % 64);
                }
                r
            })
            .collect();
        let mut next: HashMap<Mask, u128> = HashMap::new();
        for (x, &n) in &cur {
            *next.entry(*x).or_default() += n * (q as u128 - e as u128);
            for r in &rm {
                let y = [x[0] & !r[0], x[1] & !r[1], x[2] & !r[2]];
                *next.entry(canon(&y, m)).or_default() += n;
            }
        }
        cur = next;
    }
    let ds = group_ds(sp, i);
    let mut by_key: HashMap<(Vec<u32>, Vec<[u32; 16]>), u128> = HashMap::new();
    for (x, n) in cur {
        let mut s = [0u32; 4];
        for a in 0..m {
            if bit(&x, a) {
                s[a % 4] += 1;
            }
        }
        let c: Vec<[u32; 16]> = ds
            .iter()
            .map(|&d| {
                let d = d as usize;
                let mut h = vec![[0u32; 4]; d];
                for a in 0..m {
                    if bit(&x, a) {
                        h[a % d][a % 4] += 1;
                    }
                }
                let mut cc = [0u32; 16];
                for hu in &h {
                    for r in 0..4 {
                        for r2 in 0..4 {
                            cc[4 * r + r2] += hu[r] * hu[r2];
                        }
                    }
                }
                cc
            })
            .collect();
        *by_key.entry((s.to_vec(), c)).or_default() += n;
    }
    let mut v: Vec<GState> = by_key
        .into_iter()
        .map(|((s, c), cnt)| GState {
            cnt,
            s: [s[0], s[1], s[2], s[3]],
            c,
        })
        .collect();
    v.sort_by(|a, b| (a.s, &a.c).cmp(&(b.s, &b.c)));
    v
}

/// Cluster p: the distribution of s_p = p - #(removed classes) over k mod the product of its primes, as
/// (s_p, count). Each prime removes a uniform class for p of its q residues.
pub fn cluster_dists(sp: &Spec) -> Vec<(u64, Vec<(u64, u128)>)> {
    let mut by_p: std::collections::BTreeMap<u64, Vec<u64>> = Default::default();
    for &q in &sp.clusters {
        by_p.entry(ord(q)).or_default().push(q);
    }
    by_p.into_iter()
        .map(|(p, qs)| {
            // state: number of distinct removed classes; counts are exact (classes are symmetric)
            let mut d: Vec<u128> = vec![1];
            for &q in &qs {
                let mut nd = vec![0u128; d.len() + 1];
                for (r, &n) in d.iter().enumerate() {
                    nd[r] += n * (q - p) as u128 + n * r as u128;
                    nd[r + 1] += n * (p as u128 - r as u128);
                }
                d = nd;
            }
            (
                p,
                d.iter()
                    .enumerate()
                    .filter(|(_, &n)| n > 0)
                    .map(|(r, &n)| (p - r as u64, n))
                    .collect(),
            )
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn orders_and_moments() {
        assert_eq!(all_primes().len(), 71);
        assert_eq!(P_BASE, 64 * 9 * 25 * 7 * 11 * 13 * 17);
        // a small group: counts sum to the product of its primes, E[|S_r|/n] = prod (1 - 1/q) over its primes
        let st = group_states(&Spec::l4s(), 7);
        let tot: u128 = st.iter().map(|s| s.cnt).sum();
        assert_eq!(tot, 524287 * 229 * 457);
    }
}

/// m_p for a prime order p coprime to P_base: the number of primes of the modulus whose order p divides
pub fn coprime_orders() -> Vec<(u64, u64)> {
    let ords: Vec<u64> = all_primes().iter().map(|&q| ord(q)).collect();
    let mut ps: Vec<u64> = ords
        .iter()
        .flat_map(|&e| {
            crate::r0::primes_below(e as usize + 1)
                .into_iter()
                .filter(move |p| e % p == 0)
        })
        .filter(|p| !P_BASE.is_multiple_of(*p))
        .collect();
    ps.sort_unstable();
    ps.dedup();
    ps.into_iter()
        .map(|p| (p, ords.iter().filter(|&&e| e % p == 0).count() as u64))
        .collect()
}

/// Class-alpha weights by g = gcd(e_m, P_base), from the DP states w (lcm L -> sum f(m)): B_g = sum w g / L and
/// B_g^eff with the folding factor prod_{p | L, p coprime order} p / (p - m_p) (upper values, rounded up).
#[derive(Clone, Debug, serde::Deserialize, Serialize)]
pub struct Bg {
    pub g: u64,
    pub b: f64,
    pub b_eff: f64,
}

pub fn class_a_bg(w: &std::collections::BTreeMap<u64, (f64, f64)>) -> Vec<Bg> {
    let cops = coprime_orders();
    let mut by: std::collections::BTreeMap<u64, (f64, f64)> = divisors(P_BASE)
        .into_iter()
        .map(|g| (g, (0.0, 0.0)))
        .collect();
    for (&l, &(_, hi)) in w {
        let g = crate::tails::gcd(l, P_BASE);
        let mut mult = 1.0f64;
        for &(p, mp) in &cops {
            if l.is_multiple_of(p) {
                mult = ((mult * p as f64).next_up() / (p - mp) as f64).next_up();
            }
        }
        let v = ((hi * g as f64).next_up() / l as f64).next_up();
        let e = by.get_mut(&g).unwrap();
        e.0 = (e.0 + v).next_up();
        e.1 = (e.1 + (v * mult).next_up()).next_up();
    }
    by.into_iter()
        .map(|(g, (b, b_eff))| Bg { g, b, b_eff })
        .collect()
}

/// Upper bounds for retained class-(b) terms with B primes q < y (coprime to the modulus, ord t_q > h): m = m_A q with m_A a kept DP
/// state of lcm L, e_m = lcm(L, t), gcd(e_m, P_base) = lcm(gcd(L, P_base), gcd(t, P_base)) and
/// 1/lcm(L, t) = (1/(L t)) sum_{d | gcd(L, t)} phi(d). The folding factor of lcm(L, t) is bounded by mult(L) mult(t).
/// Returns B_g^beta (upper) in the order of divisors(P_BASE).
pub fn class_b_bg(
    w: &std::collections::BTreeMap<u64, (f64, f64)>,
    y: u64,
    h: u64,
    lmax: u64,
) -> Vec<f64> {
    use crate::r0up::{divisors_spf, phi_spf, spf_table};
    let gs = divisors(P_BASE);
    let gi: HashMap<u64, usize> = gs.iter().enumerate().map(|(i, &g)| (g, i)).collect();
    let cops = coprime_orders();
    let mult = |l: u64| -> f64 {
        let mut m = 1.0f64;
        for &(p, mp) in &cops {
            if l.is_multiple_of(p) {
                m = ((m * p as f64).next_up() / (p - mp) as f64).next_up();
            }
        }
        m
    };
    let spf = spf_table(lmax.max(y) as usize);
    // W[d] = [(index of gcd(L, P_base), sum of w mult(L) / L over L with d | L)]
    let mut wd: HashMap<u32, HashMap<u16, f64>> = HashMap::new();
    for (&l, &(_, hi)) in w {
        let hidx = gi[&crate::tails::gcd(l, P_BASE)] as u16;
        let v = (hi * mult(l)).next_up() / l as f64;
        let v = v.next_up();
        for d in divisors_spf(l as usize, &spf) {
            let e = wd.entry(d as u32).or_default().entry(hidx).or_default();
            *e = (*e + v).next_up();
        }
    }
    let wd: HashMap<u32, Vec<(u16, f64)>> = wd
        .into_iter()
        .map(|(d, m)| (d, m.into_iter().collect()))
        .collect();
    let ell = all_primes();
    let small = crate::r0::primes_below(((y as f64).sqrt() as usize + 2).max(64));
    let qs: Vec<u64> = crate::r0::primes_below(y as usize)
        .into_iter()
        .filter(|&q| q > 2 && !ell.contains(&q))
        .collect();
    qs.par_iter()
        .fold(
            || vec![0.0f64; gs.len()],
            |mut acc, &q| {
                let t = crate::r0::ord2(q, &small);
                if t <= h {
                    return acc;
                }
                let tp = crate::tails::gcd(t, P_BASE);
                let fq = (1.0 / (q - 2) as f64).next_up();
                let base = (fq * mult(t)).next_up() / t as f64;
                let base = base.next_up();
                for d in divisors_spf(t as usize, &spf) {
                    let Some(list) = wd.get(&(d as u32)) else {
                        continue;
                    };
                    let pd = (base * phi_spf(d, &spf) as f64).next_up();
                    for &(hidx, val) in list {
                        let hh = gs[hidx as usize];
                        let g = hh / crate::tails::gcd(hh, tp) * tp;
                        let k = gi[&g];
                        acc[k] = (acc[k] + ((pd * val).next_up() * g as f64).next_up()).next_up();
                    }
                }
                acc
            },
        )
        .reduce(
            || vec![0.0f64; gs.len()],
            |a, b| a.iter().zip(&b).map(|(x, y)| (x + y).next_up()).collect(),
        )
}

// ---------------------------------------------------------------------------------------------------------------
// The bound: cells over the product of the group states (merged by a kd-tree on the slice vector, Jensen), crossed
// with bins of the clusters, evaluated with Pintz's index j per cell.

/// symmetric 4x4 as 10 entries (r <= r'), with the multiplicity 1 or 2 in the full sum over (r, r')
const SYM: [(usize, usize, f64); 10] = [
    (0, 0, 1.0),
    (0, 1, 2.0),
    (0, 2, 2.0),
    (0, 3, 2.0),
    (1, 1, 1.0),
    (1, 2, 2.0),
    (1, 3, 2.0),
    (2, 2, 1.0),
    (2, 3, 2.0),
    (3, 3, 1.0),
];

#[derive(Clone, Debug, serde::Deserialize, Serialize)]
pub struct RunIn {
    /// group indices into GROUPS, in processing order (all ten)
    pub order: Vec<usize>,
    /// maximum cells per merge
    pub cells: usize,
    /// cells kept after the last merge (before the exact last group); they carry only the 9-divisor contraction V
    #[serde(default)]
    pub cells_last: Option<usize>,
    /// cluster bins
    pub kc: usize,
    /// effective weights for retained classes (a) and (b) for g | P_base (b_eff used)
    pub bg: Vec<Bg>,
    /// linear tail: every part of the coprime R0 not in bg (upper bound)
    pub theta: f64,
    /// upper bound for the twin-prime constant C_0
    pub c0: f64,
    /// the modulus (default: L_4S)
    #[serde(default)]
    pub spec: Option<Spec>,
    /// write the final cells (after the last merge) to DUMP.bin + DUMP.json, for an independent evaluator
    #[serde(default)]
    pub dump: Option<String>,
}

#[derive(Clone, Debug, Serialize)]
pub struct RunOut {
    pub d: f64,
    pub e_a: f64,
    pub e_q_pquad: f64,
    pub p_lin: f64,
    pub p_quad: f64,
    pub base_cells: usize,
    pub cop_bins: usize,
    pub seconds: f64,
}

/// Cells in mass form: every stored value is (cell probability) x (conditional mean), so a merge is a plain sum
/// and a product with a group state is a plain product. Directed rounding: s is kept as a lower and an upper
/// value (A needs the lower, the theta s term of B the upper), the collision tensors only as upper values.
/// State inputs use directed steps. Merge products and sums use nearest rounding followed by
/// outward widening (romanoff-c45 v1.4.0, certs/c45-lower/METHOD.md §7). p (nearest) only steers the kd-tree.
struct Cells {
    p: Vec<f64>,
    slo: Vec<[f64; 4]>,
    shi: Vec<[f64; 4]>,
    /// cells x width (keys x 10, or the last group's divisors x 10 after the final merge)
    t: Vec<f64>,
}

/// a bound above the unit roundoff 2^-53, for a-priori error bounds: a recursive sum of N nonnegative terms,
/// each a product of k nonnegative floats, is within (N + k) U of the exact value (relative)
const U: f64 = 1.2e-16;

fn widen_up(x: f64, n: f64) -> f64 {
    up(x * up(1.0 + (n + 8.0) * U))
}
fn widen_dn(x: f64, n: f64) -> f64 {
    dn(x * dn(1.0 - (n + 8.0) * U))
}

fn dn(x: f64) -> f64 {
    x.next_down()
}
fn up(x: f64) -> f64 {
    x.next_up()
}

/// lower and upper f64 bounds of a u128
fn lohi(x: u128) -> (f64, f64) {
    let f = x as f64;
    if f as u128 == x && f < 9.0e15 {
        (f, f)
    } else {
        (dn(f), up(f))
    }
}

/// per state of a group: probability x slice factor (lower, upper) and probability x collision factor (upper)
struct StateF {
    p: f64,
    slo: [f64; 4],
    shi: [f64; 4],
    chi: Vec<[f64; 10]>,
}

fn state_factors(st: &[GState], n: u64, tot: u128) -> Vec<StateF> {
    let (tlo, thi) = lohi(tot);
    let nn = (n * n) as f64;
    st.iter()
        .map(|s| {
            let (clo, chi) = lohi(s.cnt);
            let (plo, phi) = (dn(clo / thi), up(chi / tlo));
            let mut slo = [0.0; 4];
            let mut shi = [0.0; 4];
            for r in 0..4 {
                slo[r] = dn(plo * dn(s.s[r] as f64 / n as f64));
                shi[r] = up(phi * up(s.s[r] as f64 / n as f64));
            }
            let chi_v =
                s.c.iter()
                    .map(|cm| {
                        let mut v = [0.0; 10];
                        for (e, &(r, r2, _)) in SYM.iter().enumerate() {
                            v[e] = up(phi * up(cm[4 * r + r2] as f64 / nn));
                        }
                        v
                    })
                    .collect();
            StateF {
                p: s.cnt as f64 / tot as f64,
                slo,
                shi,
                chi: chi_v,
            }
        })
        .collect()
}

/// kd-tree on the points (weights p) to at most `m` leaves: split the leaf with the largest weighted sum of squares
/// along its widest-variance coordinate at the count median. Returns the leaf of each point.
fn kd_leaves(x: &[[f32; 4]], p: &[f64], m: usize) -> (Vec<u32>, usize) {
    let n = x.len();
    let mut idx: Vec<u32> = (0..n as u32).collect();
    let sse = |ids: &[u32]| -> (f64, usize) {
        let (mut w, mut s1, mut s2) = (0.0f64, [0.0f64; 4], [0.0f64; 4]);
        for &i in ids {
            let (pi, xi) = (p[i as usize], x[i as usize]);
            w += pi;
            for k in 0..4 {
                s1[k] += pi * xi[k] as f64;
                s2[k] += pi * (xi[k] as f64) * (xi[k] as f64);
            }
        }
        let v: Vec<f64> = (0..4)
            .map(|k| {
                if w > 0.0 {
                    s2[k] - s1[k] * s1[k] / w
                } else {
                    0.0
                }
            })
            .collect();
        let k = (0..4).max_by(|&a, &b| v[a].total_cmp(&v[b])).unwrap();
        (v.iter().sum(), k)
    };
    // leaves as ranges of idx
    let mut heap = std::collections::BinaryHeap::new();
    let (e, k) = sse(&idx);
    heap.push((ordered(e), 0usize, n, k));
    let mut done: Vec<(usize, usize)> = Vec::new();
    while heap.len() + done.len() < m {
        let Some((_, lo, hi, k)) = heap.pop() else {
            break;
        };
        if hi - lo < 2 {
            done.push((lo, hi));
            continue;
        }
        let mid = (hi - lo) / 2;
        idx[lo..hi]
            .select_nth_unstable_by(mid, |&a, &b| x[a as usize][k].total_cmp(&x[b as usize][k]));
        for (a, b) in [(lo, lo + mid), (lo + mid, hi)] {
            let (e, k) = sse(&idx[a..b]);
            heap.push((ordered(e), a, b, k));
        }
    }
    done.extend(heap.into_iter().map(|(_, lo, hi, _)| (lo, hi)));
    let mut leaf = vec![0u32; n];
    for (j, &(lo, hi)) in done.iter().enumerate() {
        for &i in &idx[lo..hi] {
            leaf[i as usize] = j as u32;
        }
    }
    (leaf, done.len())
}

fn ordered(e: f64) -> u64 {
    // nonnegative f64 orders like its bits
    e.max(0.0).to_bits()
}

/// per-group divisor index of each g | P_base
fn d_index(sp: &Spec, gs: &[u64]) -> Vec<Vec<usize>> {
    (0..sp.groups.len())
        .map(|i| {
            let ds = group_ds(sp, i);
            let m = if sp.groups[i].3 { 4 } else { sp.groups[i].1 };
            gs.iter()
                .map(|&g| {
                    ds.iter()
                        .position(|&d| d == crate::tails::gcd(g, m))
                        .unwrap()
                })
                .collect()
        })
        .collect()
}

pub fn run(inp: &RunIn) -> RunOut {
    let t0 = std::time::Instant::now();
    let gs: Vec<u64> = inp.bg.iter().map(|b| b.g).collect();
    let spec = inp.spec.clone().unwrap_or_else(Spec::l4s);
    let sp = &spec;
    let mut ord_check = inp.order.clone();
    ord_check.sort_unstable();
    assert_eq!(
        ord_check,
        (0..sp.groups.len()).collect::<Vec<_>>(),
        "order must be a permutation of the groups"
    );
    let mut pbase = 1u64;
    for g in sp.groups.iter().filter(|g| !g.3) {
        pbase = pbase / crate::tails::gcd(pbase, g.1) * g.1;
    }
    for (p, _) in cluster_dists(sp) {
        assert!(
            crate::r0::primes_below(p as usize + 1).last() == Some(&p),
            "cluster order {p} not prime"
        );
        assert_eq!(
            crate::tails::gcd(p, pbase),
            1,
            "cluster order {p} meets P_base"
        );
    }
    assert!(
        inp.bg.iter().all(|b| pbase.is_multiple_of(b.g)),
        "every tracked g must divide P_base"
    );
    let di = d_index(sp, &gs);
    let primes = sp.primes();
    let (mut plin_lo, mut pquad_hi) = (1.0f64, 1.0f64);
    for &q in &primes {
        plin_lo = dn(plin_lo * dn(q as f64 / (q - 1) as f64));
        pquad_hi = up(pquad_hi * up(q as f64 / (q - 2) as f64));
    }
    let (ln2_lo, ln2_hi) = (dn(std::f64::consts::LN_2), up(std::f64::consts::LN_2));
    let ka = dn(plin_lo / ln2_hi);
    let kb = up(up(up(8.0 * inp.c0) * pquad_hi) / dn(ln2_lo * ln2_lo));
    let theta = inp.theta;
    let mut cells = Cells {
        p: vec![1.0],
        slo: vec![[1.0; 4]],
        shi: vec![[1.0; 4]],
        t: vec![1.0; 10],
    };
    let mut key_of_g: Vec<usize> = vec![0; gs.len()];
    let mut nkeys = 1usize;
    let last = *inp.order.last().unwrap();
    let nd_last = group_ds(sp, last).len();
    let mut v_mode = false;
    for (step, &gi) in inp.order[..inp.order.len() - 1].iter().enumerate() {
        let final_merge = step == inp.order.len() - 2;
        let m_cells = if final_merge {
            inp.cells_last.unwrap_or(inp.cells)
        } else {
            inp.cells
        };
        let st = group_states(sp, gi);
        let (n, _, ref ps, _) = sp.groups[gi];
        let tot: u128 = ps.iter().map(|&q| q as u128).product();
        let sf = state_factors(&st, n, tot);
        let mut map: HashMap<(usize, usize), usize> = HashMap::new();
        let mut parent: Vec<(usize, usize)> = Vec::new();
        for j in 0..gs.len() {
            let k = (key_of_g[j], di[gi][j]);
            let id = *map.entry(k).or_insert_with(|| {
                parent.push(k);
                parent.len() - 1
            });
            key_of_g[j] = id;
        }
        let nk2 = parent.len();
        let nc = cells.p.len();
        let ns_ = st.len();
        let ncand = nc * ns_;
        // approximate normalized slice vector of a candidate (kd-tree only)
        let cand_x = |c: usize, j: usize| -> [f64; 4] {
            let w = cells.p[c] * sf[j].p;
            std::array::from_fn(|r| cells.slo[c][r] * sf[j].slo[r] / w)
        };
        let (leaf, nl) = if ncand <= m_cells {
            ((0..ncand as u32).collect::<Vec<u32>>(), ncand)
        } else {
            let x: Vec<[f32; 4]> = (0..ncand)
                .map(|i| {
                    let v = cand_x(i / ns_, i % ns_);
                    [v[0] as f32, v[1] as f32, v[2] as f32, v[3] as f32]
                })
                .collect();
            let w: Vec<f64> = (0..ncand)
                .map(|i| cells.p[i / ns_] * sf[i % ns_].p)
                .collect();
            kd_leaves(&x, &w, m_cells)
        };
        let width = if final_merge { nd_last * 10 } else { nk2 * 10 };
        let ulist: Vec<(usize, usize, f64)> = if final_merge {
            let mut u: HashMap<(usize, usize), f64> = HashMap::new();
            for (j, b) in inp.bg.iter().enumerate() {
                let e = u.entry((key_of_g[j], di[last][j])).or_default();
                *e = up(*e + b.b_eff);
            }
            let mut v: Vec<_> = u.into_iter().map(|((k, d), x)| (k, d, x)).collect();
            v.sort_by_key(|x| (x.0, x.1));
            v
        } else {
            vec![]
        };
        let mut np = vec![0.0f64; nl];
        let mut nslo = vec![[0.0f64; 4]; nl];
        let mut nshi = vec![[0.0f64; 4]; nl];
        let mut nt = vec![0.0f64; nl * width];
        let mut nterm = vec![0.0f64; nl];
        for (i, &leaf_id) in leaf.iter().enumerate() {
            let (c, j) = (i / ns_, i % ns_);
            let l = leaf_id as usize;
            np[l] += cells.p[c] * sf[j].p;
            nterm[l] += 1.0;
            for r in 0..4 {
                nslo[l][r] += cells.slo[c][r] * sf[j].slo[r];
                nshi[l][r] += cells.shi[c][r] * sf[j].shi[r];
            }
            let tc = &cells.t[c * nkeys * 10..(c + 1) * nkeys * 10];
            let out = &mut nt[l * width..(l + 1) * width];
            if final_merge {
                for &(k2, dl, u) in &ulist {
                    let (k1, dix) = parent[k2];
                    let ch = &sf[j].chi[dix];
                    for e in 0..10 {
                        out[dl * 10 + e] += u * tc[k1 * 10 + e] * ch[e];
                    }
                }
            } else {
                for (k2, &(k1, dix)) in parent.iter().enumerate() {
                    let ch = &sf[j].chi[dix];
                    for e in 0..10 {
                        out[k2 * 10 + e] += tc[k1 * 10 + e] * ch[e];
                    }
                }
            }
        }
        // outward: a leaf value is a recursive sum of nterm nonnegative products of at most 3 factors (and, at the
        // final merge, of up to |ulist| such sums per entry: that count is added)
        let extra = if final_merge { ulist.len() as f64 } else { 0.0 };
        for l in 0..nl {
            let n = nterm[l] + extra;
            for r in 0..4 {
                nslo[l][r] = widen_dn(nslo[l][r], n);
                nshi[l][r] = widen_up(nshi[l][r], n);
            }
            for e in &mut nt[l * width..(l + 1) * width] {
                *e = widen_up(*e, n * (1.0 + extra));
            }
        }
        cells = Cells {
            p: np,
            slo: nslo,
            shi: nshi,
            t: nt,
        };
        nkeys = nk2;
        v_mode = final_merge;
        eprintln!(
            "group H{n}: {} states, {} candidates -> {} cells, {} keys ({:.1} s)",
            st.len(),
            ncand,
            nl,
            nkeys,
            t0.elapsed().as_secs_f64()
        );
    }
    // the last group, exact: per cell V (mass x sum_g b(g) T), then every state
    let st = group_states(sp, last);
    let (n, _, ref ps, _) = sp.groups[last];
    let tot: u128 = ps.iter().map(|&q| q as u128).product();
    let sf = state_factors(&st, n, tot);
    let nd = group_ds(sp, last).len();
    // clusters in mass form: (w nearest, w c0 lower, w c0 upper, w c1 upper), merged by c0 into kc bins
    let mut bins: Vec<(f64, f64, f64, f64)> = vec![(1.0, 1.0, 1.0, 1.0)];
    for (p, dist) in cluster_dists(sp) {
        let tot: u128 = dist.iter().map(|x| x.1).sum();
        let (tlo, thi) = lohi(tot);
        let mut nb = Vec::new();
        for &(w, a0, a1, b1) in &bins {
            for &(spv, cnt) in &dist {
                let (clo, chi) = lohi(cnt);
                let (wlo, whi) = (dn(clo / thi), up(chi / tlo));
                let (xlo, xhi) = (dn(spv as f64 / p as f64), up(spv as f64 / p as f64));
                nb.push((
                    w * cnt as f64 / tot as f64,
                    dn(a0 * dn(wlo * xlo)),
                    up(a1 * up(whi * xhi)),
                    up(b1 * up(whi * up(xhi * xhi))),
                ));
            }
        }
        if nb.len() > inp.kc {
            nb.sort_by(|a, b| (a.1 / a.0).total_cmp(&(b.1 / b.0)));
            let wsum: f64 = nb.iter().map(|x| x.0).sum();
            let mut merged = vec![(0.0, 0.0, 0.0, 0.0); inp.kc];
            let mut cum = 0.0;
            for &(w, a0, a1, b1) in &nb {
                let k = (((cum + w / 2.0) / wsum) * inp.kc as f64)
                    .floor()
                    .min(inp.kc as f64 - 1.0) as usize;
                cum += w;
                let m = &mut merged[k];
                m.0 += w;
                m.1 = dn(m.1 + a0);
                m.2 = up(m.2 + a1);
                m.3 = up(m.3 + b1);
            }
            nb = merged.into_iter().filter(|m| m.0 > 0.0).collect();
        }
        bins = nb;
    }
    let jmax: Vec<(f64, f64)> = (0..4096)
        .map(|j| {
            let j = (j + 1) as f64;
            (dn(2.0 / (j + 1.0)), up(1.0 / (j * (j + 1.0))))
        })
        .collect();
    // phi lower bound from a lower a and an upper b: fl(fl(c1 a) - fl(c2 b)) and the correction are within 3 u (c1 a + c2 b) of
    // c1 a - c2 b; the max over j of G_j is >= 0 (G_j -> 0+ as j grows), so 0 is a valid floor
    let phi = |a: f64, b: f64| -> f64 {
        let j0 = (b / a.max(1e-300)).floor().max(1.0) as usize;
        let mut best = 0.0f64;
        for j in j0.saturating_sub(1).max(1)..=(j0 + 2).min(jmax.len()) {
            let (c1, c2) = jmax[j - 1];
            let (t1, t2) = (c1 * a, c2 * b);
            best = best.max(t1 - t2 - 4.0 * U * (t1 + t2));
        }
        best
    };
    if let Some(path) = &inp.dump {
        assert!(v_mode, "dump needs at least two groups");
        let mut buf: Vec<u8> = Vec::with_capacity(cells.p.len() * (9 + nd * 10) * 8);
        for c in 0..cells.p.len() {
            let mut row = vec![cells.p[c]];
            row.extend_from_slice(&cells.slo[c]);
            row.extend_from_slice(&cells.shi[c]);
            row.extend_from_slice(&cells.t[c * nd * 10..(c + 1) * nd * 10]);
            for x in row {
                buf.extend_from_slice(&x.to_le_bytes());
            }
        }
        std::fs::write(format!("{path}.bin"), &buf).expect("dump bin");
        let meta = serde_json::json!({
            "format": "per cell, little-endian f64: p (nearest, unused by the bound), s_lo[4], s_hi[4], V[nd][10]; \
                       all in mass form (cell probability x conditional mean); s_r = prod over processed groups of |S_r|/n_G, \
                       V[d][e] = upper bound of mass x sum_g b_eff(g) prod_G C^G_{r,r'}(gcd(g, m_G))/n_G^2 for the entry e = (r, r') \
                       of SYM, restricted to the g with gcd(g, m_last) = d",
            "ncells": cells.p.len(), "nd": nd, "ds": group_ds(sp, last), "sym": SYM.iter().map(|x| [x.0 as f64, x.1 as f64, x.2]).collect::<Vec<_>>(),
            "order": inp.order, "last_group": last, "kc": inp.kc, "theta": theta, "c0": inp.c0,
        });
        std::fs::write(
            format!("{path}.json"),
            serde_json::to_string_pretty(&meta).unwrap(),
        )
        .expect("dump json");
    }
    let (fa, fb) = (1.0 - 4.0 * U, 1.0 + 6.0 * U);
    let sf_ref = &sf;
    let (d, e_a, e_q, nb) = (0..cells.p.len())
        .into_par_iter()
        .map(|c| {
            let mut v = vec![0.0f64; nd * 10];
            if v_mode {
                v.copy_from_slice(&cells.t[c * nd * 10..(c + 1) * nd * 10]);
            } else {
                for (j, b) in inp.bg.iter().enumerate() {
                    let k = key_of_g[j];
                    let dix = di[last][j];
                    for e in 0..10 {
                        v[dix * 10 + e] =
                            up(v[dix * 10 + e] + up(b.b_eff * cells.t[(c * nkeys + k) * 10 + e]));
                    }
                }
            }
            let (mut d, mut ea, mut eq) = (0.0f64, 0.0f64, 0.0f64);
            let mut nterms = 0.0f64;
            for f in sf_ref {
                let (mut slo, mut shi) = (0.0f64, 0.0f64);
                for r in 0..4 {
                    slo = dn(slo + dn(cells.slo[c][r] * f.slo[r]));
                    shi = up(shi + up(cells.shi[c][r] * f.shi[r]));
                }
                let (slo, shi) = (slo * 0.25, shi * 0.25);
                let mut q = 0.0f64;
                for dix in 0..nd {
                    for (e, &(_, _, mu)) in SYM.iter().enumerate() {
                        q += mu * v[dix * 10 + e] * f.chi[dix][e];
                    }
                }
                let q = widen_up(q / 16.0, (nd * 10) as f64);
                eq += q;
                let (ks, kq, kt) = (ka * slo * fa, kb * q, kb * theta * shi);
                for &(_, a0, a1, b1) in &bins {
                    let a = ks * a0 * fa;
                    let bq = kq * b1 * fb;
                    d += phi(a, (bq + kt * a1) * fb);
                    ea += a;
                }
                nterms += bins.len() as f64;
            }
            // the cell's sums are recursive sums of nterms nonnegative terms. The relative bounds hold for normal
            // numbers. Below 2^-1022 a sum is exact and a nearest-rounded product or quotient errs by <= 2^-1075
            // absolute; a directed step (up/dn) moves by 2^-1074 and so still encloses it. The undirected ones are
            // the products inside the widened sums: per atom at most nd*10*2 + 16 of them (196 here), each error
            // later multiplied by factors whose product is < 2^20 (ka, kb, theta, chi, bins, fa, fb), so the
            // absolute error per atom is < 2^8 * 2^20 * 2^-1075 < 2^-1000: subtract nterms * 2^-1000, rounded down
            let floor = nterms * 2f64.powi(-1000);
            (dn(widen_dn(d, nterms) - floor), ea, eq, sf_ref.len())
        })
        .reduce(
            || (0.0, 0.0, 0.0, 0),
            |x, y| (dn(x.0 + y.0), x.1 + y.1, x.2 + y.2, x.3 + y.3),
        );
    let c1m: f64 = bins.iter().map(|x| x.3).sum();
    RunOut {
        d,
        e_a,
        e_q_pquad: e_q * c1m * pquad_hi,
        p_lin: plin_lo,
        p_quad: pquad_hi,
        base_cells: nb,
        cop_bins: bins.len(),
        seconds: t0.elapsed().as_secs_f64(),
    }
}

/// Brute force for a small modulus: every residue k (as residues k_q mod each prime) and every exponent a mod P,
/// with the same A_k, B_k and Pintz index as `run`. With merges off (cells and kc above the state counts) `run`
/// must agree to rounding; this checks the slice factorization, the cluster factor and the normalizations.
pub fn brute(inp: &RunIn) -> f64 {
    brute_fold(inp).0
}

/// `brute`, plus the folding check: for every k and every g | P (P the full period),
/// g S_{k,g} <= prod_{p | g, p coprime order} p/(p - m_p) * g_b S_{k,g_b} with g_b = gcd(g, P_base).
/// Returns (d, the largest ratio left/right over all k and g; must be <= 1).
pub fn brute_fold(inp: &RunIn) -> (f64, f64) {
    let sp = inp.spec.clone().expect("brute needs a small spec");
    let primes = sp.primes();
    let mut pp = 1u64;
    for g in &sp.groups {
        pp = pp / crate::tails::gcd(pp, g.1) * g.1;
    }
    let mut ords = Vec::new();
    for &q in &primes {
        let e = ord(q);
        pp = pp / crate::tails::gcd(pp, e) * e;
        ords.push(e);
    }
    // per prime: for each k_q, the removed class a mod e (or none)
    let rem: Vec<Vec<Option<u64>>> = primes
        .iter()
        .zip(&ords)
        .map(|(&q, &e)| {
            let mut v = vec![None; q as usize];
            let mut x = 1u64;
            for a in 0..e {
                v[x as usize] = Some(a);
                x = x * 2 % q;
            }
            v
        })
        .collect();
    let ln2 = std::f64::consts::LN_2;
    let p_lin: f64 = primes.iter().map(|&q| q as f64 / (q - 1) as f64).product();
    let p_quad: f64 = primes.iter().map(|&q| q as f64 / (q - 2) as f64).product();
    let (ka, kb) = (p_lin / ln2, 8.0 * inp.c0 * p_quad / (ln2 * ln2));
    let l: u64 = primes.iter().product();
    let mut pbase = 1u64;
    for g in sp.groups.iter().filter(|g| !g.3) {
        pbase = pbase / crate::tails::gcd(pbase, g.1) * g.1;
    }
    let mut cops: Vec<(u64, u64)> = Vec::new();
    for p in crate::r0::primes_below(pp as usize + 1) {
        if pp.is_multiple_of(p) && !pbase.is_multiple_of(p) {
            cops.push((p, ords.iter().filter(|&&e| e % p == 0).count() as u64));
        }
    }
    let gall = divisors(pp);
    let mut worst = 0.0f64;
    // Neumaier-compensated sum: the terms repeat few distinct values, so naive rounding errors add up one way
    let (mut tot, mut comp) = (0.0f64, 0.0f64);
    let mut idx = vec![0u64; primes.len()];
    let pf = pp as f64;
    for _ in 0..l {
        let mut alive = vec![true; pp as usize];
        for (i, &kq) in idx.iter().enumerate() {
            if let Some(c) = rem[i][kq as usize] {
                let e = ords[i];
                let mut a = c;
                while a < pp {
                    alive[a as usize] = false;
                    a += e;
                }
            }
        }
        let s = alive.iter().filter(|&&x| x).count() as f64;
        let sg = |g: u64| -> f64 {
            let mut cnt = vec![0u64; g as usize];
            for a in 0..pp {
                if alive[a as usize] {
                    cnt[(a % g) as usize] += 1;
                }
            }
            cnt.iter().map(|&c| (c * c) as f64).sum::<f64>()
        };
        for &g in &gall {
            let gb = crate::tails::gcd(g, pbase);
            if gb == g {
                continue;
            }
            let mult: f64 = cops
                .iter()
                .filter(|c| g % c.0 == 0)
                .map(|&(p, m)| p as f64 / (p - m) as f64)
                .product();
            let right = mult * gb as f64 * sg(gb);
            if right > 0.0 {
                worst = worst.max(g as f64 * sg(g) / right);
            }
        }
        let mut q = 0.0;
        for b in &inp.bg {
            let mut cnt = vec![0u64; b.g as usize];
            for a in 0..pp {
                if alive[a as usize] {
                    cnt[(a % b.g) as usize] += 1;
                }
            }
            q += b.b_eff * cnt.iter().map(|&c| (c * c) as f64).sum::<f64>() / (pf * pf);
        }
        let (a, bb) = (ka * s / pf, kb * (q + inp.theta * s / pf));
        let j0 = (bb / a.max(1e-300)).floor().max(1.0) as i64;
        // sup over all j >= 1 of G_j is >= 0 (G_j -> 0 as j grows): with s = 0 every G_j < 0 and the sup is 0
        let mut best = 0.0f64;
        for j in (j0 - 1).max(1)..=j0 + 2 {
            let j = j as f64;
            best = best.max(2.0 / (j + 1.0) * a - bb / (j * (j + 1.0)));
        }
        let t = tot + best;
        comp += if tot.abs() >= best.abs() {
            (tot - t) + best
        } else {
            (best - t) + tot
        };
        tot = t;
        // next residue tuple
        for i in 0..idx.len() {
            idx[i] += 1;
            if idx[i] < primes[i] {
                break;
            }
            idx[i] = 0;
        }
    }
    ((tot + comp) / l as f64, worst)
}

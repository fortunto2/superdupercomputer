//! Rigorous upper bound for the coprime singular-series mass
//!     R0cop(l) = sum over odd squarefree m with (m, l) = 1 of f(m)/o_m,   f(m) = prod_{p|m} 1/(p-2), o_m = ord_m(2),
//! the quantity whose class-(c) part bounds Tomar's alpha_g (his sums alpha_g run over m coprime to l). Pintz's
//! R0 < 1.93656 is false (R0 >= 1.9366749), so this replaces it. Every term is positive and every
//! floating-point operation is rounded up (the analytic tail carries a relative margin for libm's log).
//!
//! Primes below X coprime to l split into A (ord <= H) and B (ord > H); every m falls in one of
//!   alpha  all primes in A, kept by the lcm DP (lcm of orders <= LMAX):          sum w(l)/l
//!   stop   all primes <= X, the A-part stopped by the DP (o_m > LMAX):           Delta * prod_A * prod_B / LMAX
//!   beta   kept A-part times one prime q of B:                                   f(q) sum_l w(l)/lcm(l, t_q)
//!   gamma  kept A-part, two or more primes of B, q the largest: o_m >= lcm(o_A, t_q), so at most
//!          sum_q beta_q * (prod_{r in B, r < q} (1 + f(r)) - 1)
//!   delta  some prime q >= X, taken as the largest prime of m: o_m >= t_q, the rest any m' with P+(m') < q coprime
//!          to l, so at most sum_{q >= X} F(q)/t_q with F(u) = Mcop(u)/(u-2), Mcop(u) = prod_{3<=p<u, p not | l} (1+f(p)).
//!
//! delta, the analytic part (lemmas cited):
//!   (L1) Rosser-Schoenfeld 1962, Theorem 8: e^g log x (1 - 1/(2 log^2 x)) < prod_{p<=x} p/(p-1)   (x > 1)
//!        and prod_{p<=x} p/(p-1) < e^g log x (1 + 1/(2 log^2 x))  (x >= 286; used only at x >= X - 1). With
//!        (p-1)/(p-2) = p/(p-1) * (1 - (p-1)^-2)^-1 and prod_{p >= X} (1 - (p-1)^-2) > 1 - 1/(2X - 4) (p - 1 = 2k,
//!        k >= (X-1)/2, sum_{k>=K} 1/k^2 < 1/(K - 1/2)):
//!        Mcop(u) <= Mcop(X) * c(u) / cl(X-1) / (1 - 1/(2X-4)),  c(u) = log u (1 + 1/(2 log^2 u)), cl the lower factor.
//!        For u >= X, F(u) <= G(u) = K' c(u)/(u-2), where K' = Mcop(X)/cl(X-1)/(1 - 1/(2X-4)).
//!        The smooth majorant G decreases for u >= X-1 since
//!        (u-2)c'(u) = (1-2/u)(1-1/(2 log^2 u)) < 1 < c(u). F can jump at primes.
//!   (L2) Montgomery-Vaughan 1973: pi(x + y) - pi(x) <= 2y / log y for y > 1.
//!   (L3) every prime q with ord_q(2) = t divides Phi_t(2) < 2^(phi(t) + 2), so fewer than (t + 2)/log2 Y of them exceed Y.
//!   Blocks (Y_k, Y_{k+1}], Y_{k+1} = 1.25 Y_k, Y_0 = X - 1, up to Y_K > 1e40; T_k = floor(2 sqrt(Y_k)).
//!   q in block k with t > T_k:            G(Y_k)/T_k * 2 dY/log dY                       (L2)
//!   q > Y_j with T_{j-1} < t <= T_j:      G(Y_j)/log2(Y_j) * sum_t (phi(t)+2)/t          (L3), covers every q in a
//!                                          block k >= j with t <= T_k, and every q > Y_K with t <= T_K
//!   q > Y_K, t > sqrt(q):                 sum_{n > Y_K} G(n)/sqrt(n) <= K' (2 log Y + 6)/sqrt(Y) (1 + 3/Y)
//!   q > Y_K, T_K < t <= sqrt(q):          q > t^2 - 1, (L3): <= K' ln2 * 1.004 / T_K  (t > T_K >= sqrt(Y_K))
//!   sum_{t=a+1}^{b} phi(t)/t <= c (b - a) + 210 with c = prod_{p in 2,3,5,7} (1 - p^-2): phi(t)/t is at most the
//!   factor of p in {2,3,5,7} dividing t, which has period 210 and mean c (Eriksson's Lemma).
use crate::r0::{ordb, primes_below};
use rayon::prelude::*;
use serde::Serialize;
use std::collections::BTreeMap;

#[inline]
pub(crate) fn up(x: f64) -> f64 {
    x.next_up()
}
#[inline]
pub(crate) fn dn(x: f64) -> f64 {
    let y = x.next_down();
    if y < 0.0 {
        0.0
    } else {
        y
    }
}

#[derive(Serialize, Debug)]
pub struct R0Up {
    pub x: u64,
    pub h: u64,
    pub lmax: u64,
    pub ell: Vec<u64>,
    pub n_a: usize,
    pub n_b: usize,
    pub dp_states: usize,
    pub alpha_up: f64,
    pub stop_up: f64,
    pub beta_up: f64,
    pub gamma_up: f64,
    pub delta_up: f64,
    pub delta_blocks_up: f64,
    pub delta_slices_up: f64,
    pub delta_far_up: f64,
    pub mcop_x_up: f64,
    pub total_up: f64,
}

const SEG: u64 = 1 << 22;
/// T_k = floor(TC sqrt(Y_k)): balances the block and slice terms (about 2.2e-3 vs 0.56e-3 at TC = 1, X = 1e7)
const TC: f64 = 2.0;

/// primes in [lo, hi) (odd lo), by sieving with `base` (all primes up to sqrt(hi))
pub(crate) fn seg_primes(lo: u64, hi: u64, base: &[u64]) -> Vec<u64> {
    let n = (hi - lo) as usize;
    let mut s = vec![true; n];
    for &p in base {
        if p * p >= hi {
            break;
        }
        let mut j = (lo.div_ceil(p) * p).max(p * p);
        while j < hi {
            s[(j - lo) as usize] = false;
            j += p;
        }
    }
    (0..n)
        .filter(|&i| s[i])
        .map(|i| lo + i as u64)
        .filter(|&q| q >= 3 && q % 2 == 1)
        .collect()
}

/// smallest-prime-factor table up to n
pub(crate) fn spf_table(n: usize) -> Vec<u32> {
    let mut spf = vec![0u32; n + 1];
    for i in 2..=n {
        if spf[i] == 0 {
            let mut j = i;
            while j <= n {
                if spf[j] == 0 {
                    spf[j] = i as u32;
                }
                j += i;
            }
        }
    }
    spf
}

pub(crate) fn divisors_spf(mut n: usize, spf: &[u32]) -> Vec<usize> {
    let mut ds = vec![1usize];
    while n > 1 {
        let p = spf[n] as usize;
        let mut e = 0;
        while n.is_multiple_of(p) {
            n /= p;
            e += 1;
        }
        let k = ds.len();
        let mut pk = 1;
        for _ in 0..e {
            pk *= p;
            for i in 0..k {
                ds.push(ds[i] * pk);
            }
        }
    }
    ds
}

pub(crate) fn phi_spf(n: usize, spf: &[u32]) -> usize {
    let (mut m, mut r) = (n, n);
    while m > 1 {
        let p = spf[m] as usize;
        r = r / p * (p - 1);
        while m % p == 0 {
            m /= p;
        }
    }
    r
}

/// sum_{d | t, d <= lmax} phi(d) W(d), rounded up; t factored with `small`
fn g_of_t(t: u64, small: &[u64], wd: &[f64], spf: &[u32]) -> f64 {
    let mut fac = Vec::new();
    let mut m = t;
    for &p in small {
        if p * p > m {
            break;
        }
        if m.is_multiple_of(p) {
            let mut e = 0;
            while m.is_multiple_of(p) {
                m /= p;
                e += 1;
            }
            fac.push((p, e));
        }
    }
    if m > 1 {
        fac.push((m, 1));
    }
    let mut ds = vec![1u64];
    for &(p, e) in &fac {
        let k = ds.len();
        let mut pk = 1;
        for _ in 0..e {
            pk *= p;
            for i in 0..k {
                ds.push(ds[i] * pk);
            }
        }
    }
    ds.sort_unstable(); // fixed summation order
    let lmax = wd.len() - 1;
    let mut g = 0.0;
    for d in ds {
        let d = d as usize;
        if d <= lmax && wd[d] > 0.0 {
            g = up(g + up(phi_spf(d, spf) as f64 * wd[d]));
        }
    }
    g
}

pub(crate) fn segments(x: u64) -> Vec<(u64, u64)> {
    let mut v = Vec::new();
    let mut lo = 3;
    while lo < x {
        let hi = (lo + SEG).min(x);
        v.push((lo, hi));
        lo = hi;
    }
    v
}

/// The analytic part delta for primes q >= x, given Mcop(x) (an upper bound for the product over the primes < x).
pub fn delta(x: u64, mcop_x: f64) -> (f64, f64, f64, f64) {
    delta_b(x, mcop_x, 2)
}

/// `delta` for the orders of a base b. (L3) for b = 2: q | Phi_t(2) < 2^(phi(t)+2), at most (phi(t)+2) ln 2 / ln Y
/// primes above Y. For b >= 3: Phi_t(b) <= (b+1)^phi(t) (each of the phi(t) factors |b - zeta| <= b + 1), at most
/// phi(t) ln(b+1) / ln Y primes above Y. For the proof see romanoff-c45 certs/pbk (v1.4.0).
/// The far term's ln 2 is that
/// same (L3) factor and becomes ln(b+1) (rounded up); phi(t) <= phi(t) + 2 keeps its 1.004.
pub fn delta_b(x: u64, mcop_x: f64, b: u64) -> (f64, f64, f64, f64) {
    let (l3, two) = if b == 2 {
        (std::f64::consts::LN_2, 2.0)
    } else {
        (up(up((b + 1) as f64).ln() * (1.0 + 1e-15)), 0.0)
    };
    const MARGIN: f64 = 1.0 + 1e-9; // libm log is not correctly rounded; its error is far below this
    let ln = |u: f64| u.ln();
    let c = |u: f64| ln(u) * (1.0 + 1.0 / (2.0 * ln(u) * ln(u)));
    assert!(x >= 288, "Rosser-Schoenfeld (3.30) needs x >= 286");
    let x0 = (x - 1) as f64;
    let cl = ln(x0) * (1.0 - 1.0 / (2.0 * ln(x0) * ln(x0)));
    let kk = mcop_x / cl / (1.0 - 1.0 / (2.0 * x as f64 - 4.0)) * MARGIN; // F(u) <= kk c(u)/(u-2)
    let f = |u: f64| kk * c(u) / (u - 2.0) * MARGIN;
    let rho = 1.25f64;
    let mut ys = vec![x0];
    while *ys.last().unwrap() <= 1e40 {
        let y = ys.last().unwrap() * rho;
        ys.push(y);
    }
    let tk: Vec<f64> = ys.iter().map(|y| (TC * y.sqrt()).floor()).collect();
    let (mut blocks, mut slices) = (0.0f64, 0.0f64);
    for k in 0..ys.len() - 1 {
        let dy = ys[k + 1] - ys[k];
        blocks += f(ys[k]) / tk[k] * 2.0 * dy / ln(dy);
    }
    for j in 0..ys.len() {
        let (a, b) = (if j == 0 { 0.0 } else { tk[j - 1] }, tk[j]);
        let h = if a >= 1.0 { ln(b / a) } else { 1.0 + ln(b) };
        let cphi = 0.75 * (8.0 / 9.0) * (24.0 / 25.0) * (48.0 / 49.0);
        let sphi = (cphi * (b - a) + 210.0).min(b - a); // sum of phi(t)/t over the slice
        slices += f(ys[j]) / (ln(ys[j]) / l3) * (sphi + two * h);
    }
    let yk = *ys.last().unwrap();
    let far = kk * (1.0 + 3.0 / yk) * (2.0 * ln(yk) + 6.0) / yk.sqrt()
        + kk * l3 * 1.004 / tk[ys.len() - 1];
    let (blocks, slices, far) = (blocks * MARGIN, slices * MARGIN, far * MARGIN);
    (up(blocks + slices + far) * MARGIN, blocks, slices, far)
}

pub fn run(ell: &[u64], x: u64, h: u64, lmax: u64) -> R0Up {
    run_w(ell, x, h, lmax, 0).0
}

/// `run`, also returning the class-alpha DP states (lcm of orders -> (lower, upper) sum of f(m)) for callers that
/// split alpha further (l4s: by gcd with the base period)
/// `beta_from`: class beta counts only the B primes q >= beta_from (the caller treats the smaller ones exactly);
/// gamma, the stop term and delta are unchanged.
pub fn run_w(
    ell: &[u64],
    x: u64,
    h: u64,
    lmax: u64,
    beta_from: u64,
) -> (R0Up, BTreeMap<u64, (f64, f64)>) {
    run_wb(ell, x, h, lmax, beta_from, 2)
}

/// `run_w` for the orders of a base b: m runs over odd squarefree m coprime to l b (an odd prime dividing b divides
/// every shift b^a2 - b^a1 and enters as the constant factor F_b outside this sum, see romanoff-c45 certs/pbk (v1.4.0)).
pub fn run_wb(
    ell: &[u64],
    x: u64,
    h: u64,
    lmax: u64,
    beta_from: u64,
    bb: u64,
) -> (R0Up, BTreeMap<u64, (f64, f64)>) {
    let base = primes_below((x as f64).sqrt() as usize + 2);
    let segs = segments(x);
    let cop = |q: u64| !ell.contains(&q) && !bb.is_multiple_of(q);
    let ord2 = |q: u64, s: &[u64]| ordb(bb, q, s);
    // pass 1: A
    let mut a: Vec<(u64, u64)> = segs
        .par_iter()
        .map(|&(lo, hi)| {
            seg_primes(lo, hi, &base)
                .into_iter()
                .filter(|&q| cop(q))
                .filter_map(|q| {
                    let t = ord2(q, &base);
                    (t <= h).then_some((q, t))
                })
                .collect::<Vec<_>>()
        })
        .flatten()
        .collect();
    a.sort_unstable();
    let mut prod_a = 1.0f64;
    let ps: Vec<(u64, f64, f64)> = a
        .iter()
        .map(|&(q, t)| {
            let (lo, hi) = (dn(1.0 / (q - 2) as f64), up(1.0 / (q - 2) as f64));
            prod_a = up(prod_a * up(1.0 + hi));
            (t, lo, hi)
        })
        .collect();
    let (w, (_dlo, dhi)) = crate::tails::dp_pub(&ps, lmax);
    let spf = spf_table(lmax as usize);
    let mut wd = vec![0.0f64; lmax as usize + 1];
    let mut alpha = 0.0;
    for (&l, &(_, hi)) in &w {
        let v = up(hi / l as f64);
        alpha = up(alpha + v);
        for d in divisors_spf(l as usize, &spf) {
            wd[d] = up(wd[d] + v);
        }
    }
    // pass 2: B, in segment order
    let parts: Vec<(f64, f64, f64, f64, usize)> = segs
        .par_iter()
        .map(|&(lo, hi)| {
            let (mut beta, mut sa, mut sb, mut ploc, mut n) =
                (0.0f64, 0.0f64, 0.0f64, 1.0f64, 0usize);
            for q in seg_primes(lo, hi, &base) {
                if !cop(q) {
                    continue;
                }
                let t = ord2(q, &base);
                if t <= h {
                    continue;
                }
                let fq = up(1.0 / (q - 2) as f64);
                let wq = up(up(fq * g_of_t(t, &base, &wd, &spf)) / t as f64);
                if q >= beta_from {
                    beta = up(beta + wq);
                }
                sa = up(sa + up(wq * ploc));
                sb = dn(sb + wq);
                ploc = up(ploc * up(1.0 + fq));
                n += 1;
            }
            (beta, sa, sb, ploc, n)
        })
        .collect();
    let (mut beta, mut gamma, mut s, mut n_b) = (0.0f64, 0.0f64, 1.0f64, 0usize);
    for &(b, sa, sb, pl, n) in &parts {
        beta = up(beta + b);
        gamma = up(gamma + up(up(s * sa) - sb).max(0.0));
        s = up(s * pl);
        n_b += n;
    }
    let prod_b = s;
    let stop = up(up(up(dhi * prod_a) * prod_b) / lmax as f64);
    let mcop_x = up(prod_a * prod_b);
    let (delta, db, ds, df) = delta_b(x, mcop_x, bb);
    let total = up(up(up(up(alpha + stop) + beta) + gamma) + delta);
    let r = R0Up {
        x,
        h,
        lmax,
        ell: ell.to_vec(),
        n_a: a.len(),
        n_b,
        dp_states: w.len(),
        alpha_up: alpha,
        stop_up: stop,
        beta_up: beta,
        gamma_up: gamma,
        delta_up: delta,
        delta_blocks_up: db,
        delta_slices_up: ds,
        delta_far_up: df,
        mcop_x_up: mcop_x,
        total_up: total,
    };
    (r, w)
}

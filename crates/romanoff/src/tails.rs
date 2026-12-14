//! Singular-series bounds of Tomar's Section 5 (divisor form), in f64 with directed rounding.
//!
//! Every lower value is rounded down and every upper value up after each operation (IEEE operations are correctly
//! rounded, so `next_up`/`next_down` of the rounded result bounds the exact one). Inputs per prime are 1/(p-2) already
//! rounded both ways by the Python glue, so no prime has to fit in a machine word.
use crate::r0::{mul_up, u64_dn, u64_up};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap; // ordered: sums over states run in one order, so tails is bit-reproducible

#[derive(Deserialize)]
pub struct Small {
    pub p: String,
    pub t: u64,
    pub f_lo: f64,
    pub f_up: f64,
}
#[derive(Deserialize)]
pub struct Big {
    pub t: u64,
    pub f_lo: f64,
    pub f_up: f64,
}
#[derive(Deserialize)]
pub struct Primes {
    pub small: Vec<Small>,
    pub big: Vec<Big>,
}
#[derive(Deserialize)]
pub struct TailsIn {
    pub primes: String,
    pub ell: Vec<String>,
    pub per: u64,
    pub lmax: u64,
}
#[derive(Serialize)]
pub struct TailsOut {
    pub divs: Vec<u64>,
    /// upper bound for B_g, per divisor g of PER (natural order)
    pub bg_up: Vec<f64>,
    pub r0a_lo: f64,
    pub r0b_lo: f64,
    pub ta0_up: f64,
    pub tb0_up: f64,
    pub prune_up: f64,
    pub pruneb_up: f64,
    pub dp_states: usize,
    pub dropped_up: f64,
    /// lower bounds for classes (a) and (b) of R0 restricted to m coprime to ell (kept states): subtracted from an
    /// upper bound for the coprime R0 they give the class-(c) mass that bounds Tomar's alpha_g
    pub r0a_cop_lo: f64,
    pub r0b_cop_lo: f64,
}

#[inline]
fn up(x: f64) -> f64 {
    x.next_up()
}
#[inline]
fn dn(x: f64) -> f64 {
    let y = x.next_down();
    if y < 0.0 {
        0.0
    } else {
        y
    }
}
pub fn gcd(mut a: u64, mut b: u64) -> u64 {
    while b != 0 {
        let t = a % b;
        a = b;
        b = t;
    }
    a
}
fn lcm(a: u64, b: u64) -> u64 {
    let product = (a / gcd(a, b)) as u128 * b as u128;
    u64::try_from(product).expect("lcm exceeds u64")
}

/// DP over primes: lcm of orders -> (lower, upper) sum of f(m). Branches whose lcm exceeds lmax are dropped,
/// and their weight at the moment of dropping is accumulated.
fn dp(ps: &[(u64, f64, f64)], lmax: u64) -> (BTreeMap<u64, (f64, f64)>, (f64, f64)) {
    let mut w: BTreeMap<u64, (f64, f64)> = BTreeMap::new();
    w.insert(1, (1.0, 1.0));
    let (mut dlo, mut dhi) = (0.0f64, 0.0f64);
    for &(t, flo, fup) in ps {
        let mut new = w.clone();
        for (&l, &(lo, hi)) in &w {
            let l2 = lcm(l, t);
            let (a, b) = (dn(lo * flo), up(hi * fup));
            if l2 > lmax {
                dlo = dn(dlo + a);
                dhi = up(dhi + b);
                continue;
            }
            let e = new.entry(l2).or_insert((0.0, 0.0));
            e.0 = dn(e.0 + a);
            e.1 = up(e.1 + b);
        }
        w = new;
    }
    (w, (dlo, dhi))
}

/// `dp` for other modules of the crate (r0up builds its own prime list).
pub(crate) fn dp_pub(ps: &[(u64, f64, f64)], lmax: u64) -> (BTreeMap<u64, (f64, f64)>, (f64, f64)) {
    dp(ps, lmax)
}

pub fn run(inp: &TailsIn) -> TailsOut {
    let pr: Primes =
        serde_json::from_reader(std::fs::File::open(&inp.primes).expect("primes")).expect("json");
    let per = inp.per;
    let divs: Vec<u64> = (1..=per).filter(|g| per.is_multiple_of(*g)).collect();
    let didx: BTreeMap<u64, usize> = divs.iter().enumerate().map(|(i, &g)| (g, i)).collect();
    let all: Vec<(u64, f64, f64)> = pr.small.iter().map(|s| (s.t, s.f_lo, s.f_up)).collect();
    let pt: Vec<(u64, f64, f64)> = pr
        .small
        .iter()
        .filter(|s| !inp.ell.contains(&s.p))
        .map(|s| (s.t, s.f_lo, s.f_up))
        .collect();
    assert_eq!(
        all.len() - pt.len(),
        inp.ell.len(),
        "every prime of ELL must be among the small primes"
    );
    // class (a) for T: primes not dividing ell
    let (w, (_dlo, dhi)) = dp(&pt, inp.lmax);
    let mut prodall = 1.0f64;
    for &(_, _, f) in &pt {
        prodall = up(prodall * up(1.0 + f));
    }
    let prune = up(up(up(dhi * prodall) * u64_up(per)) / u64_dn(inp.lmax));
    let mut bg = vec![0.0f64; divs.len()];
    let mut ta0 = 0.0;
    for (&l, &(_, hi)) in &w {
        let g = gcd(l, per);
        let v = up(hi * up(u64_up(g) / u64_dn(l)));
        bg[didx[&g]] = up(bg[didx[&g]] + v);
        ta0 = up(ta0 + v);
    }
    // R0 class (a): all small primes, lower
    let (w2, _) = dp(&all, inp.lmax);
    let mut r0a = 0.0;
    for (&l, &(lo, _)) in &w2 {
        r0a = dn(r0a + dn(lo / u64_up(l)));
    }
    // class (b): one prime of order T0 < t <= T1 times a class-(a) m'
    let mut fsum = 0.0;
    let mut tb0 = 0.0;
    let mut r0b = 0.0;
    for b in &pr.big {
        fsum = up(fsum + b.f_up);
        for (&l, &(_, hi)) in &w {
            let lp = lcm(l, b.t);
            let g = gcd(lp, per);
            let v = up(b.f_up * up(hi * up(u64_up(g) / u64_dn(lp))));
            bg[didx[&g]] = up(bg[didx[&g]] + v);
            tb0 = up(tb0 + v);
        }
        let mut s = 0.0;
        for (&l, &(lo, _)) in &w2 {
            s = dn(s + dn(lo / u64_up(lcm(l, b.t))));
        }
        r0b = dn(r0b + dn(b.f_lo * s));
    }
    let pruneb = up(prune * fsum);
    let mut r0a_cop = 0.0;
    for (&l, &(lo, _)) in &w {
        r0a_cop = dn(r0a_cop + dn(lo / u64_up(l)));
    }
    let mut r0b_cop = 0.0;
    for b in &pr.big {
        let mut s = 0.0;
        for (&l, &(lo, _)) in &w {
            s = dn(s + dn(lo / u64_up(lcm(l, b.t))));
        }
        r0b_cop = dn(r0b_cop + dn(b.f_lo * s));
    }
    bg[0] = up(up(bg[0] + prune) + pruneb);
    TailsOut {
        divs,
        bg_up: bg,
        r0a_lo: r0a,
        r0b_lo: r0b,
        ta0_up: ta0,
        tb0_up: tb0,
        prune_up: prune,
        pruneb_up: pruneb,
        dp_states: w.len(),
        dropped_up: dhi,
        r0a_cop_lo: r0a_cop,
        r0b_cop_lo: r0b_cop,
    }
}

/// Lower bound for the part of R0 in class (c) from m = m'q, m' kept in class (a) (all small primes), q a prime
/// below x with ord_q(2) > t1 (so q is in neither class (a) nor (b), and distinct q give distinct m):
///   sum_q f(q) sum_{m'} f(m') / lcm(o_{m'}, t_q),  1/lcm(l, t) = gcd(l, t)/(l t),  gcd(l, t) = sum_{d | l, d | t} phi(d).
/// So the inner sum is G(t)/t with G(t) = sum_{d | t} phi(d) W(d), W(d) = sum over states l with d | l of w(l)/l.
/// Every term is positive and rounded down. Returns (lower bound, number of primes q, the crude R0a * sum 1/((q-2)t)).
pub fn r0c_lower(inp: &TailsIn, x: u64, t1: u64) -> (f64, usize, f64) {
    let pr: Primes =
        serde_json::from_reader(std::fs::File::open(&inp.primes).expect("primes")).expect("json");
    let all: Vec<(u64, f64, f64)> = pr.small.iter().map(|s| (s.t, s.f_lo, s.f_up)).collect();
    let (w2, _) = dp(&all, inp.lmax);
    let lmax = inp.lmax as usize;
    // smallest prime factor up to lmax, phi
    let mut spf = vec![0u32; lmax + 1];
    for i in 2..=lmax {
        if spf[i] == 0 {
            let mut j = i;
            while j <= lmax {
                if spf[j] == 0 {
                    spf[j] = i as u32;
                }
                j += i;
            }
        }
    }
    let divisors = |mut n: usize| {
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
    };
    let phi = |n: usize| {
        let (mut m, mut r) = (n, n);
        while m > 1 {
            let p = spf[m] as usize;
            r = r / p * (p - 1);
            while m % p == 0 {
                m /= p;
            }
        }
        r
    };
    let mut wd = vec![0.0f64; lmax + 1];
    let mut r0a = 0.0;
    for (&l, &(lo, _)) in &w2 {
        let v = dn(lo / u64_up(l));
        r0a = dn(r0a + v);
        for d in divisors(l as usize) {
            wd[d] = dn(wd[d] + v);
        }
    }
    let ps = crate::r0::primes_below(x as usize);
    let small = crate::r0::primes_below(x.isqrt() as usize + 2);
    let (mut tot, mut crude, mut n) = (0.0f64, 0.0f64, 0usize);
    for &q in &ps[1..] {
        let t = crate::r0::ord2(q, &small);
        if t <= t1 {
            continue;
        }
        n += 1;
        // divisors of t up to lmax: factor t by trial division (t < x)
        let mut fac = Vec::new();
        let mut m = t;
        for &p in &small {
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
        let mut g = 0.0;
        for d in ds {
            if (d as usize) <= lmax && wd[d as usize] > 0.0 {
                g = dn(g + dn(u64_dn(phi(d as usize) as u64) * wd[d as usize]));
            }
        }
        let den = mul_up(q - 2, t);
        tot = dn(tot + dn(g / den));
        crude = dn(crude + dn(r0a / den));
    }
    (tot, n, crude)
}

/// The class-(a) DP states over all small primes, (lcm, lower weight), for independent checks of r0c_lower.
pub fn r0a_states(inp: &TailsIn) -> Vec<(u64, f64)> {
    let pr: Primes =
        serde_json::from_reader(std::fs::File::open(&inp.primes).expect("primes")).expect("json");
    let all: Vec<(u64, f64, f64)> = pr.small.iter().map(|s| (s.t, s.f_lo, s.f_up)).collect();
    dp(&all, inp.lmax)
        .0
        .into_iter()
        .map(|(l, (lo, _))| (l, lo))
        .collect()
}

#[cfg(test)]
mod tests {
    #[test]
    fn lcm_reduces_before_multiplication() {
        assert_eq!(super::lcm(u64::MAX, 3), u64::MAX);
    }

    #[test]
    #[should_panic(expected = "lcm exceeds u64")]
    fn lcm_rejects_overflow() {
        super::lcm(u64::MAX, 2);
    }
}

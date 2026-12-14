//! Lower bounds for Pintz's R0 = sum over odd squarefree m of f(m)/o_m beyond the classes (a), (b) of `tails`:
//! the primes q < X whose order of 2 exceeds TMIN (so they are in neither class), each adding at least
//! R0a * 1/((q-2) ord_q(2)), since f(m'q)/o_{m'q} >= f(m')/(o_{m'} (q-2) ord_q(2)) for every m' of class (a).
use rayon::prelude::*;

// The nearest f64 can be 2^64, so compare in u128 to avoid a saturating cast.
#[inline]
pub(crate) fn u64_up(n: u64) -> f64 {
    let x = n as f64;
    if n > (1 << 53) && (x as u128) < n as u128 {
        x.next_up()
    } else {
        x
    }
}

#[inline]
pub(crate) fn u64_dn(n: u64) -> f64 {
    let x = n as f64;
    if n > (1 << 53) && x as u128 > n as u128 {
        x.next_down()
    } else {
        x
    }
}

// Nonnegative integer factors. Round both casts and the multiplication outward.
#[inline]
pub(crate) fn mul_up(a: u64, b: u64) -> f64 {
    (u64_up(a) * u64_up(b)).next_up()
}

#[inline]
fn mul_dn(a: u64, b: u64) -> f64 {
    (u64_dn(a) * u64_dn(b)).next_down().max(0.0)
}

fn mulmod(a: u64, b: u64, m: u64) -> u64 {
    ((a as u128 * b as u128) % m as u128) as u64
}

fn powmod(mut b: u64, mut e: u64, m: u64) -> u64 {
    let mut r = 1 % m;
    b %= m;
    while e > 0 {
        if e & 1 == 1 {
            r = mulmod(r, b, m);
        }
        b = mulmod(b, b, m);
        e >>= 1;
    }
    r
}

/// primes below n (plain sieve; n up to a few 1e9 fits in memory as bits would, here bytes: keep n <= 2e9)
pub fn primes_below(n: usize) -> Vec<u64> {
    let mut s = vec![true; n];
    s[0] = false;
    if n > 1 {
        s[1] = false;
    }
    let mut i = 2;
    while i * i < n {
        if s[i] {
            let mut j = i * i;
            while j < n {
                s[j] = false;
                j += i;
            }
        }
        i += 1;
    }
    (0..n).filter(|&i| s[i]).map(|i| i as u64).collect()
}

/// ord_q(2) for an odd prime q, with `small` the primes up to sqrt(q)
pub fn ord2(q: u64, small: &[u64]) -> u64 {
    ordb(2, q, small)
}

/// ord_q(b) for a prime q not dividing b, with `small` the primes up to sqrt(q)
pub fn ordb(b: u64, q: u64, small: &[u64]) -> u64 {
    assert!(!b.is_multiple_of(q), "ordb: q divides the base");
    let mut n = q - 1;
    let mut fac = Vec::new();
    for &p in small {
        if p * p > n {
            break;
        }
        if n.is_multiple_of(p) {
            fac.push(p);
            while n.is_multiple_of(p) {
                n /= p;
            }
        }
    }
    if n > 1 {
        fac.push(n);
    }
    let mut o = q - 1;
    for p in fac {
        while o.is_multiple_of(p) && powmod(b % q, o / p, q) == 1 {
            o /= p;
        }
    }
    o
}

/// (lower, upper) bound of sum over primes 3 <= q < x with ord_q(2) > tmin of 1/((q-2) ord_q(2)), outward rounded,
/// summed in a fixed order (chunks in order), and the number of such primes.
pub fn large_order_sum(x: u64, tmin: u64) -> (f64, f64, usize) {
    let ps = primes_below(x as usize);
    let small = primes_below(x.isqrt() as usize + 2);
    let parts: Vec<(f64, f64, usize)> = ps[1..]
        .par_chunks(1 << 16)
        .map(|ch| {
            let (mut lo, mut hi, mut n) = (0.0f64, 0.0f64, 0usize);
            for &q in ch {
                let t = ord2(q, &small);
                if t > tmin {
                    let d_up = mul_up(q - 2, t);
                    let d_dn = mul_dn(q - 2, t);
                    lo = (lo + (1.0 / d_up).next_down()).next_down();
                    hi = (hi + (1.0 / d_dn).next_up()).next_up();
                    n += 1;
                }
            }
            (lo, hi, n)
        })
        .collect();
    parts.iter().fold((0.0, 0.0, 0), |a, b| {
        ((a.0 + b.0).next_down(), (a.1 + b.1).next_up(), a.2 + b.2)
    })
}

#[cfg(test)]
mod t {
    #[test]
    fn directed_integers_and_products() {
        let k = 1u64 << 53;
        let cases = [0, 1, 99_999_989, k - 1, k, k + 1, k + 3, k + 4, u64::MAX];
        for a in cases {
            let (lo, hi) = (super::u64_dn(a), super::u64_up(a));
            assert!(lo as u128 <= a as u128 && hi as u128 >= a as u128);
            assert!(lo == hi || lo.next_up() == hi);
            for b in cases {
                let exact = a as u128 * b as u128;
                let (lo, hi) = (super::mul_dn(a, b), super::mul_up(a, b));
                assert!(lo >= 0.0 && lo.ceil() as u128 <= exact);
                assert!(hi.is_finite() && hi.floor() as u128 >= exact);
            }
        }
    }

    #[test]
    fn orders() {
        let s = super::primes_below(100);
        assert_eq!(super::ord2(7, &s), 3);
        assert_eq!(super::ord2(113, &s), 28);
        assert_eq!(super::ord2(683, &s), 22);
        assert_eq!(super::ord2(8191, &s), 13);
        assert_eq!(super::ord2(397, &s), 44);
    }
}

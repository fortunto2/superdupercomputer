//! Exact shift laws for selected units, with scalar fallback outside
//! the enumerated submeasure. Counts use one common denominator.
use super::*;
use base::{total, Profile};
use rayon::prelude::*;
use units::{down, Unit};

#[derive(Clone)]
struct Atom {
    v: [u64; 12],
    scalar: u64,
    w: u64,
}

fn choose(n: u64, k: u64) -> u64 {
    (1..=k).fold(1, |x, i| x * (n + 1 - i) / i)
}

// Given k distinct hits their set is uniform among the k-subsets of d.
// Distribute those hits into g equal bins without enumerating residues.
fn law(u: &Unit, m: u64) -> Vec<Atom> {
    let d = u.d;
    let g = d.gcd(&m);
    assert!(d <= 200 && g > 1);
    let mut atoms = vec![];
    for (k, &(_, p)) in u.tab.iter().enumerate() {
        let mut bins = vec![(vec![], k as u64, 1u64)];
        for _ in 0..g {
            let mut next = vec![];
            for (v, left, n) in bins {
                for j in 0..=left.min(d / g) {
                    let mut r = v.clone();
                    r.push(d - g * j);
                    next.push((r, left - j, n * choose(d / g, j)));
                }
            }
            bins = next;
        }
        let count = choose(d, k as u64);
        let mut sum = 0;
        for (v, left, n) in bins {
            if left > 0 {
                continue;
            }
            sum += n;
            let w = u64::try_from(p as u128 * n as u128 / count as u128).unwrap();
            atoms.push(Atom {
                v: std::array::from_fn(|s| v[s % g as usize]),
                scalar: d - k as u64,
                w,
            });
        }
        assert_eq!(sum, count);
    }
    atoms
}

const OVERFLOW: &str = "ORDERS: combined profile exceeds u64";

fn denominator(orders: &[u64], t: u64) -> Result<u64, String> {
    let den = orders
        .iter()
        .try_fold(1u64, |n, &d| n.checked_mul(d))
        .ok_or(OVERFLOW)?;
    // Every atom component is at most den and profile counts sum to at most t.
    // Include nearest-integer rounding before allocating any product laws.
    t.checked_mul(den)
        .and_then(|y| y.checked_add(den / 2))
        .ok_or(OVERFLOW)?;
    Ok(den)
}

// The ten published cases use at most 2,275 atoms.
const MAX_ATOMS: usize = 65_536;

fn product(units: &[&Unit], m: u64) -> Result<Vec<Atom>, &'static str> {
    let mut atoms = vec![Atom {
        v: [1; 12],
        scalar: 1,
        w: F,
    }];
    for u in units {
        let part = law(u, m);
        let mut next = vec![];
        for x in &atoms {
            for y in &part {
                let w = down(x.w, y.w);
                if w != 0 {
                    if next.len() == MAX_ATOMS {
                        return Err("ORDERS: too many profile atoms");
                    }
                    let mut v = x.v;
                    for (h, factor) in v.iter_mut().zip(y.v) {
                        *h = h.checked_mul(factor).ok_or(OVERFLOW)?;
                    }
                    next.push(Atom {
                        v,
                        scalar: x.scalar.checked_mul(y.scalar).ok_or(OVERFLOW)?,
                        w,
                    });
                }
            }
        }
        atoms = next;
    }
    assert!(atoms.iter().map(|a| a.w).sum::<u64>() <= F);
    Ok(atoms)
}

// For an integer y with effective count y/den, evaluate a supporting
// line to the deficit at the nearest integer count. Rounding its slope
// up makes it a lower bound everywhere. No interpolation across kinks.
struct Lines {
    den: u64,
    lines: Vec<(u64, u64)>,
}
impl Lines {
    fn new(tail: &Tail, t: u64, den: u64) -> Self {
        // h and the rounded prefix moment are at most F by Tail::new.
        // Bound the largest unshifted product before shifting any bits.
        assert!(u128::from(F) * u128::from(t) < (1u128 << (120 - SHIFT)));
        assert!(den > 0);
        let threshold = tail.threshold as u128;
        let lines = (0..=t)
            .map(|v| {
                let i = tail.cdf.partition_point(|&(h, _, _)| {
                    ((h as u128 * v as u128) << SHIFT) <= threshold * F as u128
                });
                let (_, a, b) = tail.cdf[i - 1];
                let slope = ((b as u128) << SHIFT).div_ceil(threshold * den as u128);
                (a, u64::try_from(slope).unwrap())
            })
            .collect();
        Self { den, lines }
    }
    fn eval(&self, y: u64) -> Option<u64> {
        let (a, s) = self.lines[usize::try_from(y.checked_add(self.den / 2)? / self.den).unwrap()];
        Some(a.saturating_sub(s.saturating_mul(y)))
    }
}

fn fine(v: &Profile, atoms: &[Atom], lines: &Lines) -> Option<u64> {
    let mut sum = 0u128;
    for a in atoms {
        let y = v.iter().zip(a.v).try_fold(0u64, |sum, (&x, h)| {
            sum.checked_add(u64::from(x).checked_mul(h)?)
        })?;
        sum += a.w as u128 * lines.eval(y)? as u128;
    }
    Some(weighted_mean(sum))
}

fn coarse(t: u64, lines: &Lines, atoms: &[Atom]) -> Option<Vec<u64>> {
    let mut scalar = BTreeMap::<u64, u64>::new();
    for a in atoms {
        *scalar.entry(a.scalar).or_default() += a.w;
    }
    (0..=t)
        .into_par_iter()
        .map(|v| {
            let s = scalar.iter().try_fold(0u128, |sum, (&h, &w)| {
                Some(sum + w as u128 * lines.eval(v.checked_mul(h)?)? as u128)
            })?;
            Some(weighted_mean(s))
        })
        .collect()
}

// m=1 has no vector units. The same linear bounds and histogram
// summation are used for the scalar contribution at m=12.
pub fn control(input: &Input, tail: &Tail) -> BigUint {
    let atoms = product(&[], 1).unwrap();
    input.sum(&coarse(input.t, &Lines::new(tail, input.t, 1), &atoms).unwrap())
}

/// Outward-rounded density bounds and the number of scalar pairs used.
#[derive(Debug)]
pub struct Bounds {
    /// Scalar upper bound in units of 10^-12.
    pub scalar_up: u64,
    /// Profile upper bound in units of 10^-12.
    pub upper: u64,
    /// Profile upper bound in units of 10^-8.
    pub ceil: u64,
    pub pairs: usize,
}

fn validate_orders(units: &[Unit], orders: &[u64]) -> Result<(), String> {
    for (i, &d) in orders.iter().enumerate() {
        if !(2..=200).contains(&d) || d.gcd(&12) == 1 {
            return Err(format!("ORDERS entry {d}: unsupported profile order"));
        }
        if orders[..i].contains(&d) {
            return Err(format!("ORDERS entry {d}: duplicate requested order"));
        }
        if units.iter().filter(|u| u.d == d).count() != 1 {
            return Err(format!("ORDERS entry {d}: expected exactly one unit"));
        }
    }
    Ok(())
}

/// Evaluate selected unit orders modulo 12. Each order must identify one
/// unit. `k` sets the scalar convolution precision (1..=17).
pub fn solve(
    input: &Input,
    limit: usize,
    orders: &[u64],
    k: u32,
    paired: bool,
) -> Result<Bounds, String> {
    if !(1..=17).contains(&k) || limit == 0 {
        return Err("expected positive LIMIT and K between 1 and 17".into());
    }
    validate_orders(&input.units, orders)?;
    let den = denominator(orders, input.t)?;
    let (selected, other): (Vec<_>, Vec<_>) =
        input.units.iter().partition(|u| orders.contains(&u.d));
    let atoms = product(&selected, 12)?;
    let joined;
    let mut pairs = 0;
    let other = if paired {
        joined = units::paired(&other);
        let replaced = other.partition_point(|u| u.d <= 200);
        // Each disjoint pair replaces two units by one.
        pairs = replaced - joined.len();
        joined
            .iter()
            .chain(other[replaced..].iter().copied())
            .collect()
    } else {
        other
    };
    let (rows, tail) = rayon::join(
        || base::build(input, limit),
        || Tail::new(units::convolve(&other, k), input.threshold),
    );
    let lines = Lines::new(&tail, input.t, den);
    eprintln!(
        "K={k} tail={} vectors={} den={den}",
        tail.cdf.len() - 1,
        atoms.len()
    );
    let coarse = coarse(input.t, &lines, &atoms).ok_or(OVERFLOW)?;
    let baseline = input.sum(&coarse);
    // The scalar estimate is valid separately for every profile with
    // this total. Replace it only where the fine estimate is better.
    let gain: u128 = rows
        .par_iter()
        .map(|&(p, v)| {
            let diff = fine(&v, &atoms, &lines)?.saturating_sub(coarse[total(&v)]);
            Some(p as u128 * diff as u128)
        })
        .sum::<Option<u128>>()
        .ok_or(OVERFLOW)?;
    assert!(gain <= F_SQUARED);
    let def = &baseline + (&input.mass * gain / F);
    Ok(Bounds {
        scalar_up: input.ceiling(&baseline, 12),
        upper: input.ceiling(&def, 12),
        ceil: input.ceiling(&def, 8),
        pairs,
    })
}

#[test]
fn rejects_large_product_with_small_denominator() {
    let units = [12, 24, 36, 48, 60].map(|d| Unit::new(d, &[d + 1]));
    let selected = units.iter().collect::<Vec<_>>();
    assert_eq!(
        product(&selected, 12).err(),
        Some("ORDERS: too many profile atoms")
    );
}

#[test]
fn combined_orders_must_fit_including_rounding() {
    let orders = [190, 178, 166, 142, 130, 122, 106];
    assert_eq!(denominator(&orders, 65520).unwrap_err(), OVERFLOW);
    assert_eq!(denominator(&[200; 9], 1).unwrap_err(), OVERFLOW);
    assert_eq!(denominator(&[10], u64::MAX / 10).unwrap(), 10);
    assert_eq!(denominator(&[12], u64::MAX / 12).unwrap_err(), OVERFLOW);
}

#[test]
fn reject_ambiguous_missing_and_duplicate_orders() {
    // Reproduce the base-3 multiplicities without loading the histogram.
    let units = [
        Unit::new(8, &[41]),
        Unit::new(78, &[79]),
        Unit::new(78, &[157]),
    ];
    for (orders, error) in [
        ([78, 2], "ORDERS entry 78: expected exactly one unit"),
        ([8, 2], "ORDERS entry 2: expected exactly one unit"),
        ([8, 8], "ORDERS entry 8: duplicate requested order"),
        ([300, 2], "ORDERS entry 300: unsupported profile order"),
    ] {
        assert_eq!(validate_orders(&units, &orders).unwrap_err(), error);
    }
    validate_orders(&units, &[8]).unwrap();
}

#[test]
fn two_units_against_all_hit_assignments() {
    // Two same-order primes (allow collisions), then a second unit.
    let a = Unit::new(8, &[17, 41]);
    let b = Unit::new(6, &[7]);
    let den = a.d * b.d;
    let atoms = product(&[&a, &b], 12).unwrap();
    let v = [2, 1, 0, 0, 1, 3, 2, 0, 1, 1, 0, 1];
    let mut direct = [0u64; 13];
    for x in 0..17 {
        for y in 0..41 {
            for z in 0..7 {
                // r mod 24 runs over both lifts of each class mod 12.
                let live: u64 = (0..24)
                    .filter(|&r| r % 8 != x && r % 8 != y && r % 6 != z)
                    .map(|r| v[r % 12] as u64)
                    .sum();
                for (t, entry) in direct.iter_mut().enumerate().skip(1) {
                    *entry += (2 * t as u64).saturating_sub(live)
                }
            }
        }
    }
    for (t, &n) in direct.iter().enumerate().skip(1) {
        let lines = Lines::new(&Tail::new(vec![(F, F)], (t as u64) << SHIFT), 12, den);
        let estimate = fine(&v, &atoms, &lines).unwrap();
        let exact = (n as u128 * F as u128 / (17 * 41 * 7 * 2 * t as u128)) as u64;
        assert!(estimate <= exact && exact - estimate < 10_000);
    }
}

#[test]
fn order_eight_strictness_witnesses() {
    // Hit classes, survivors and lower endpoints of the eight-place theta
    // intervals in the two witness tables of the v2 paper.
    fn check(b: u64, q: u64, period: u64, hits: &[(u64, u64)], expected: &[u64], lo: u64) {
        assert_eq!(units::order(b, q), 8);
        let mut live = vec![true; period as usize];
        for &(p, hit) in hits {
            let d = units::order(b, p);
            assert!(hit < d && period.is_multiple_of(d));
            for r in (hit..period).step_by(d as usize) {
                live[r as usize] = false;
            }
        }
        let survivors: Vec<_> = (0..period).filter(|&r| live[r as usize]).collect();
        assert_eq!(survivors, expected);
        // Repeat the period twice so that even a half-count is an integer
        // at which the supporting line evaluates the deficit directly.
        let t = 2 * period;
        let mut v = [0; 12];
        for r in survivors {
            v[r as usize % 12] += 2;
        }
        let (_, threshold) = units::sieve_and_threshold(b, t);
        assert_eq!(
            u128::from(threshold) * 100_000_000 / u128::from(t << SHIFT),
            u128::from(lo)
        );
        let n = total(&v) as u64;
        assert!((n << SHIFT) / 2 < threshold && threshold < (n << SHIFT));
        let den = 8;
        let atoms = product(&[&Unit::new(8, &[q])], 12).unwrap();
        let lines = Lines::new(&Tail::new(vec![(F, F)], threshold), t, den);
        assert_eq!(coarse(t, &lines, &atoms).unwrap()[n as usize], 0);
        assert!(fine(&v, &atoms, &lines).unwrap() > 0);
    }
    check(
        3,
        41,
        36,
        &[
            (13, 0),
            (5, 0),
            (7, 1),
            (757, 8),
            (73, 10),
            (19, 11),
            (37, 5),
        ],
        &[2, 14],
        4_464_563,
    );
    check(
        5,
        313,
        12,
        &[(3, 0), (31, 1), (13, 3), (7, 3)],
        &[5],
        6_540_467,
    );
    check(
        6,
        1297,
        12,
        &[(7, 0), (43, 2), (37, 3), (31, 3)],
        &[1],
        7_281_389,
    );
    check(
        7,
        1201,
        36,
        &[
            (19, 0),
            (5, 3),
            (43, 4),
            (37, 8),
            (1063, 7),
            (13, 2),
            (181, 8),
        ],
        &[1, 5, 13, 29],
        7_907_830,
    );
    check(
        10,
        73,
        12,
        &[(11, 0), (37, 2), (101, 3)],
        &[1, 9],
        9_357_293,
    );
}

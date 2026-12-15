//! Rebuild v1.4.0 units independently. At common order d only the number
//! of different hit residues matters until a profile is requested.
use super::*;
use std::fmt::Write;

#[derive(Clone)]
pub struct Unit {
    pub d: u64,
    pub qs: Vec<u64>,
    pub tab: Vec<(u64, u64)>, // increasing number of distinct hits, including zero
}

pub fn up(a: u64, b: u64) -> u64 {
    u64::try_from((a as u128 * F as u128).div_ceil(b as u128)).unwrap()
}
pub fn down(a: u64, b: u64) -> u64 {
    weighted_mean(a as u128 * b as u128)
}

impl Unit {
    pub fn new(d: u64, qs: &[u64]) -> Self {
        let mut counts = vec![BigUint::from(1u32)];
        let mut den = BigUint::from(1u32);
        for &q in qs {
            den *= q;
            counts.push(BigUint::ZERO);
            for k in (0..counts.len()).rev() {
                counts[k] *= q - d + k as u64;
                if k > 0 {
                    let term = &counts[k - 1] * (d + 1 - k as u64);
                    counts[k] += term;
                }
            }
        }
        assert_eq!(counts.iter().sum::<BigUint>(), den);
        let tab = counts
            .iter()
            .enumerate()
            .map(|(k, w)| {
                (
                    up(d - k as u64, d),
                    ((w << 62usize) / &den).to_u64().unwrap(),
                )
            })
            .collect();
        Unit {
            d,
            qs: qs.to_vec(),
            tab,
        }
    }
}

fn power(mut b: u64, mut n: u64, q: u64) -> u64 {
    let mut a = 1;
    while n > 0 {
        if n & 1 == 1 {
            a = a * b % q
        }
        b = b * b % q;
        n >>= 1;
    }
    a
}

pub fn order(b: u64, q: u64) -> u64 {
    let mut d = q - 1;
    let mut m = d;
    let mut p = 2;
    while m > 1 {
        if p * p > m {
            p = m
        }
        if m.is_multiple_of(p) {
            while m.is_multiple_of(p) {
                m /= p
            }
            while d.is_multiple_of(p) && power(b, d / p, q) == 1 {
                d /= p
            }
        }
        p += 1;
    }
    assert_eq!(power(b, d, q), 1);
    d
}

pub(super) fn sieve_and_threshold(b: u64, t: u64) -> (Vec<bool>, u64) {
    let mut prime = vec![true; 1_000_000];
    // 100 atanh terms as in witness.rs, all divisions down.
    let (a, c) = (b as u128 - 1, b as u128 + 1);
    let scale = 10u128.pow(26);
    let mut x = scale * a / c;
    let mut theta = 0;
    for j in 0..100 {
        theta += 2 * x / (2 * j + 1);
        x = x * a * a / (c * c);
    }
    for q in 2..prime.len() {
        if !prime[q] {
            continue;
        }
        for i in (2 * q..prime.len()).step_by(q) {
            prime[i] = false;
        }
        let q = q as u64;
        theta = theta * (q - 1) as u128 / q as u128;
    }
    let threshold = (((BigUint::from(theta) * t) << SHIFT) / scale)
        .to_u64()
        .unwrap();
    (prime, threshold)
}

type UnitData = (Vec<Unit>, u64, (u64, u64));

pub fn load(b: u64, base: &[u64], t: u64, sums: &str) -> Result<UnitData, String> {
    let (prime, threshold) = sieve_and_threshold(b, t);
    let mut groups = BTreeMap::<u64, Vec<u64>>::new();
    let mut cap = (1, 1);
    let mut seen = 0;
    let mut blocked = 0;
    for (q, &is_prime) in prime.iter().enumerate().skip(2) {
        if !is_prime {
            continue;
        }
        let q = q as u64;
        if (b * (b - 1)).is_multiple_of(q) {
            cap.0 *= q - 1;
            cap.1 *= q;
            blocked += 1
        } else if base.contains(&q) {
            seen += 1
        } else {
            groups.entry(order(b, q)).or_default().push(q)
        }
    }
    assert_eq!(seen, base.len());
    let added = prime[2..].iter().filter(|&&p| p).count() - base.len() - blocked;
    let mut units = vec![];
    for (d, qs) in groups {
        let size = if prime[d as usize] && !t.is_multiple_of(d) {
            qs.len()
        } else if d <= 200 {
            3
        } else {
            1
        };
        for g in qs.chunks(size) {
            units.push(Unit::new(d, g))
        }
    }
    let mut raw = format!("{} {}\n", units.len(), added);
    let mut list = String::new();
    for u in &units {
        for q in &u.qs {
            write!(list, "{q} ").unwrap();
        }
        assert!(u.tab.last().unwrap().0 > 0);
        writeln!(raw, "{}", u.tab.len()).unwrap();
        for (h, w) in u.tab.iter().rev() {
            writeln!(raw, "{h} {w}").unwrap();
        }
    }
    list.pop();
    list.push('\n');
    verify(b, sums, "primes", &list)?;
    verify(b, sums, "units", &raw)?;
    Ok((units, threshold, cap))
}

// romconv's log cells. Lower masses, upper values, Jensen within each cell.
pub fn convolve(units: &[&Unit], k: u32) -> Vec<(u64, u64)> {
    assert!((1..=17).contains(&k));
    let mut bins = vec![(0u64, 0u128); 64 << k];
    let mut touched = Vec::new();
    let mut atoms = vec![(F, F)];
    for u in units {
        for &(x, p) in &atoms {
            for &(h, w) in &u.tab {
                let m = down(p, w);
                if m == 0 {
                    continue;
                }
                let y = u64::try_from((x as u128 * h as u128).div_ceil(F as u128)).unwrap();
                let l = y.ilog2();
                let mantissa = (y >> l.saturating_sub(k)) & ((1 << k) - 1);
                let i = ((l + 1) << k) as usize | mantissa as usize;
                let bin = &mut bins[i];
                if bin.0 == 0 {
                    touched.push(i)
                }
                bin.0 += m;
                bin.1 += m as u128 * y as u128;
            }
        }
        atoms.clear();
        for i in touched.drain(..) {
            let (p, s) = std::mem::take(&mut bins[i]);
            assert!(p <= F && s <= F_SQUARED);
            atoms.push((u64::try_from(s.div_ceil(p as u128)).unwrap(), p));
        }
    }
    atoms
}

// One larger scalar unit made of disjoint order-d and order-e units.
// When each has a single distinct hit, CRT retains the exact overlap.
// Otherwise average over their relative shift given their two hit counts.
// That second Jensen step gives exactly the product of scalar factors.
fn pair(a: &Unit, b: &Unit) -> Unit {
    let (d, e) = (a.d, b.d);
    let g = d.gcd(&e);
    let mut tab = vec![];
    for (i, &(_, p)) in a.tab.iter().enumerate() {
        for (j, &(_, q)) in b.tab.iter().enumerate() {
            let w = down(p, q);
            if i == 1 && j == 1 {
                let h = d * e - d - e;
                tab.push((up(h + g, d * e), w / g));
                tab.push((
                    up(h, d * e),
                    u64::try_from(w as u128 * (g - 1) as u128 / g as u128).unwrap(),
                ));
            } else {
                tab.push((up((d - i as u64) * (e - j as u64), d * e), w));
            }
        }
    }
    Unit {
        d: d.lcm(&e),
        qs: [a.qs.as_slice(), b.qs.as_slice()].concat(),
        tab,
    }
}

pub fn paired(other: &[&Unit]) -> Vec<Unit> {
    // Greedy disjoint matching on the conditional variance from one hit
    // in each group. Ranking has no bearing on the validity of a pair.
    let n = other.partition_point(|u| u.d <= 200);
    let mut candidates = vec![];
    for i in 0..n {
        for j in i + 1..n {
            let (a, b) = (other[i], other[j]);
            let g = a.d.gcd(&b.d);
            if g > 1 {
                let score = down(a.tab[1].1, b.tab[1].1) as u128 * (g - 1) as u128
                    / (a.d * b.d).pow(2) as u128;
                candidates.push((score, i, j));
            }
        }
    }
    candidates.sort_unstable_by(|a, b| b.cmp(a));
    let mut taken = vec![false; n];
    let mut out = vec![];
    for (_, i, j) in candidates {
        if taken[i] || taken[j] {
            continue;
        }
        taken[i] = true;
        taken[j] = true;
        out.push(pair(other[i], other[j]));
    }
    eprintln!(
        "paired={} max_primes={}",
        out.len(),
        out.iter().map(|u| u.qs.len()).max().unwrap()
    );
    out.extend((0..n).filter(|&i| !taken[i]).map(|i| other[i].clone()));
    out
}

#[test]
fn larger_unit_against_direct_intersections() {
    let joint = pair(&Unit::new(4, &[5]), &Unit::new(6, &[7]));
    let extra = Unit::new(3, &[13]);
    let tail = Tail::new(convolve(&[&joint, &extra], 10), 5 << SHIFT);
    for v in 1..=24 {
        let mut deficit = 0;
        for x in 0..5 {
            for y in 0..7 {
                let count = (0..12).filter(|&r| r % 4 != x && r % 6 != y).count() as u64;
                for z in 0..13 {
                    let n = if z < 3 { 2 } else { 3 };
                    deficit += (5u64 * 36).saturating_sub(v * count * n);
                }
            }
        }
        let exact = (F as u128 * deficit as u128 / (5 * 7 * 13 * 5 * 36)) as u64;
        let bound = tail.deficit(v << SHIFT);
        assert!(bound <= exact && exact - bound < 1000);
    }
}

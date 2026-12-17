// Condition on the surviving mod-4 class being 0. In coordinates n=4k,
// a prime q forbids k=a mod d with probability 1/q for each a.
use num_integer::{gcd, lcm};
use std::collections::BTreeMap as Map;

pub fn period(q: u64) -> u64 {
    let mut x = 16 % q;
    for d in 1..q {
        if x == 1 {
            return d;
        }
        x = x * 16 % q;
    }
    panic!("bad pinned prime")
}

// Enumerate active subsets. Translation lets us fix the first hit to zero.
#[allow(clippy::manual_is_multiple_of)] // Keep the standalone checker’s congruence test verbatim.
fn phases(ds: &[u64], a: &mut Vec<u64>, len: u64, w: u64, out: &mut Map<u64, u64>) {
    if a.len() < ds.len() {
        let d = ds[a.len()];
        for i in 0..if a.is_empty() { 1 } else { d } {
            a.push(i);
            phases(ds, a, len, if a.len() == 1 { w * d } else { w }, out);
            a.pop();
        }
        return;
    }
    // Inclusion-exclusion: compatible congruences intersect in one CRT class.
    let mut left = len as i64;
    'subset: for mask in 1u32..1 << ds.len() {
        let mut m = 1;
        for i in 0..ds.len() {
            if mask >> i & 1 == 0 {
                continue;
            }
            for j in 0..i {
                if mask >> j & 1 != 0 && a[i].abs_diff(a[j]) % gcd(ds[i], ds[j]) != 0 {
                    continue 'subset;
                }
            }
            m = lcm(m, ds[i]);
        }
        let size = (len / m) as i64;
        left += if mask.count_ones() % 2 == 0 {
            size
        } else {
            -size
        };
    }
    *out.entry(left.try_into().unwrap()).or_default() += w;
}

pub struct Law {
    pub len: u64,
    pub total: u64,
    pub counts: Map<u64, u64>,
}

pub fn unit(qs: &[u64]) -> Law {
    let mut pairs: Vec<_> = qs.iter().map(|&q| (period(q), q)).collect();
    pairs.sort_unstable_by(|a, b| b.cmp(a));
    let len = pairs.iter().fold(1, |l, &(d, _)| lcm(l, d));
    let mut counts = Map::new();
    for mask in 0..1usize << qs.len() {
        let mut ds = vec![];
        let mut w = 1;
        for (i, &(d, q)) in pairs.iter().enumerate() {
            if mask >> i & 1 == 0 {
                w *= q - d
            } else {
                ds.push(d)
            }
        }
        phases(&ds, &mut vec![], len, w, &mut counts);
    }
    let total = qs.iter().product();
    assert_eq!(counts.values().sum::<u64>(), total);
    assert_eq!(
        counts
            .iter()
            .map(|(&n, &w)| n as u128 * w as u128)
            .sum::<u128>(),
        len as u128 * qs.iter().map(|q| (q - 1) as u128).product::<u128>()
    );
    Law { len, total, counts }
}

// Return surviving counts by k mod 3 (or one scalar for coprime periods).
fn base_group(qs: &[u64], l: usize) -> Map<[u64; 3], u128> {
    let mut masks = Map::from([((1u32 << l) - 1, 1u128)]);
    for &q in qs {
        let d = period(q) as usize;
        assert_eq!(l % d, 0);
        let mut next = Map::new();
        for (bits, w) in masks {
            *next.entry(bits).or_default() += w * (q as usize - d) as u128;
            for r in 0..d {
                let mut b = bits;
                for j in (r..l).step_by(d) {
                    b &= !(1 << j)
                }
                *next.entry(b).or_default() += w;
            }
        }
        masks = next;
    }
    let mut law = Map::new();
    for (bits, w) in masks {
        let mut v = [0; 3];
        for j in 0..l {
            v[j % gcd(l, 3)] += ((bits >> j) & 1) as u64
        }
        *law.entry(v).or_default() += w;
    }
    assert_eq!(
        law.values().sum::<u128>(),
        qs.iter().map(|&q| q as u128).product()
    );
    law
}

// Entries are weighted absolute-value terms with argument x/den.
// All phases have equal weight. Keep the phase sum until final normalization.
#[derive(Default)]
pub struct Gap {
    pub coarse: Map<u64, u128>,
    pub fine: Map<u64, u128>,
}
impl Gap {
    fn add(&mut self, x: u64, y: u64, w: u128) {
        *self.coarse.entry(x).or_default() += w;
        *self.fine.entry(y).or_default() += w;
    }
}

pub fn base(include_joint: bool) -> (Gap, Gap, Gap, u128) {
    let nine = base_group(&[7, 13, 37, 109, 19, 73], 9);
    let fifteen = base_group(&[31, 11, 41, 61, 151], 15);
    let twelve = base_group(&[17, 257, 97, 241], 12);
    let seven = base_group(&[29, 113, 43, 127], 7);
    let thirteen = base_group(&[8191, 53, 157], 13);
    let mut scalar = Map::new();
    for (a, w) in seven {
        for (b, v) in &thirteen {
            *scalar.entry(a[0] * b[0]).or_insert(0u128) += w * v
        }
    }
    let mut triples = Map::new();
    let mut pairs = Map::new();
    for (a, w) in nine {
        for (b, v) in &fifteen {
            let ab: [u64; 3] = std::array::from_fn(|i| a[i] * b[i]);
            for (c, z) in &twelve {
                let t: u64 = (0..3).map(|i| ab[i] * c[i]).sum();
                for i in 0..3 {
                    let weight = w * v * z;
                    *triples.entry((t, ab[i], c[i])).or_insert(0u128) += weight;
                    if include_joint {
                        // 673 deletes one of four slots in residue i. For each
                        // 331 residue j, subtract only its remaining survivors.
                        for j in 0..3 {
                            for (removed, count) in [(ab[i], c[i]), (0, 4 - c[i])] {
                                if count == 0 {
                                    continue;
                                }
                                let remaining = ab[j] * c[j] - if i == j { removed } else { 0 };
                                let five_y = 5 * (t - removed) - remaining;
                                *pairs.entry((t, five_y)).or_insert(0u128) +=
                                    weight * count as u128;
                            }
                        }
                    }
                }
            }
        }
    }
    // Each state appears three times. Thin the independent scalar law uniformly across
    // all phases to stay within u128.
    let mass = [
        7u128, 13, 37, 109, 19, 73, 31, 11, 41, 61, 151, 17, 257, 97, 241,
    ]
    .iter()
    .product::<u128>();
    assert_eq!(triples.values().sum::<u128>(), 3 * mass);
    let scale = 1u128 << 36;
    let sm = scalar.values().sum::<u128>();
    let mut p = Gap::default();
    let mut q = Gap::default();
    for ((t, b, c), w) in triples {
        for (&s, &v) in &scalar {
            let weight = w * (v * scale / sm);
            p.add(14 * t * s, (15 * t - 3 * b * c) * s, weight);
            // Of four slots above this residue, c have b*s survivors.
            if c > 0 {
                q.add(11 * t * s, 12 * (t - b) * s, weight * c as u128)
            }
            if c < 4 {
                q.add(11 * t * s, 12 * t * s, weight * (4 - c) as u128)
            }
        }
    }
    let mut joint = Gap::default();
    if include_joint {
        assert_eq!(pairs.values().sum::<u128>(), 36 * mass);
        for ((t, five_y), w) in pairs {
            for (&s, &v) in &scalar {
                joint.add(154 * t * s, 36 * five_y * s, w * (v * scale / sm));
            }
        }
    }
    (p, q, joint, scale * mass)
}

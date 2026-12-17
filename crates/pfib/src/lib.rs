//! Density certificate for sums of primes and Fibonacci numbers, including F_0.
fn gcd(mut a: usize, mut b: usize) -> usize {
    while b != 0 {
        (a, b) = (b, a % b);
    }
    a
}
fn word(q: usize) -> Vec<usize> {
    let mut w = vec![];
    let (mut a, mut b) = (0, 1);
    loop {
        w.push(a);
        (a, b) = (b, (a + b) % q);
        if (a, b) == (0, 1) {
            return w;
        }
        debug_assert!(w.len() / q < q, "Pisano period exceeds state space");
    }
}
const S: u128 = 1_000_000_000_000_000;
fn log_lower() -> u128 {
    // r < golden ratio since r^2-r-1 < 0. Round each positive term down.
    let r = 1_618_033_988_749_894;
    assert!(r * r < r * S + S * S);
    let z = (r - S) * S / (r + S);
    let mut p = z;
    let mut l = 0;
    for i in 0..16 {
        l += 2 * p / (2 * i + 1);
        p = p * z / S * z / S;
    }
    l
}
use num_bigint::BigUint;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
pub const DEFAULT: &str = "2,3,7,17,19,23,5,11,31";
pub fn parse(s: &str) -> Vec<usize> {
    try_parse(s).expect("comma-separated primes")
}
pub fn try_parse(s: &str) -> Result<Vec<usize>, String> {
    s.split(',')
        .map(|q| q.trim().parse().map_err(|_| format!("invalid prime {q:?}")))
        .collect()
}

// Group indices by phase mod g before packing. Each phase then takes
// ceil((period/g)/64) words, even when the period is not a multiple of 64.
struct Side {
    m: usize,
    d: usize,
    qs: Vec<usize>,
    words: Vec<Vec<usize>>,
}
impl Side {
    fn new(qs: Vec<usize>) -> Self {
        let words: Vec<_> = qs.iter().copied().map(word).collect();
        let d = words.iter().fold(1, |d, w| d / gcd(d, w.len()) * w.len());
        Self {
            m: qs.iter().product(),
            d,
            qs,
            words,
        }
    }
    fn profiles(&self, g: usize, lo: usize, hi: usize) -> HashMap<Vec<u64>, u64> {
        let n = (self.d / g).div_ceil(64);
        let layers: Vec<_> = self
            .words
            .iter()
            .zip(&self.qs)
            .map(|(w, &q)| {
                let mut masks = vec![vec![0u64; n * g]; q];
                for i in 0..self.d {
                    masks[w[i % w.len()]][(i % g) * n + i / g / 64] |= 1 << (i / g % 64);
                }
                masks
            })
            .collect();
        let mut h = HashMap::new();
        let mut row = vec![0; g];
        let mut dead = vec![0; n * g];
        for a in lo..hi {
            dead.fill(0);
            for masks in &layers {
                for (x, y) in dead.iter_mut().zip(&masks[a % masks.len()]) {
                    *x |= *y;
                }
            }
            for (x, bits) in row.iter_mut().zip(dead.chunks_exact(n)) {
                *x = (self.d / g) as u64 - bits.iter().map(|w| w.count_ones() as u64).sum::<u64>();
            }
            if let Some(w) = h.get_mut(&row) {
                *w += 1;
            } else {
                h.insert(row.clone(), 1);
            }
        }
        h
    }
}

#[derive(Serialize, Deserialize, Debug, Clone)]
pub struct Piece {
    primes: Vec<usize>,
    lo: usize,
    hi: usize,
    mass: u64,
    first: u64,
    zeros: u64,
    low: u64,
    sum: u64,
    coarse_low: u64,
    coarse_sum: u64,
}
pub struct Plan {
    primes: Vec<usize>,
    base: Side,
    unit: Side,
    g: usize,
    m: u64,
    t: u64,
    phi: u64,
}
impl Plan {
    pub fn new(primes: Vec<usize>) -> Self {
        Self::try_new(primes).unwrap_or_else(|e| panic!("{e}"))
    }
    pub fn try_new(primes: Vec<usize>) -> Result<Self, String> {
        if primes.is_empty() {
            return Err("at least one prime required".into());
        }
        let mut modulus = 1usize;
        for (i, &q) in primes.iter().enumerate() {
            if q < 2 {
                return Err(format!("prime must be at least 2, got {q}"));
            }
            if !(2..)
                .take_while(|&d| d <= q / d)
                .all(|d| !q.is_multiple_of(d))
            {
                return Err(format!("{q} is not prime"));
            }
            if primes[..i].contains(&q) {
                return Err(format!("duplicate prime {q}"));
            }
            modulus = modulus.checked_mul(q).ok_or("modulus too large")?;
        }
        let (u, b) = primes
            .iter()
            .copied()
            .partition(|q| [5, 11, 31].contains(q));
        let base = Side::new(b);
        let unit = Side::new(u);
        let g = gcd(base.d, unit.d);
        let m = modulus as u64;
        let t = (base.d / g).checked_mul(unit.d).ok_or("period too large")? as u64;
        let phi = primes.iter().map(|q| (q - 1) as u64).product();
        m.checked_mul(t).ok_or("M*T must fit u64")?;
        Ok(Self {
            primes,
            base,
            unit,
            g,
            m,
            t,
            phi,
        })
    }
    pub fn size(&self) -> usize {
        self.base.m
    }
    fn cap(&self) -> u128 {
        (self.phi * self.t) as u128 * log_lower()
    }
    pub fn piece(&self, lo: usize, hi: usize) -> Piece {
        assert!(lo < hi && hi <= self.size(), "invalid piece range");
        let mut p = Piece {
            primes: self.primes.clone(),
            lo,
            hi,
            mass: 0,
            first: 0,
            zeros: 0,
            low: 0,
            sum: 0,
            coarse_low: 0,
            coarse_sum: 0,
        };
        let unit = self.unit.profiles(self.g, 0, self.unit.m);
        let mut groups = HashMap::new();
        for (row, &w) in &unit {
            let (v, n) = groups
                .entry(row.iter().sum::<u64>())
                .or_insert((vec![0; self.g], 0));
            for (x, y) in v.iter_mut().zip(row) {
                *x += y * w;
            }
            *n += w;
        }
        let cap = self.cap();
        for (row, w) in self.base.profiles(self.g, lo, hi) {
            let dot = |v: &[u64]| row.iter().zip(v).map(|(x, y)| x * y).sum::<u64>();
            for (v, n) in &unit {
                let x = dot(v);
                let weight = w * n;
                p.mass += weight;
                p.first += weight * x;
                if x == 0 {
                    p.zeros += weight;
                }
                if (x * self.m) as u128 * S < cap {
                    p.low += weight;
                    p.sum += weight * x;
                }
            }
            // Sum the conditional vectors before clipping, without dividing by n.
            for (v, n) in groups.values() {
                let x = dot(v);
                if x as u128 * self.m as u128 * S < cap * (*n as u128) {
                    p.coarse_low += w * n;
                    p.coarse_sum += w * x;
                }
            }
        }
        p
    }
    pub fn validate(&self, p: &Piece, lo: usize, hi: usize) -> bool {
        // Each surviving base index repeats T/base.d times with phi(unit) choices.
        let unit_phi: u64 = self.unit.qs.iter().map(|q| (q - 1) as u64).product();
        let per_base = unit_phi * self.t;
        if p.primes != self.primes
            || (p.lo, p.hi) != (lo, hi)
            || lo >= hi
            || hi > self.size()
            || p.mass != ((hi - lo) * self.unit.m) as u64
            || !p.first.is_multiple_of(per_base / self.base.d as u64)
            || p.first > (hi - lo) as u64 * per_base
            || p.first > self.phi * self.t
            || self.phi * self.t - p.first > (self.size() - (hi - lo)) as u64 * per_base
            || p.zeros > p.low
            || p.low > p.mass
            || p.coarse_low > p.mass
            || p.sum > p.first
            || p.coarse_sum > p.first
        {
            return false;
        }
        // Exact counts are integral. Coarse groups clip their averages instead.
        let cap = self.cap();
        let scale = self.m as u128 * S;
        let cut = cap.div_ceil(scale) as u64;
        let positive = p.low - p.zeros;
        let high = p.mass - p.low;
        let coarse_high = p.mass - p.coarse_low;
        let scaled = |x: u64| BigUint::from(x) * scale;
        let threshold = |n: u64| BigUint::from(n) * cap;
        // Either coarse subset must contain enough nonzeros and exact highs.
        // This also enforces Jensen: grouping cannot improve the exact bound.
        let minimum = |n: u64| {
            let kept = p.sum.saturating_sub(p.low.saturating_sub(n) * (cut - 1));
            let added = n.saturating_sub(p.low);
            (kept + added * cut).max(n.saturating_sub(p.zeros))
        };
        p.sum >= positive
            && p.sum <= positive * (cut - 1)
            && p.first - p.sum >= high * cut
            && p.first - p.sum <= high * self.t
            && p.coarse_sum >= minimum(p.coarse_low)
            && p.first - p.coarse_sum >= minimum(coarse_high)
            && (high != 0 || coarse_high == 0)
            && (p.low != 0 || p.coarse_low == 0)
            && (if p.coarse_low == 0 {
                p.coarse_sum == 0
            } else {
                scaled(p.coarse_sum) < threshold(p.coarse_low)
            })
            && scaled(p.first - p.coarse_sum) >= threshold(coarse_high)
            && p.first - p.coarse_sum <= coarse_high * self.t
            && (self.g != 1 || (p.low, p.sum) == (p.coarse_low, p.coarse_sum))
    }
    pub fn merge(&self, parts: Vec<Piece>) -> String {
        self.try_merge(parts).unwrap_or_else(|e| panic!("{e}"))
    }
    pub fn try_merge(&self, mut parts: Vec<Piece>) -> Result<String, String> {
        parts.sort_by_key(|p| p.lo);
        let mut at = 0;
        for p in &parts {
            if p.lo != at {
                return Err(format!(
                    "gap or overlap at {at}, next piece starts at {}",
                    p.lo
                ));
            }
            if !self.validate(p, at, p.hi) {
                return Err(format!(
                    "invalid piece {}..{}: inconsistent range, counts or clipped sums",
                    p.lo, p.hi
                ));
            }
            at = p.hi;
        }
        if at != self.size() {
            return Err(format!(
                "incomplete coverage: stopped at {at}, expected {}",
                self.size()
            ));
        }
        let total = |f: fn(&Piece) -> u64| parts.iter().map(f).sum::<u64>();

        let first = total(|p| p.first);
        if total(|p| p.mass) != self.m || first != self.t * self.phi {
            return Err("piece totals disagree with M or T*phi(M)".into());
        }
        let bound = |low, sum| {
            let cap = BigUint::from(self.cap());
            let den = &cap * self.m;
            let num = cap * (self.m - low) + BigUint::from(sum) * self.m * S;
            assert!(num <= den, "clipped bound exceeds one");
            let a = (num * 1_000_000_000_000u64 + &den - 1u32) / den;
            let v = u64::try_from(a).unwrap();
            format!("{}.{:012}", v / 1_000_000_000_000, v % 1_000_000_000_000)
        };
        let (low, sum) = (total(|p| p.low), total(|p| p.sum));
        Ok(format!("q={:?} M={} phi={} T={} first={first} zeros={} low={low} sum={sum} coarse={} upper<={}",self.primes,self.m,self.phi,self.t,total(|p|p.zeros),bound(total(|p|p.coarse_low),total(|p|p.coarse_sum)),bound(low,sum)))
    }
    pub fn upper(&self) -> String {
        self.merge(vec![self.piece(0, self.size())])
    }
}
pub fn check() {
    let s = Plan::new(parse(DEFAULT)).upper();
    assert!(s.ends_with(
        "zeros=4698 low=38154969 sum=1855328688 coarse=0.988581882770 upper<=0.986970270602"
    ));
}
pub fn sieve(x: usize) {
    let mut primes = vec![!0u64; x / 64 + 1];
    primes[0] &= !3;
    let bit = |v: &[u64], i: usize| v[i / 64] >> (i % 64) & 1 != 0;
    for p in 2.. {
        if p * p > x {
            break;
        }
        if bit(&primes, p) {
            for n in (p * p..=x).step_by(p) {
                primes[n / 64] &= !(1 << (n % 64));
            }
        }
    }
    let mut sums = vec![0u64; primes.len()];
    let (mut a, mut b) = (0, 1);
    let mut fib = vec![];
    while a <= x {
        if fib.last() != Some(&a) {
            fib.push(a);
            let (off, k) = (a / 64, a % 64);
            let mut carry = 0;
            for (dst, &src) in sums[off..].iter_mut().zip(&primes) {
                *dst |= (src << k) | carry;
                carry = if k == 0 { 0 } else { src >> (64 - k) };
            }
        }
        (a, b) = (b, a + b);
    }
    for n in 0..=x.min(10_000) {
        let trial = |p: usize| {
            p >= 2
                && (2..)
                    .take_while(|d| d * d <= p)
                    .all(|d| !p.is_multiple_of(d))
        };
        assert_eq!(bit(&sums, n), fib.iter().any(|&f| f <= n && trial(n - f)));
    }
    let checkpoints = [
        (1_000_000, 78498),
        (10_000_000, 664579),
        (100_000_000, 5761455),
        (1_000_000_000, 50847534),
    ];
    for y in checkpoints
        .iter()
        .map(|&(y, _)| y)
        .take_while(|&y| y < x)
        .chain([x])
    {
        let count = |v: &[u64], mask: u64| {
            let full = v[..y / 64]
                .iter()
                .map(|a| (a & mask).count_ones() as u64)
                .sum::<u64>();
            full + (v[y / 64] & mask & (!0u64 >> (63 - y % 64))).count_ones() as u64
        };
        let pi = count(&primes, !0);
        if let Some(&(_, known)) = checkpoints.iter().find(|&&(z, _)| z == y) {
            assert_eq!(pi, known);
        }
        println!(
            "X={y} pi={pi} total={} odd={} distinct_F={}",
            count(&sums, !0),
            count(&sums, 0xaaaaaaaaaaaaaaaa),
            fib.iter().filter(|&&f| f + 2 <= y).count()
        );
    }
}
#[cfg(test)]
fn ceiling(n: u128, d: u128) -> String {
    assert!(n <= d);
    let (mut a, mut rem) = (n / d, n % d);
    for _ in 0..12 {
        rem *= 10;
        a = 10 * a + rem / d;
        rem %= d;
    }
    a += u128::from(rem != 0);
    let scale = 1_000_000_000_000;
    format!("{}.{:012}", a / scale, a % scale)
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn split_and_reject_corruption() {
        let plan = Plan::new(parse("2,3,7,11"));
        let a = plan.piece(0, 19);
        let mut b = plan.piece(19, 42);
        assert_eq!(plan.upper(), plan.merge(vec![b.clone(), a.clone()]));
        assert!(std::panic::catch_unwind(|| plan.merge(vec![a.clone(), a.clone()])).is_err());
        b.first -= 1;
        assert!(std::panic::catch_unwind(|| plan.merge(vec![a.clone(), b.clone()])).is_err());
        b.mass -= 1;
        assert!(!plan.validate(&b, 19, 42));
    }
    #[test]
    fn reject_tampered_low() {
        let plan = Plan::new(vec![2]);
        let mut p = plan.piece(0, 2);
        assert_eq!(p.low, 0);
        p.low = 2;
        assert!(plan
            .try_merge(vec![p])
            .unwrap_err()
            .contains("invalid piece"));
    }
    #[test]
    fn known_answer() {
        check();
    }
    use std::collections::BTreeMap;

    #[test]
    fn redundant_overlap() {
        // Each phase modulo four hits every residue modulo five once.
        let five = word(5);
        for c in 0..4 {
            let mut row: Vec<_> = five.iter().skip(c).step_by(4).copied().collect();
            row.sort();
            assert_eq!(row, [0, 1, 2, 3, 4]);
        }
    }

    #[test]
    fn invalid_scalar() {
        // A scalar product of totals loses phase alignment and changes the clipped tail.
        let plan = Plan::new(parse("2,3,7,11"));
        let piece = plan.piece(0, plan.size());
        let u = word(2);
        let v = word(3);
        let w = word(7);
        let z = word(11);
        let mut actual = vec![];
        let mut scalar = vec![];
        for a in 0..462 {
            let base = |i: usize| a % 2 != u[i % 3] && a % 3 != v[i % 8] && a % 7 != w[i % 16];
            let x = (0..240).filter(|&i| base(i) && a % 11 != z[i % 10]).count();
            let y =
                (0..48).filter(|&i| base(i)).count() * z.iter().filter(|&&j| j != a % 11).count();
            if 2 * x < 60 {
                actual.push(2 * x);
            }
            if y < 60 {
                scalar.push(y);
            }
        }
        assert_eq!(piece.low, actual.len() as u64);
        assert_eq!(2 * piece.sum, actual.iter().sum::<usize>() as u64);
        actual.sort();
        scalar.sort();
        assert_eq!(actual, [52, 52, 52, 52, 56, 56, 56, 56]);
        assert_eq!(scalar, [49, 49, 56, 56, 56, 56, 56, 56, 56, 56]);
    }

    type Law = BTreeMap<[u32; 12], u128>;
    fn profiles(m: usize, d: usize) -> Law {
        let (mut a, mut b) = (0, 1);
        let mut fib = Vec::new();
        for _ in 0..d {
            fib.push(a);
            (a, b) = (b, (a + b) % m);
        }
        assert_eq!((a, b), (0, 1));
        let mut law = Law::new();
        for r in 0..m {
            let mut row = [0; 12];
            for (i, x) in fib.iter().enumerate() {
                if gcd(r + m - x, m) == 1 {
                    row[i % 12] += 1;
                }
            }
            *law.entry(row).or_default() += 1;
        }
        law
    }

    #[test]
    fn crt_join() {
        // Independent composite-modulus recurrence and gcd, then a 12-coordinate join.
        let base = profiles(312018, 144);
        let unit = profiles(1705, 60);
        let mut groups = BTreeMap::new();
        for (row, &weight) in &unit {
            let (v, n) = groups
                .entry(row.iter().sum::<u32>())
                .or_insert(([0u32; 12], 0u128));
            for i in 0..12 {
                v[i] += row[i] * weight as u32;
            }
            *n += weight;
        }
        let m = 531990690u128;
        let cap = 91238400 * 720 * log_lower();
        println!(
            "profiles {} x {}, grouped {}",
            base.len(),
            unit.len(),
            groups.len()
        );
        for coarsen in [true, false] {
            let mut total = 0;
            let mut mass = 0;
            let mut bins = [0u128; 721];
            for (row, w) in &base {
                let mut add = |u: &[u32; 12], k: u128, n: u128| {
                    let x = (0..12).map(|i| row[i] * u[i]).sum::<u32>() as u128;
                    total += w * k * (x * m * S).min(cap * n);
                    mass += w * k * n;
                    if !coarsen {
                        bins[x as usize] += w * k;
                    }
                };
                if coarsen {
                    for (v, n) in groups.values() {
                        add(v, 1, *n);
                    }
                } else {
                    for (v, k) in &unit {
                        add(v, *k, 1);
                    }
                }
            }
            assert_eq!(mass, m);
            println!("coarse={coarsen} upper={}", ceiling(total, m * cap));
            if !coarsen {
                assert_eq!(bins[0], 4698);
                assert_eq!(bins[..60].iter().sum::<u128>(), 38154969);
                assert_eq!(
                    bins[..60]
                        .iter()
                        .enumerate()
                        .map(|(i, n)| i as u128 * n)
                        .sum::<u128>(),
                    1855328688
                );
                assert_eq!(ceiling(total, m * cap), "0.986970270602");
            }
        }
    }
}

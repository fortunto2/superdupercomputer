//! A submeasure of the exact base law. Each group is independent over
//! r mod 12 by CRT. Reorient a partial product before multiplying by an
//! independent affine-invariant law. Discarded mass gets scalar treatment.
use super::*;
use crate::upper::{run, Cfg};
use rayon::prelude::*;

pub type Profile = [u16; 12];
type Row = (u64, Profile);

fn group(b: u64, qs: &[u32], period: &mut u64) -> Vec<Row> {
    let t = qs
        .iter()
        .fold(1u64, |t, &q| t.lcm(&units::order(b, q as u64)));
    let g = t.gcd(&12) as usize;
    assert_eq!(period.gcd(&t), g as u64);
    *period = period.lcm(&t);
    group_law(b, qs, t, g)
}

fn group_law(b: u64, qs: &[u32], t: u64, g: usize) -> Vec<Row> {
    assert!(12usize.is_multiple_of(g) && t.is_multiple_of(g as u64));
    let mut cfg = Cfg::new(b);
    cfg.fuse = 2;
    let hist = run(&cfg, qs, g).unwrap();
    assert_eq!(hist.t, t as usize);
    let mut rows = vec![];
    let mut push = |w: u128, v: Profile| {
        let p = ((BigUint::from(w) * F) / hist.m).to_u64().unwrap();
        if p > 0 {
            rows.push((p, v))
        }
    };
    if g == 1 {
        for (x, w) in hist.h {
            push(w, [x.try_into().unwrap(); 12]);
        }
    } else {
        for (v, w) in hist.fin {
            let mut orbit = vec![];
            for u in [1, 5, 7, 11] {
                for j in 0..g {
                    orbit.push(std::array::from_fn(|s| v[(u * s + j) % g]));
                }
            }
            orbit.sort_unstable();
            orbit.dedup();
            let n = orbit.len() as u128;
            assert_eq!(w % n, 0);
            for p in orbit {
                push(w / n, p);
            }
        }
    }
    rows.sort_unstable_by(|a, b| b.cmp(a));
    assert!(rows.iter().map(|r| r.0).sum::<u64>() <= F);
    eprintln!("group {qs:?} g={g} law={}", rows.len());
    rows
}

fn canon(v: Profile) -> Profile {
    let mut best = v;
    for j in 0..12 {
        if v[j] > best[0] {
            continue;
        }
        for u in [1, 5, 7, 11] {
            if v[j] == best[0] && v[(j + u) % 12] > best[1] {
                continue;
            }
            let w = std::array::from_fn(|s| v[(j + s * u) % 12]);
            best = best.min(w);
        }
    }
    best
}

// Integer cutoff chosen for cost only. Ties broken in lexicographic order.
fn join(a: &[Row], b: &[Row], limit: usize) -> Vec<Row> {
    let width = |p: u64, cut: u64| b.partition_point(|&(q, _)| units::down(p, q) >= cut);
    let (mut lo, mut hi) = (0, F + 1);
    while lo + 1 < hi {
        let mid = (lo + hi) / 2;
        if a.iter()
            .take_while(|r| units::down(r.0, b[0].0) >= mid)
            .map(|r| width(r.0, mid))
            .sum::<usize>()
            > limit
        {
            lo = mid;
        } else {
            hi = mid;
        }
    }
    let mut ties = limit - a.iter().map(|r| width(r.0, hi)).sum::<usize>();
    let mut jobs = vec![];
    for &(p, v) in a {
        let mut n = width(p, hi);
        if ties > 0 && lo > 0 {
            let k = ties.min(width(p, lo) - n);
            n += k;
            ties -= k;
        }
        if n > 0 {
            jobs.push((p, v, n))
        }
    }
    let mut rows: Vec<(Profile, u64)> = jobs
        .into_par_iter()
        .flat_map_iter(|(p, v, n)| {
            b[..n].iter().map(move |&(q, w)| {
                let z = std::array::from_fn(|s| v[s] * w[s]);
                (canon(z), units::down(p, q))
            })
        })
        .collect();
    rows.par_sort_unstable();
    let mut out: Vec<Row> = vec![];
    for (v, p) in rows {
        if let Some(r) = out.last_mut().filter(|r| r.1 == v) {
            r.0 += p
        } else {
            out.push((p, v))
        }
    }
    out.par_sort_unstable_by(|a, b| b.cmp(a));
    out
}

pub(super) fn parse_groups(b: u64, spec: &str, base: &[u64]) -> Result<Vec<Vec<u32>>, String> {
    let (args, hierarchy) = spec.split_once("--hier").ok_or("missing --hier")?;
    if args.trim() != format!("--base {b} --fuse 2 --sigma-limit 16000000") {
        return Err("unexpected --base, --fuse or --sigma-limit".into());
    }
    let mut groups = Vec::new();
    let mut expected = base.iter();
    let mut period = 12u64;
    for (i, part) in hierarchy.split(['/', '|']).enumerate() {
        let error = || format!("invalid --hier group {}", i + 1);
        let mut primes = Vec::new();
        let mut t = 1u64;
        let mut mass = 1u128;
        for field in part.split_whitespace() {
            let q: u32 = field.parse().map_err(|_| error())?;
            if expected.next() != Some(&u64::from(q)) {
                return Err(error());
            }
            mass = mass.checked_mul(u128::from(q)).ok_or_else(error)?;
            t = t.lcm(&units::order(b, u64::from(q)));
            primes.push(q);
        }
        if primes.is_empty() || period.gcd(&t) != t.gcd(&12) {
            return Err(error());
        }
        period = period.lcm(&t);
        groups.push(primes);
    }
    if expected.next().is_some() {
        return Err("incomplete --hier prime list".into());
    }
    Ok(groups)
}

/// Retain up to `limit` pairs per join. Return orbit masses (in units of
/// 2^-62) and their twelve survivor counts, checked against the histogram.
pub fn build(input: &Input, limit: usize) -> Vec<Row> {
    assert!(limit > 0);
    let mut t = 12;
    let mut law = vec![(F, [1; 12])];
    for primes in &input.groups {
        let next = group(input.b, primes, &mut t);
        law = join(&law, &next, limit);
        let mass = law.iter().map(|r| r.0).sum::<u64>();
        assert!(mass <= F);
        eprintln!(
            "period={t} profiles={} retained_ppm={}",
            law.len(),
            mass as u128 * 1_000_000 / F as u128
        );
    }
    assert_eq!(t, input.t);
    // Check containment bin by bin in the released scalar histogram.
    let mut used = vec![0u64; t as usize + 1];
    for &(p, v) in &law {
        used[total(&v)] += p
    }
    for (x, n) in &input.hist {
        assert!(&input.mass * used[*x] <= n * F);
        used[*x] = 0;
    }
    assert!(used.iter().all(|&x| x == 0));
    law
}

pub fn total(v: &Profile) -> usize {
    v.iter().map(|&n| n as usize).sum()
}

#[test]
fn released_groups_against_all_residues() {
    // Whole groups from v1.4.0 dp_args.txt. None has gcd(t,12)=3,
    // so also ask for the period-18 group's coarser law modulo three.
    for (b, qs, g) in [
        (3u64, &[23u32, 67][..], 2usize),
        (3, &[19, 37, 757], 3),
        (6, &[53, 313], 4),
        (3, &[19, 37, 757], 6),
        (3, &[5, 13, 7, 73], 12),
    ] {
        let m = qs.iter().map(|&q| u64::from(q)).product::<u64>();
        // Compute the period directly modulo the product, without order().
        let mut powers = vec![1];
        loop {
            let x = powers.last().unwrap() * b % m;
            if x == 1 {
                break;
            }
            powers.push(x);
        }
        let t = powers.len() as u64;
        assert_eq!(t.gcd(&12), if g == 3 { 6 } else { g as u64 });
        let mut counts = BTreeMap::<Profile, u64>::new();
        for a in 0..m {
            let mut v = [0; 12];
            for (r, &x) in powers.iter().enumerate() {
                if a.abs_diff(x).gcd(&m) == 1 {
                    v[r % g] += 1;
                }
            }
            *counts.entry(std::array::from_fn(|i| v[i % g])).or_default() += 1;
        }
        let law = group_law(b, qs, t, g);
        assert_eq!(law.len(), counts.len());
        for (p, v) in law {
            let n = counts.remove(&v).unwrap();
            assert_eq!(u128::from(p), u128::from(n) * u128::from(F) / u128::from(m));
        }
        assert!(counts.is_empty());
    }
}

#[test]
fn exact_orbits_against_crt() {
    // Includes an order coprime to 12 and three different interfaces.
    let mut t = 12;
    let mut law = vec![(F, [1; 12])];
    for qs in [&[3, 7][..], &[5], &[31]] {
        law = join(&law, &group(2, qs, &mut t), 100_000);
    }
    assert_eq!(t, 60);
    let mut counts = BTreeMap::<Profile, u64>::new();
    let m = 3u64 * 7 * 5 * 31;
    for a in 0..m {
        let mut v = [0; 12];
        let mut r = 1;
        for j in 0..60 {
            if (a + m - r).gcd(&m) == 1 {
                v[j % 12] += 1
            }
            r = 2 * r % m;
        }
        *counts.entry(canon(v)).or_default() += 1;
    }
    assert_eq!(law.len(), counts.len());
    for (p, v) in law {
        let exact = counts[&v] as u128 * F as u128 / m as u128;
        assert!(exact >= p as u128 && exact - (p as u128) < 10_000);
    }
}

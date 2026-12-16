use std::{
    collections::{HashMap, HashSet},
    time::Instant,
};
fn gcd(mut a: u64, mut b: u64) -> u64 {
    while b > 0 {
        (a, b) = (b, a % b)
    }
    a
}
fn lcm(a: u64, b: u64) -> u64 {
    a / gcd(a, b) * b
}
fn prime(q: u64) -> bool {
    q >= 2
        && (2..)
            .take_while(|d| d * d <= q)
            .all(|d| !q.is_multiple_of(d))
}
fn order(b: u64, q: u64) -> u64 {
    assert!(gcd(b, q) == 1);
    let mut r = b % q;
    for k in 1..=q {
        if r == 1 {
            return k;
        }
        r = (r as u128 * b as u128 % q as u128) as u64
    }
    unreachable!()
}
fn u04() {
    let m = 23205;
    assert_eq!(order(2, m), 24);
    assert_eq!((0..m).filter(|&x| gcd(x, m) == 1).count(), 9216);
    let mut h = [0; 25];
    for a in 0..m {
        let n = (0..24).filter(|i| gcd(a + (1 << i), m) == 1).count();
        h[n] += 1
    }
    println!("{h:?}");
}
fn a02() {
    let m = 11184810;
    assert_eq!(order(2, m / 2), 24);
    let rows = [
        7629217, 992077, 6610811, 3292241, 509203, 4442323, 8643209, 10609769, 8101087, 7117807,
        1254341, 762701, 3423373, 3177553, 4507889, 4384979, 10581097, 5050147, 8086751, 10913681,
        1247173, 8253043, 3419789, 1330319, 4506097, 9053767, 5049251, 1730681, 10913233, 3661543,
        8252819, 10219379, 2313487, 1330207, 9545351, 9053711, 1976473, 1730653, 3784439, 3661529,
        4626967, 10280827, 10702091, 2344211, 2554843, 9560713, 9666029, 7576559,
    ];
    let mut seen = HashSet::new();
    for a in rows {
        assert!(a < m && a % 2 == 1 && seen.insert(a));
        for k in 1..=24 {
            let r = (a + m * 2 - (1 << k)) % m;
            let g = gcd(r, m);
            assert!(g > 1 && r != g || g > 1 && !prime(g), "{a} {k}");
        }
    }
    println!("{} disjoint progressions", seen.len());
}
// For each forced prime p, intersect discrete log conditions alpha mod ord_q(p).
fn possible(p: u64, qs: &[u64], r: &[u64], sign: u64) -> bool {
    let (mut a, mut period) = (0, 1);
    for (&q, &v) in qs.iter().zip(r) {
        if p == q {
            continue;
        }
        let target = if sign == 0 { v } else { (q - v) % q };
        let mut x = 1;
        let mut log = None;
        for i in 0..q {
            if x == target {
                log = Some(i);
                break;
            }
            x = x * p % q;
            if x == 1 {
                break;
            }
        }
        let Some(i) = log else { return false };
        let t = order(p, q);
        if a % gcd(period, t) != i % gcd(period, t) {
            return false;
        }
        while a % t != i {
            a += period
        }
        period = lcm(period, t);
    }
    true
}
fn a05() {
    let qs = [
        3, 5, 11, 13, 17, 31, 41, 61, 97, 151, 241, 257, 331, 337, 116191,
    ];
    let a = 47867742232066880047611079u128;
    assert_eq!(
        qs.iter().map(|&q| q as u128).product::<u128>() * 2,
        66483034025018711639862527490
    );
    let period = qs
        .iter()
        .map(|&q| {
            assert!(prime(q));
            order(2, q)
        })
        .fold(1, lcm);
    let mut x = [1; 15];
    let mut counts = [0; 3];
    for k in 0..=period {
        for s in [0, 1] {
            let mut r = [0; 15];
            let mut forced = if k == 0 { vec![2] } else { vec![] };
            for (j, &q) in qs.iter().enumerate() {
                r[j] = ((a % q as u128) as u64 + if s == 0 { q - x[j] } else { x[j] }) % q;
                if r[j] == 0 {
                    forced.push(q)
                }
            }
            counts[forced.len().min(2)] += 1;
            if forced.is_empty()
                || forced.len() == 1 && (0..2).any(|z| possible(forced[0], &qs, &r, z))
            {
                println!("residues {r:?} unresolved k={k} s={s} {forced:?}");
                return;
            }
        }
        for (y, q) in x.iter_mut().zip(qs) {
            *y = *y * 2 % q
        }
    }
    // alpha=0 gives +/-1, excluded separately by parity at k=0 and by forced divisors otherwise.
    println!("period={period} counts={counts:?}");
}
fn f14() {
    const N: usize = 100_000_000;
    let mut bits = vec![!0u64; N / 64 + 1];
    bits[0] &= !3;
    let has = |v: &[u64], n: usize| v[n / 64] >> (n % 64) & 1 == 1;
    for i in 2..=10000 {
        if has(&bits, i) {
            for j in (i * i..=N).step_by(i) {
                bits[j / 64] &= !(1 << (j % 64))
            }
        }
    }
    assert_eq!(
        bits.iter().map(|x| x.count_ones()).sum::<u32>() - 63,
        5761455
    );
    let shifts = [1, 3, 34, 987, 75025, 14930352]; // F_0=0 retained by cloning
    for k in 1..=6 {
        let mut next = bits.clone();
        for d in shifts {
            let w = d / 64;
            let t = d % 64;
            for j in w + 1..bits.len() {
                next[j] |= bits[j - w] << t | bits[j - w - 1] >> (64 - t)
            }
            next[w] |= bits[0] << t;
        }
        bits = next;
        if k >= 5 {
            let mut misses = (2..=N).filter(|&n| !has(&bits, n));
            let first = misses.by_ref().take(3).collect::<Vec<_>>();
            println!("{k}: {first:?} total {}", first.len() + misses.count());
            if k == 5 && first != [12877723, 13445485, 14542811] {
                return;
            }
        }
    }
}
mod esp;
mod project;
fn main() {
    let t = Instant::now();
    match std::env::args().nth(1).unwrap().as_str() {
        "M16" => {
            assert_eq!(order(2, 241), 24);
            println!(
                "printed cap numerator {} / 100000000",
                100000000u64 + 1429 * 10991
            );
        }
        "H" => esp::h(),
        "L" => esp::period(),
        "U04" => u04(),
        "A02" => a02(),
        "A05" => a05(),
        "F14" => f14(),
        name => project::check(name),
    }
    println!("elapsed {:?}", t.elapsed())
}

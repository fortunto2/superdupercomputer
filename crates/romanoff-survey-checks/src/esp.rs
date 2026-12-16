use super::*;
use num_bigint::BigUint as N;
const LOG: u64 = 693147180559945309; // floor(10^18 log 2)
const SCALE: u64 = 1_000_000_000_000_000_000;
pub fn h() {
    let ps = [
        3,
        5,
        7,
        11,
        13,
        17,
        31,
        41,
        61,
        97,
        151,
        241,
        257,
        331,
        673,
        1321,
        61681,
        4278255361,
        394783681,
        4562284561,
        46908728641,
    ];
    let m = (N::from(1u32) << 240usize) - 1u32;
    assert_eq!(ps.iter().map(|&q| N::from(q)).product::<N>() * 15u32, m);
    let mut phi = m.clone();
    let mut ok = [true; 240];
    for q in ps {
        assert!(prime(q));
        phi = phi / q * (q - 1);
        let mut x = 1;
        for v in &mut ok {
            *v &= x != 1253689547594657608 % q;
            x = x * 2 % q
        }
    }
    assert!(ok[1]);
    println!(
        "survivors {:?}",
        (0..240).filter(|&i| ok[i]).collect::<Vec<_>>()
    );
    // floor and strict upper integer at 10^-15 using two bounds for log 2.
    for (name, f) in [
        ("unique", 842950u32),
        ("support", 921475),
        ("ceiling", 1000000),
    ] {
        let n = &m * SCALE * f * 1_000_000_000u64;
        let d = &phi * 240u32;
        println!(
            "{name} e-15 {} {}",
            &n / (&d * (LOG + 1)),
            &n / (&d * LOG) + 1u32
        );
    }
}
pub fn period() {
    let mut hist = HashMap::from([(0xffffffu32, 3u64)]); // three lifts from rad(M)
    let mut phi = 3u64;
    let (mut cn, mut cd) = (1u64, 1u64);
    for q in [3u64, 5, 7, 13, 17, 241] {
        phi *= q - 1;
        cn *= q - 1;
        cd *= q - 2;
        let mut masks = vec![0xffffffu32; q as usize];
        for i in 0..24 {
            masks[((1u64 << i) % q) as usize] &= !(1 << i)
        }
        let mut next = HashMap::new();
        for (mask, n) in hist {
            for &v in &masks {
                *next.entry(mask & v).or_default() += n
            }
        }
        hist = next;
    }
    assert_eq!(hist.values().sum::<u64>(), 16777215);
    assert_eq!(order(2, 16777215), 24);
    assert_eq!(
        hist.iter()
            .map(|(m, n)| m.count_ones() as u64 * n)
            .sum::<u64>(),
        24 * phi
    );
    println!("patterns={} phi={phi} C3={cn}/{cd}", hist.len());
    let mut bins = [0u64; 25];
    // Table 1 upper entries, ordered pairs including equal exponent residues.
    let mut sum = N::from(0u32);
    let unit = N::from(SCALE);
    let c = N::from(8u32) * 660161815846869580u64 * cn;
    let denom = N::from(cd) * 100000u32 * 24u32 * LOG;
    for (mask, n) in hist {
        let s = mask.count_ones();
        bins[s as usize] += n;
        if s == 0 {
            continue;
        }
        let mut w = 0u64;
        for i in 0..24u32 {
            if mask >> i & 1 == 0 {
                continue;
            }
            for j in 0..24u32 {
                if mask >> j & 1 == 1 {
                    w += match gcd(i.abs_diff(j) as u64, 24) {
                        1 => 101609,
                        2 => 104568,
                        3 => 102545,
                        4 => 106517,
                        6 => 108269,
                        8 => 106864,
                        12 => 112771,
                        24 => 114370,
                        _ => unreachable!(),
                    }
                }
            }
        }
        // D=1+c*w/(denom*s). Use j=floor(D), accumulate downward in units 10^-18.
        let d = &denom * s;
        let extra = &c * w;
        let j = u32::try_from(&extra / &d).unwrap() + 1;
        sum += (&unit * &unit * n * (d * (2 * j) - extra))
            / (&denom * phi * 24u32 * (LOG + 1) * j * (j + 1));
    }
    println!("{bins:?} floor sum e-18 {sum}");
}

//! B1 for reciprocal primes, and the decimal step in Kinlaw's Lemma 3.
use super::{eta_step, eta_weights, Iv, Z};
use num_integer::Integer;

// log x = 2 atanh((x-1)/(x+1)). Stop once the remaining tail is <= 3 units.
fn log(v: &Iv, s: &Z) -> Iv {
    assert!(v.0 >= *s && v.1 <= s * 2u32);
    let t = Iv(
        (&v.0 - s) * s / (&v.0 + s),
        ((&v.1 - s) * s).div_ceil(&(&v.1 + s)),
    );
    let t2 = t.times(&t, s);
    let mut power = t;
    let mut sum = Iv(Z::default(), Z::default());
    let mut d = 1u32;
    while power.1 > Z::from(1u32) {
        sum.0 += &power.0 * 2u32 / d;
        sum.1 += (&power.1 * 2u32).div_ceil(&Z::from(d));
        power = power.times(&t2, s);
        d += 2;
    }
    sum.1 += 3u32;
    sum
}

pub(super) fn bound(digits: u32) -> Iv {
    assert!((1..=200).contains(&digits));
    let b = (10 * digits).div_ceil(3) + 40;
    let s = Z::from(1u32) << b;
    let mut mu = vec![0i32; b as usize + 1];
    mu[1] = 1;
    for d in 1..=b as usize {
        for m in (2 * d..=b as usize).step_by(d) {
            mu[m] -= mu[d];
        }
    }
    let mut w = eta_weights(b, &s);
    eta_step(&mut w, 1);
    let mut pos = Iv(s.clone(), s.clone());
    let mut neg = log(&Iv(&s * 2u32, &s * 2u32), &s);
    for (n, &sign) in mu.iter().enumerate().skip(2) {
        let t = Z::from(1u32) << (n - 1);
        let mut z = eta_step(&mut w, 1).ratio(&t, &(&t - 1u32));
        z.0 = z.0.max(s.clone());
        let mut add = |positive: bool, v: Iv| {
            let acc = if positive { &mut pos } else { &mut neg };
            acc.0 += v.0 / n;
            acc.1 += v.1.div_ceil(&Z::from(n));
        };
        add(n % 2 == 0, Iv(&z.0 - &s, &z.1 - &s));
        if sign != 0 {
            add(sign > 0, log(&z, &s));
        }
    }
    // Both tails together <= 6 * 2^-b.
    let ten = Z::from(10u32).pow(digits);
    Iv(
        (pos.0 - neg.1 - 6u32) * &ten / &s,
        ((pos.1 - neg.0 + 6u32) * ten).div_ceil(&s),
    )
}

#[test]
fn kinlaw() {
    let Iv(lo, hi) = bound(60);
    let prefix = "26149721284764278375542683860869585905156664826119";
    assert!(lo.to_string().starts_with(prefix) && hi.to_string().starts_with(prefix));
    assert_eq!(hi, &lo + 1u32);
    // log 10 = 3 log 2 + log(5/4).
    let s = Z::from(1u32) << 100u32;
    let a = &s * 2u32;
    let b = &s * 5u32 / 4u32;
    let ln10 = log(&Iv(a.clone(), a), &s).0 * 3u32 + log(&Iv(b.clone(), b), &s).0;
    assert!(ln10 * 1000000u32 > s * 2302585u32);
    // B1 - .2/(8 log 10)^3 > .2614652155 by integer cross multiplication.
    let d = Z::from(10u32).pow(60);
    assert!(
        (lo * 10u64.pow(10) - &d * 2614652155u32) * 5u32 * Z::from(8 * 2302585u32).pow(3)
            > d * Z::from(10u32).pow(28)
    );
}

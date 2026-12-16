//! Integer enclosures for seven constants.
mod mertens;
use num_bigint::BigUint as Z;
use num_integer::Integer;
use romanoff::r0::primes_below;

const X: usize = 128;
const _: () = assert!(X == 128); // The tail shift uses 4 / X = 2^-5.
const NAMES: [&str; 4] = ["C2", "C3", "C4", "Artin"];
// Both endpoints are in units of 1/scale.
#[derive(Clone)]
struct Iv(Z, Z);

impl Iv {
    fn times(&self, rhs: &Self, scale: &Z) -> Self {
        Self(&self.0 * &rhs.0 / scale, (&self.1 * &rhs.1).div_ceil(scale))
    }
    fn ratio(&self, a: &Z, b: &Z) -> Self {
        Self(&self.0 * a / b, (&self.1 * a).div_ceil(b))
    }
    fn pow(&self, e: &Z, scale: &Z) -> Self {
        let mut out = Self(scale.clone(), scale.clone());
        for i in (0..e.bits()).rev() {
            out = out.times(&out, scale);
            if e.bit(i) {
                out = out.times(self, scale);
            }
        }
        out
    }
}

// w_j = sum_{k=j}^bits binom(bits,k). Euler's finite transform of eta.
// After s divisions the j-th entry is floor(w_j/(1+stride*(j-1))^s) exactly.
fn eta_weights(bits: u32, scale: &Z) -> Vec<Z> {
    let mut binom = Z::from(1u32);
    let mut sum = scale.clone();
    (1..=bits)
        .map(|j| {
            sum -= &binom;
            binom = &binom * (bits + 1 - j) / j;
            sum.clone()
        })
        .collect()
}

fn eta_step(weights: &mut [Z], stride: u32) -> Iv {
    let mut pos = Z::default();
    let mut neg = Z::default();
    for (i, w) in weights.iter_mut().enumerate() {
        *w /= stride * i as u32 + 1;
        if i % 2 == 0 {
            pos += &*w;
        } else {
            neg += &*w;
        }
    }
    let value = pos - neg;
    let radius = weights.len() as u32 + 1;
    Iv(&value - radius, value + radius)
}

// First three rows use 1-k*x over (1-x)^k. Artin uses
// (1-x-x^2)/(1-x), with power sums L_n of the two Fibonacci roots.
fn exponents(m: usize) -> Vec<[Z; 4]> {
    let mut a = vec![[Z::default(), Z::default(), Z::default(), Z::default()]; m + 1];
    let (mut prev, mut lucas) = (Z::from(2u32), Z::from(1u32));
    for n in 2..=m {
        (prev, lucas) = (lucas.clone(), prev + lucas);
        let mut r = [
            Z::from(2u32).pow(n as u32) - 2u32,
            Z::from(3u32).pow(n as u32) - 3u32,
            Z::from(4u32).pow(n as u32) - 4u32,
            &lucas - 1u32,
        ];
        for (d, row) in a.iter().enumerate().take(n / 2 + 1).skip(2) {
            if n % d == 0 {
                for (v, b) in r.iter_mut().zip(row) {
                    *v -= b * d;
                }
            }
        }
        for v in &mut r {
            assert_eq!(&*v % n, Z::default());
            *v /= n;
        }
        a[n] = r;
    }
    a
}

fn enclose(digits: u32) -> [Iv; 4] {
    assert!((1..=1200).contains(&digits));
    // 4/X = 2^-5, log2(10) < 10/3. Extra bits for exponent growth.
    let m = (10 * digits).div_ceil(15) + 4;
    let bits = 7 * m + 32;
    let scale = Z::from(1u32) << bits;
    let mut out = std::array::from_fn(|_| Iv(scale.clone(), scale.clone()));
    let primes = primes_below(X + 1);
    for &p in &primes {
        for k in 2..=4 {
            if p > k {
                let v = &mut out[k as usize - 2];
                *v = v.ratio(
                    &(p.pow(k as u32 - 1) * (p - k)).into(),
                    &(p - 1).pow(k as u32).into(),
                );
            }
        }
        let b = p * (p - 1);
        out[3] = out[3].ratio(&(b - 1).into(), &b.into());
    }
    let mut w = eta_weights(bits, &scale);
    let mut powers: Vec<Z> = primes.iter().copied().map(Z::from).collect();
    eta_step(&mut w, 1);
    for (n, row) in exponents(m as usize).iter().enumerate().skip(2) {
        let two = Z::from(1u32) << (n - 1);
        let mut z = eta_step(&mut w, 1).ratio(&two, &(&two - 1u32));
        for (u, p) in powers.iter_mut().zip(&primes) {
            *u *= *p;
            z = z.ratio(&(&*u - 1u32), u);
        }
        let sq = &scale * &scale;
        let inv = Iv(&sq / z.1, sq.div_ceil(&z.0));
        for (v, e) in out.iter_mut().zip(row) {
            *v = v.times(&inv.pow(e, &scale), &scale);
        }
    }
    // Tail product between 1 - 2*X*(4/X)^(m+1) and 1.
    let loss = &scale >> (5 * (m + 1) - 8);
    let ten = Z::from(10u32).pow(digits);
    out.map(|v| {
        let lo = v.0 * (&scale - &loss) * &ten / (&scale * &scale);
        let hi = (v.1 * &ten).div_ceil(&scale);
        assert!(lo < hi);
        Iv(lo, hi)
    })
}

// Products over primes 3 mod 4. The second alternating series uses odd denominators.
fn mod4(digits: u32) -> [Iv; 2] {
    assert!((1..=200).contains(&digits));
    let m = (10 * digits).div_ceil(15) + 4;
    let bits = 7 * m + 32;
    let scale = Z::from(1u32) << bits;
    let one = Iv(scale.clone(), scale.clone());
    let divide = |a: &Iv, b: &Iv| Iv(&a.0 * &scale / &b.1, (&a.1 * &scale).div_ceil(&b.0));
    let root = |v: &Iv| Iv((&v.0 * &scale).sqrt(), (&v.1 * &scale).sqrt() + 1u32);
    let mut w = eta_weights(bits, &scale);
    let mut u = w.clone();
    eta_step(&mut w, 1);
    let beta1 = eta_step(&mut u, 2);
    let mut odd = vec![one.clone(); bits as usize + 1];
    let mut z3 = odd.clone();
    for n in 2..=bits as usize {
        let t = Z::from(1u32) << n;
        odd[n] = eta_step(&mut w, 1).ratio(&(&t - 1u32), &(&t - 2u32));
        z3[n] = divide(&odd[n], &eta_step(&mut u, 2));
    }
    // Z3(n)^2 = Z3(2n) * zeta_odd(n) / beta(n).
    // Above bits the odd integers >=3 contribute at most 2^(1-n)/(n-1).
    let end = Iv(scale.clone(), &scale + 1u32);
    for n in (2..=bits as usize).rev() {
        z3[n] = root(&z3[n].times(z3.get(2 * n).unwrap_or(&end), &scale));
    }
    let landau = root(&z3[2].ratio(&1u32.into(), &2u32.into()));
    let mut bh = divide(&z3[2], &beta1);
    let ps = primes_below(X + 1)
        .into_iter()
        .filter(|p| p % 4 == 1)
        .collect::<Vec<_>>();
    for &p in &ps {
        bh = bh.ratio(&(p * (p - 2)).into(), &((p - 1) * (p - 1)).into());
    }
    for (n, row) in exponents(m as usize).iter().enumerate().skip(2) {
        let mut z1 = divide(&odd[n], &z3[n]);
        for &p in &ps {
            let t = Z::from(p).pow(n as u32);
            z1 = z1.ratio(&(&t - 1u32), &t);
        }
        bh = bh.times(&divide(&one, &z1).pow(&row[0], &scale), &scale);
    }
    let loss = &scale >> (5 * (m + 1) - 8);
    bh.0 = bh.0 * (&scale - loss) / &scale;
    let ten = Z::from(10u32).pow(digits);
    [bh, landau].map(|v| {
        let r = Iv(v.0 * &ten / &scale, (v.1 * &ten).div_ceil(&scale));
        assert!(r.0 < r.1);
        r
    })
}

#[test]
fn quadratic_and_landau() {
    let [bh, k] = mod4(60);
    for (v, prefix) in [
        (bh, "13728134628182460091121926967270188681783331012557"),
        (k, "76422365358922066299069873125009232811679054139340"),
    ] {
        assert!(v.0.to_string().starts_with(prefix) && v.1.to_string().starts_with(prefix));
        assert_eq!(v.1, &v.0 + 1u32);
    }
}

fn main() {
    let digits = std::env::args().nth(1).map_or(120, |s| s.parse().unwrap());
    println!("inclusive endpoints in units of 10^-{digits}");
    let mode = std::env::args().nth(2);
    if mode.as_deref() == Some("mertens") {
        let Iv(lo, hi) = mertens::bound(digits);
        assert!(lo < hi);
        println!("B1 {lo} {hi}");
        return;
    }
    if mode.as_deref() == Some("mod4") {
        for (name, Iv(lo, hi)) in ["BH_x2+1", "Landau"].iter().zip(mod4(digits)) {
            println!("{name} {lo} {hi}");
        }
        return;
    }
    assert!(mode.is_none(), "expected [digits] [mod4|mertens]");
    for (name, Iv(lo, hi)) in NAMES.iter().zip(enclose(digits)) {
        println!("{name} {lo} {hi}");
    }
}

#[test]
fn niklasch_and_tomar() {
    // Truncated prefixes of rows 05,06,07,01 of Niklasch's full table.
    let r = enclose(60);
    for (v, prefix) in r.iter().zip([
        "66016181584686957392781211001455577843262336028473",
        "63516635460427120720669659127252241734206568733237",
        "30749487875832709312335448607107685302217851995066",
        "37395581361920228805472805434641641511162924860615",
    ]) {
        assert!(v.0.to_string().starts_with(prefix) && v.1.to_string().starts_with(prefix));
        assert_eq!(v.1, &v.0 + 1u32);
    }
    let unit = Z::from(10u32).pow(43);
    assert!(r[0].1 < &unit * 66016181584686958u64);
    assert!(r[0].0 > &unit * 66016181580000000u64);
}

#[test]
fn check_sieve_and_saved_endpoints() {
    let trial: Vec<u64> = (2..=X as u64)
        .filter(|n| (2..*n).all(|d| n % d != 0))
        .collect();
    assert_eq!(primes_below(X + 1), trial);
    let saved = include_str!("../bounds120.txt")
        .lines()
        .skip(1)
        .chain(include_str!("../bounds-mod4.txt").lines().skip(1));
    let mut results = enclose(120).into_iter().chain(mod4(120));
    for line in saved {
        let Iv(lo, hi) = results.next().unwrap();
        assert_eq!(hi, &lo + 1u32);
        assert_eq!(line.split_once(' ').unwrap().1, format!("{lo} {hi}"));
    }
    assert!(results.next().is_none());
}

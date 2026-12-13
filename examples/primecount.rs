//! The toy problem's binary: counts primes in [lo, hi) by plain trial division (CPU-bound on purpose, so a job
//! takes long enough to be paused, killed and requeued in the evaluator). It is what every worker runs.
//!
//!   primecount check          known-answer test: pi(10^5) must be 9592; exit 0 = pass
//!   primecount count LO HI    prints {"lo": LO, "hi": HI, "count": N} on stdout
//!
//! A real problem ships its own solver here; the pool never looks inside.

fn is_prime(n: u64) -> bool {
    if n < 2 {
        return false;
    }
    if n < 4 {
        return true;
    }
    if n.is_multiple_of(2) {
        return false;
    }
    let mut d = 3;
    while d * d <= n {
        if n.is_multiple_of(d) {
            return false;
        }
        d += 2;
    }
    true
}

fn count(lo: u64, hi: u64) -> u64 {
    (lo..hi).filter(|&n| is_prime(n)).count() as u64
}

fn main() {
    let a: Vec<String> = std::env::args().skip(1).collect();
    match a.first().map(String::as_str) {
        Some("check") => std::process::exit(if count(0, 100_000) == 9592 { 0 } else { 1 }),
        Some("count") if a.len() == 3 => {
            let (lo, hi): (u64, u64) = (a[1].parse().unwrap(), a[2].parse().unwrap());
            println!(
                "{{\"lo\": {lo}, \"hi\": {hi}, \"count\": {}}}",
                count(lo, hi)
            );
        }
        _ => {
            eprintln!("usage: primecount check | primecount count LO HI");
            std::process::exit(2)
        }
    }
}

//! sunflower CLI.
//!   sunflower check [--masks FILE] [--nbits N] [--q DECIMAL]   (default: Fultz's 26-point block)
//! The chain period is nbits - 2 (two ports shared between consecutive copies); it cannot be overridden.
//! Exit 0 on PASS, 1 on FAIL, 2 on a usage error. Every option is `--name VALUE`; unknown, repeated or malformed
//! options are rejected rather than ignored.
use num_bigint::BigInt;
use std::collections::BTreeMap;
use std::time::Instant;
use sunflower::{check_block, data, rate, Family};

fn usage(msg: &str) -> ! {
    eprintln!("usage error: {msg}");
    eprintln!("usage: sunflower check [--masks FILE] [--nbits N] [--q DECIMAL]");
    std::process::exit(2)
}

fn parse_opts(rest: &[String]) -> BTreeMap<String, String> {
    const KNOWN: [&str; 3] = ["--masks", "--nbits", "--q"];
    let mut m = BTreeMap::new();
    let mut i = 0;
    while i < rest.len() {
        let k = &rest[i];
        if !KNOWN.contains(&k.as_str()) {
            usage(&format!("unknown argument {k:?}"));
        }
        let v = rest
            .get(i + 1)
            .unwrap_or_else(|| usage(&format!("{k} needs a value")));
        if m.insert(k.clone(), v.clone()).is_some() {
            usage(&format!("{k} given twice"));
        }
        i += 2;
    }
    m
}

fn parse_u32(s: &str, what: &str) -> u32 {
    if s.is_empty() || !s.bytes().all(|b| b.is_ascii_digit()) {
        usage(&format!("{what} must be a positive integer, got {s:?}"));
    }
    s.parse()
        .unwrap_or_else(|_| usage(&format!("{what} out of range: {s:?}")))
}

/// A plain decimal `D+` or `D+.D+` as (numerator, denominator).
fn parse_decimal(q: &str) -> (BigInt, BigInt) {
    let (ip, fp) = q.split_once('.').unwrap_or((q, ""));
    let digits = |s: &str| !s.is_empty() && s.bytes().all(|b| b.is_ascii_digit());
    if !digits(ip) || (q.contains('.') && !digits(fp)) {
        usage(&format!(
            "--q must be a plain decimal like 1.570435863839853, got {q:?}"
        ));
    }
    let den = BigInt::from(10).pow(fp.len() as u32);
    (format!("{ip}{fp}").parse().unwrap(), den)
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    if args.get(1).map(|s| s.as_str()) != Some("check") {
        usage("the only command is `check`");
    }
    let o = parse_opts(&args[2..]);
    let nbits = o
        .get("--nbits")
        .map(|s| parse_u32(s, "--nbits"))
        .unwrap_or(data::NBITS);
    if !(3..=32).contains(&nbits) {
        usage("--nbits must be in 3..=32 (two ports plus at least one other point)");
    }
    let masks: Vec<u32> = match o.get("--masks") {
        Some(p) => std::fs::read_to_string(p)
            .unwrap_or_else(|e| usage(&format!("{p}: {e}")))
            .lines()
            .filter(|l| !l.trim().is_empty())
            .map(|l| {
                l.trim()
                    .parse()
                    .unwrap_or_else(|_| usage(&format!("bad mask line {l:?}")))
            })
            .collect(),
        None => data::fultz_block(),
    };
    if masks.is_empty() {
        usage("empty family");
    }
    if nbits < 32 && masks.iter().any(|&m| m >= (1u32 << nbits)) {
        usage(&format!("a mask does not fit in --nbits {nbits}"));
    }
    let mut sorted = masks.clone();
    sorted.sort_unstable();
    if sorted.windows(2).any(|w| w[0] == w[1]) {
        usage("duplicate masks in the input");
    }
    let period = nbits - 2;
    // parse --q before the long check, so a malformed value fails fast with no partial output
    let qv = o.get("--q").map(|q| (q.clone(), parse_decimal(q)));
    if masks.len() >= (1 << 21) {
        usage("family too large (at most 2^21 - 1 sets)");
    }
    let t0 = Instant::now();
    let f = Family::new(masks, nbits);
    let r = check_block(&f);
    println!("sets {}", r.size);
    println!(
        "ports N00 N01 N10 N11 = {} {} {} {}",
        r.ports[0][0], r.ports[0][1], r.ports[1][0], r.ports[1][1]
    );
    println!(
        "nonconstant equal-intersection triples (block) {}",
        r.nonconstant
    );
    if r.nonconstant == 0 {
        println!("glued two-block compatible pairs {}", r.glued_pairs);
        println!(
            "nonconstant equal-intersection triples (two-block join) {}",
            r.glued_nonconstant
        );
    } else {
        // the join counts assume a Sperner block (distinct glued sets); not meaningful here
        println!("two-block join: not reported (block fails)");
    }
    let (tr, disc) = rate::trace_disc(r.ports);
    println!("rho = ({tr} + sqrt({disc}))/2, rate = rho^(1/{period})");
    let fl = format!("{:0>31}", rate::rate_floor(r.ports, period, 30).to_string());
    println!(
        "rate floor 30 digits {}.{}",
        &fl[..fl.len() - 30],
        &fl[fl.len() - 30..]
    );
    let mut ok = r.nonconstant == 0 && r.glued_nonconstant == 0;
    if let Some((q, (p, den))) = &qv {
        let gt = rate::rate_exceeds(r.ports, period, p, den);
        println!("rate > {q}: {gt}");
        ok &= gt;
    }
    println!("verdict {}", if ok { "PASS" } else { "FAIL" });
    eprintln!("time {:.2?}", t0.elapsed());
    if !ok {
        std::process::exit(1);
    }
}

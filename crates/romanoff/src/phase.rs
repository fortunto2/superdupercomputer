//! Clean-room verification of the 45a phase-retention refinement of S2026c.
mod laws;
mod moments;

use flate2::read::GzDecoder;
use num_bigint::BigInt;
use num_rational::BigRational as Rat;
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::{fs, io::Read, path::Path};

fn fraction(n: u64, d: u64) -> Rat {
    Rat::new(n.into(), d.into())
}

fn read(dir: &Path, name: &str, digest: &str) -> Result<String, String> {
    let data = fs::read(dir.join(name)).map_err(|e| format!("{name}: {e}"))?;
    if format!("{:x}", Sha256::digest(&data)) != digest {
        return Err(format!("wrong profile SHA-256 for {name}"));
    }
    if name.ends_with(".gz") {
        let mut text = String::new();
        GzDecoder::new(&data[..])
            .read_to_string(&mut text)
            .map_err(|e| format!("{name}: {e}"))?;
        Ok(text)
    } else {
        String::from_utf8(data).map_err(|e| format!("{name}: {e}"))
    }
}

fn baseline(dir: &Path) -> Result<Rat, String> {
    let report = read(
        dir,
        "result.json",
        "86e15d4823e0f56e5b96d37da50f5f8eeb858c029b76085531c5a1990482a093",
    )?;
    let result: Value = serde_json::from_str(&report).unwrap();
    let run = &result["runs"]["vec_400"];
    // float_roundtrip recovers each binary64 part before exact arithmetic.
    let part = |key: &str| Rat::from_float(run[key].as_f64().unwrap()).unwrap();
    let s = (fraction(1, 1) - part("a")) * fraction(1, 2) + part("b");
    if s != fraction(141020067608644857, 1 << 58) || run["S_exact_of_parts"] != s.to_string() {
        return Err("S2026c mismatch".into());
    }
    Ok(s)
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Control {
    Drop331,
    InflateJoint,
}

/// Check the pinned profile inputs, reporting each exact bound and its direction
/// (true for an upper bound). A failed control or threshold returns Ok(false).
pub fn check(
    dir: &Path,
    grid: usize,
    joint: bool,
    control: Option<Control>,
    mut report: impl FnMut(&str, &Rat, bool),
) -> Result<bool, String> {
    let inflate = control == Some(Control::InflateJoint);
    if !(16..=131072).contains(&grid) || (inflate && !joint) {
        return Err("invalid grid or incompatible control".into());
    }
    let s = baseline(dir)?;
    report("S2026c", &s, true);
    // The four activity patterns partition E, even when a gain is omitted.
    let only331 = 15 * 661;
    let only673 = 316 * 12;
    let both = 15 * 12 * if inflate { 2 } else { 1 };
    if 316 * 661 + only331 + only673 + both != 331 * 673 {
        eprintln!("activity mass mismatch");
        return Ok(false);
    }
    let vectors = read(
        dir,
        "vec_400.txt",
        "752ff8bbb26caa77143e98f58026f4f03bbd738481d31916ba03522ceb20a346",
    )?;
    let atoms = read(
        dir,
        "atoms_rest400_17.txt.gz",
        "a44bb1b2ec66a8c31f786aa813877d2ccb382231e86cac88125712b1820ee9d4",
    )?;
    let k = read(
        dir,
        "kappa.txt",
        "9ba9eb355870864d8a320e5a33979a84bd8eeec93cdffbc6a03f71e901f4b7c1",
    )?;
    let k = Rat::new(
        k.trim().strip_suffix("e-40").unwrap().parse().unwrap(),
        BigInt::from(10).pow(40),
    );
    let mut product = moments::Product::new(grid, &atoms);
    let mut lines = vectors.lines();
    assert_eq!(lines.next(), Some("400"));
    let mut special = 0;
    for _ in 0..400 {
        let (rows, name) = lines.next().unwrap().split_once(' ').unwrap();
        for _ in 0..rows.parse::<usize>().unwrap() {
            lines.next().unwrap();
        }
        let primes: Vec<u64> = name
            .strip_prefix("frac")
            .or_else(|| name.strip_prefix("group"))
            .unwrap()
            .split('-')
            .map(|p| p.parse().unwrap())
            .collect();
        let law = laws::unit(&primes);
        match name {
            "frac331" => {
                assert_eq!((law.len, law.counts[&14]), (15, 15));
                special |= 1;
            }
            "frac673" => {
                assert_eq!((law.len, law.counts[&11]), (12, 12));
                special |= 2;
            }
            _ => product.multiply(law),
        }
    }
    assert!(lines.next().is_none() && special == 3);
    product.prepare();
    let (a, b, ab, mass) = laws::base(joint);
    let event = fraction(4, 15) * fraction(1, 331 * 673);
    let ga = product.gain(a, &k, 15, 3, mass)
        * &event
        * fraction(
            if control == Some(Control::Drop331) {
                0
            } else {
                only331
            },
            1,
        );
    let gb = product.gain(b, &k, 12, 12, mass) * &event * fraction(only673, 1);
    report("331 contribution", &ga, false);
    report("673 contribution", &gb, false);
    let mut reduction = ga + gb;
    if joint {
        let gain = product.gain(ab, &k, 180, 36, mass) * event * fraction(both, 1);
        report("joint contribution", &gain, false);
        reduction += gain;
    }
    let bound = s - &reduction;
    report("reduction lower bound", &reduction, false);
    report("C45 upper bound", &bound, true);
    Ok(bound < fraction(4892559, 10_000_000))
}

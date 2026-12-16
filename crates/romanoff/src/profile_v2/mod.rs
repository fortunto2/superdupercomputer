//! Integer upper bounds for p + b^k using the released modulo-12 exponent profiles.
//! Inputs come from the romanoff-c45 v1.4.0 checkout and v1.5.0 replay cache.
//! Internal invariant failures still panic. Input errors exit 2 in the CLI.
use flate2::read::GzDecoder;
use num_bigint::BigUint;
use num_integer::Integer;
use num_traits::ToPrimitive;
use sha2::{Digest, Sha256};
use std::{collections::BTreeMap, fs, io::Read, path::Path};
mod base;
mod manifest;
mod profile;
mod units;
const F: u64 = 1 << 62;
const SHIFT: usize = 38;
const F_SQUARED: u128 = F as u128 * F as u128;

fn weighted_mean(sum: u128) -> u64 {
    assert!(sum <= F_SQUARED);
    u64::try_from(sum / F as u128).unwrap()
}

pub use base::{build, Profile};
pub use profile::{solve, Bounds};

const BASES: [u64; 5] = [6, 3, 5, 7, 10];
const CERTS: &str = "certs/pbk/upper/certs";
const C45: &str = "certs/c45-51-profile/result.json";

fn checked(root: &Path, source: &str, path: &str) -> Result<Vec<u8>, String> {
    let key = format!("{source}/{path}");
    let &(_, size, expected) = manifest::FILES
        .iter()
        .find(|&&(name, _, _)| name == key)
        .ok_or_else(|| format!("{key}: missing manifest entry"))?;
    let file_path = root.join(path);
    if !file_path.is_file() {
        return Err(format!("missing file {key}"));
    }
    let mut file = fs::File::open(file_path).map_err(|e| format!("{key}: {e}"))?;
    let len = file.metadata().map_err(|e| format!("{key}: {e}"))?.len();
    if len != size as u64 {
        return Err(format!(
            "{key}: not the v1.4.0 file ({len} bytes, expected {size})"
        ));
    }
    // Bounded read: one byte past the manifest length means the file grew after the size check.
    let mut bytes = Vec::with_capacity(size);
    file.by_ref()
        .take(size as u64 + 1)
        .read_to_end(&mut bytes)
        .map_err(|e| format!("{key}: {e}"))?;
    if bytes.len() != size {
        return Err(format!(
            "{key}: not the v1.4.0 file (length changed while reading)"
        ));
    }
    let actual = format!("{:x}", Sha256::digest(&bytes));
    if actual != expected {
        return Err(format!("{key}: not the v1.4.0 file (sha256 {actual})"));
    }
    Ok(bytes)
}

struct Certificate {
    dir: String,
    base: Vec<u8>,
    spec: Vec<u8>,
    sums: Vec<u8>,
    histogram: Vec<u8>,
}

impl Certificate {
    fn read(repo: &Path, b: u64) -> Result<Self, String> {
        let dir = format!("{CERTS}/b{b}");
        let read = |name| checked(repo, "PBK_V1", &format!("{dir}/{name}"));
        Ok(Self {
            base: read("base.txt")?,
            spec: read("dp_args.txt")?,
            sums: read("SHA256SUMS")?,
            histogram: read("seed_histogram.txt.gz")?,
            dir,
        })
    }
}

fn verify(b: u64, sums: &str, name: &str, raw: &str) -> Result<(), String> {
    let line = format!("{name} {:x}", Sha256::digest(raw.as_bytes()));
    if !sums.lines().any(|x| x == line) {
        return Err(format!(
            "PBK_V1/{CERTS}/b{b}/SHA256SUMS: missing or mismatched {name} digest"
        ));
    }
    Ok(())
}

fn fields<A: std::str::FromStr, B: std::str::FromStr>(
    line: &str,
    path: &str,
    row: usize,
    names: (&str, &str),
) -> Result<(A, B), String> {
    let (a, b) = line
        .split_once(' ')
        .ok_or_else(|| format!("{path}:{row}: expected {} {}", names.0, names.1))?;
    Ok((
        a.parse()
            .map_err(|_| format!("{path}:{row}: invalid {}", names.0))?,
        b.parse()
            .map_err(|_| format!("{path}:{row}: invalid {}", names.1))?,
    ))
}

struct Tail {
    threshold: u64,
    // (h, cumulative mass, upper cumulative first moment)
    cdf: Vec<(u64, u64, u64)>,
}

impl Tail {
    fn new(mut atoms: Vec<(u64, u64)>, threshold: u64) -> Self {
        assert!(threshold > 0);
        atoms.sort_unstable();
        let (mut p, mut s) = (0, 0u128);
        let mut cdf = vec![(0, 0, 0)];
        for (h, w) in atoms {
            assert!(h <= F);
            p += w;
            assert!(p <= F);
            s += h as u128 * w as u128;
            assert!(s <= F_SQUARED);
            cdf.push((h, p, u64::try_from(s.div_ceil(F as u128)).unwrap()));
        }
        Self { threshold, cdf }
    }

    // floor of a lower bound for F E[(1-H*x/threshold)_+].
    // x and threshold both use SHIFT fractional bits. Any prefix is safe.
    fn deficit(&self, x: u64) -> u64 {
        let t = self.threshold as u128;
        let i = self
            .cdf
            .partition_point(|&(h, _, _)| h as u128 * x as u128 <= t * F as u128);
        let (_, a, b) = self.cdf[i - 1];
        u64::try_from((t * a as u128).saturating_sub(x as u128 * b as u128) / t).unwrap()
    }
}

/// One verified set of base primes, unit laws and scalar histogram counts.
pub struct Input {
    b: u64,
    t: u64,
    cap: (u64, u64),
    threshold: u64,
    groups: Vec<Vec<u32>>,
    sums: String,
    units: Vec<units::Unit>,
    hist: Vec<(usize, BigUint)>,
    mass: BigUint,
}

impl Input {
    /// Read a v1.4.0 certificate for base 3, 5, 6, 7 or 10. Check the
    /// histogram, regenerated unit tables and prime list against SHA256SUMS.
    pub fn load(repo: &Path, b: u64) -> Result<Self, String> {
        if !BASES.contains(&b) {
            return Err(format!("unsupported B {b}"));
        }
        Self::parse(b, Certificate::read(repo, b)?)
    }

    fn parse(b: u64, cert: Certificate) -> Result<Self, String> {
        let dir = cert.dir;
        let sums =
            String::from_utf8(cert.sums).map_err(|e| format!("PBK_V1/{dir}/SHA256SUMS: {e}"))?;
        let t: u64 = if b == 6 { 65520 } else { 720720 };
        let cfg = crate::upper::Cfg::new(b);
        let mut base = Vec::new();
        let mut period = 12u64;
        for (i, field) in std::str::from_utf8(&cert.base)
            .map_err(|e| format!("PBK_V1/{dir}/base.txt: {e}"))?
            .trim()
            .split(',')
            .enumerate()
        {
            let error = || format!("PBK_V1/{dir}/base.txt: invalid prime {} ({field:?})", i + 1);
            let q: u32 = field.parse().map_err(|_| error())?;
            if q >= 1_000_000 || base.contains(&u64::from(q)) {
                return Err(error());
            }
            let d = cfg.ord(q).map_err(|e| format!("{}: {e}", error()))? as u64;
            if !t.is_multiple_of(d) {
                return Err(error());
            }
            period = period.lcm(&d);
            base.push(u64::from(q));
        }
        if period != t {
            return Err(format!(
                "PBK_V1/{dir}/base.txt: expected period {t}, got {period}"
            ));
        }
        let spec = std::str::from_utf8(&cert.spec)
            .map_err(|e| format!("PBK_V1/{dir}/dp_args.txt: {e}"))?;
        let groups = base::parse_groups(b, spec, &base)
            .map_err(|e| format!("PBK_V1/{dir}/dp_args.txt: {e}"))?;
        let mass = base.iter().map(|&q| BigUint::from(q)).product::<BigUint>();
        let (units, threshold, cap) = units::load(b, &base, t, &sums)?;
        let mut text = String::new();
        let path = format!("{dir}/seed_histogram.txt.gz");
        GzDecoder::new(cert.histogram.as_slice())
            .read_to_string(&mut text)
            .map_err(|e| format!("PBK_V1/{path}: gzip histogram text: {e}"))?;
        let path = format!("PBK_V1/{path}");
        let mut hist = Vec::new();
        for (i, line) in text.lines().enumerate() {
            let (v, n): (usize, BigUint) = fields(line, &path, i + 1, ("count", "mass"))?;
            if v > t as usize {
                return Err(format!("{path}:{}: count exceeds {t}", i + 1));
            }
            hist.push((v, n));
        }
        verify(b, &sums, "seed_histogram", &text)?;
        if hist.iter().map(|x| &x.1).sum::<BigUint>() != mass {
            return Err(format!("{path}: incorrect total mass"));
        }
        Ok(Self {
            b,
            t,
            groups,
            cap,
            threshold,
            units,
            hist,
            mass,
            sums,
        })
    }
    fn sum(&self, def: &[u64]) -> BigUint {
        self.hist.iter().map(|(v, n)| n * def[*v]).sum()
    }
    fn ceiling(&self, def: &BigUint, digits: u32) -> u64 {
        let total = &self.mass * F;
        let n = (&total - def) * self.cap.0 * 10u64.pow(digits);
        n.div_ceil(&(total * self.cap.1)).to_u64().unwrap()
    }
    fn control(&self, bytes: &[u8]) -> Result<(), String> {
        let b = self.b;
        let path = format!("PBK_CACHE/atoms-{b}.txt");
        let raw = std::str::from_utf8(bytes).map_err(|e| format!("{path}: {e}"))?;
        let mut rows = raw.lines();
        let (primes, count): (usize, usize) = fields(
            rows.next().unwrap_or_default(),
            &path,
            1,
            ("primes", "atoms"),
        )?;
        let mut atoms = Vec::new();
        let mut mass = 0u64;
        for (i, line) in rows.enumerate() {
            let (h, w): (u64, u64) = fields(line, &path, i + 2, ("height", "weight"))?;
            if h > F || w > F - mass {
                return Err(format!(
                    "{path}:{}: height or cumulative weight exceeds F",
                    i + 2
                ));
            }
            mass += w;
            atoms.push((h, w));
        }
        if primes != self.units.iter().map(|u| u.qs.len()).sum::<usize>() || count != atoms.len() {
            return Err(format!("{path}: incorrect prime or atom count"));
        }
        verify(b, &self.sums, "atoms", raw)?;
        let tail = Tail::new(atoms, self.threshold);
        assert!(self.t <= u64::MAX >> SHIFT);
        let def: Vec<_> = (0..=self.t).map(|v| tail.deficit(v << SHIFT)).collect();
        let val = self.sum(&def);
        let target = match b {
            3 => 33321556,
            5 => 37274159,
            6 => 26225350,
            7 => 28465771,
            10 => 25691972,
            _ => unreachable!(),
        };
        if self.ceiling(&val, 8) != target
            || self.ceiling(&profile::control(self, &tail), 8) != target
        {
            return Err(format!("{path}: incorrect scalar ceiling"));
        }
        println!(
            "b={b} m=1 upper=0.{:014} ceil=0.{target} PASS",
            self.ceiling(&val, 14)
        );
        Ok(())
    }
}

/// Recombine the published C45 binary64 parts and check the five scalar
/// ceilings with both evaluators. The cache must contain atoms-B.txt files.
pub fn controls(repo: &Path, cache: &Path) -> Result<(), String> {
    let mut inputs = Vec::new();
    for b in BASES {
        let atoms = checked(cache, "PBK_CACHE", &format!("atoms-{b}.txt"))?;
        inputs.push((b, Certificate::read(repo, b)?, atoms));
    }
    let data: serde_json::Value = serde_json::from_slice(&checked(repo, "PBK_V1", C45)?)
        .map_err(|e| format!("PBK_V1/{C45}: {e}"))?;
    let n = c45_numerator(&data["runs"]["vec_400"])
        .map_err(|field| format!("PBK_V1/{C45}: invalid runs.vec_400.{field}"))?;
    println!("b=2 m=4 C45 exact recombination {n}/2^58 ceil=0.48926165 PASS");
    for (b, cert, atoms) in inputs {
        Input::parse(b, cert)?.control(&atoms)?;
    }
    Ok(())
}

fn c45_numerator(r: &serde_json::Value) -> Result<u128, &'static str> {
    if r["cells"] != 1088673 {
        return Err("cells");
    }
    if r["b"].as_f64().map(f64::to_bits) != Some(0) {
        return Err("b");
    }
    // Decode the published binary64 part as an exact dyadic a / 2^57.
    let bits = r["a"].as_f64().ok_or("a")?.to_bits();
    if bits >> 52 != 1023 - 6 {
        return Err("a");
    }
    let mantissa = (1 << 52) | (bits & ((1 << 52) - 1));
    let n = (1u128 << 57) - (mantissa / 2) as u128;
    if mantissa % 2 != 0 || n != 141020067608644857 || (n * 100000000).div_ceil(1 << 58) != 48926165
    {
        return Err("a");
    }
    Ok(n)
}

#[test]
fn c45_exact_recombination() {
    // v1.4.0 vec_400 and the exact fraction checked in the v2 certificate.
    let run = serde_json::json!({"cells": 1088673, "a": 0.021476712541789005, "b": 0.0});
    let n = c45_numerator(&run).unwrap();
    assert_eq!(n, 141020067608644857);
    assert_eq!((n * 100000000).div_ceil(1 << 58), 48926165);
}

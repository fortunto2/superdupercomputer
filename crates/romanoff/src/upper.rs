//! Seed histogram for the Romanoff upper bound. This ports the plain, `--groups g` and `--hier` modes
//! of [dp_seed2.cpp](https://github.com/fortunto2/romanoff-c45/blob/v1.4.0/dp_seed2.cpp).
//!
//! For base primes P0 (processed in the order given), M0 = prod q, T0 = lcm ord_q(b), and each a mod M0:
//!   nu(a) = #{r mod T0 : a != b^r (mod q) for every q in P0}.
//! The output is `nu count` lines: #{a mod M0 : nu(a) = nu}, exact.
//!
//! State after a prefix of primes: counts of admissible exponents per class mod L, L = lcm of the orders still to
//! come. States are merged up to x -> u x + t (u a unit mod L): a prime of order d | L blocks the class s mod d with
//! weight 1 for each s (weight q - d for "none"), and x -> u x + t permutes those classes, so the outcome
//! distribution is equivariant and nu (a plain sum) invariant. The last `fuse` primes are enumerated depth-first per
//! state. Everything depends on b only through ord_q(b). Primes must be distinct and coprime to b(b-1).
//!
//! Modes (all return the exact histogram):
//!   plain     `run`: one prime list.
//!   groups    `group_run`: groups meeting in r mod g (`/` separated); nu = sum_c prod_G alpha_G(c).
//!   hier      `hier_run`: B groups meet in r mod 12, A groups (orders prime to 3) in r mod 4 (`|` before the A groups).
//! Not ported from dp_seed2: --split, --stream, --hier2 (sigma cache, cut, parts).

use rayon::prelude::*;
use std::collections::{BTreeMap, HashMap, HashSet};
use std::hash::{BuildHasherDefault, Hasher};

// ---------------------------------------------------------------- hashing and wide integers

#[derive(Default, Clone)]
pub struct Fx(u64);
impl Hasher for Fx {
    fn write(&mut self, b: &[u8]) {
        for ch in b.chunks(8) {
            let mut x = 0u64;
            for (i, &c) in ch.iter().enumerate() {
                x |= (c as u64) << (8 * i);
            }
            self.0 = (self.0.rotate_left(5) ^ x).wrapping_mul(0x517c_c1b7_2722_0a95);
        }
    }
    fn finish(&self) -> u64 {
        let mut h = self.0;
        h ^= h >> 29;
        h = h.wrapping_mul(0xBF58_476D_1CE4_E5B9);
        h ^ (h >> 32)
    }
}
type Fh = BuildHasherDefault<Fx>;
type FMap<K, V> = HashMap<K, V, Fh>;
fn fmap<K, V>() -> FMap<K, V> {
    HashMap::with_hasher(Fh::default())
}

/// 256-bit unsigned (lo, hi): the hier histogram counts can exceed 2^128.
#[derive(Clone, Copy, Default, PartialEq, Eq, Debug)]
pub struct U256 {
    pub lo: u128,
    pub hi: u128,
}
impl U256 {
    pub fn add(&mut self, b: U256) {
        let (lo, c) = self.lo.overflowing_add(b.lo);
        self.hi = self.hi.wrapping_add(b.hi).wrapping_add(c as u128);
        self.lo = lo;
    }
    pub fn mul128(a: u128, b: u128) -> U256 {
        let (a0, a1) = (a as u64 as u128, a >> 64);
        let (b0, b1) = (b as u64 as u128, b >> 64);
        let (p00, p01, p10, p11) = (a0 * b0, a0 * b1, a1 * b0, a1 * b1);
        let (mid, midc) = p01.overflowing_add(p10);
        let (lo, c2) = p00.overflowing_add(mid << 64);
        U256 {
            lo,
            hi: p11 + (mid >> 64) + ((midc as u128) << 64) + c2 as u128,
        }
    }
    pub fn add_mul(&mut self, a: u128, b: u128) {
        self.add(U256::mul128(a, b));
    }
    /// self * m (no overflow past 256 bits assumed)
    pub fn mul_small(self, m: u64) -> U256 {
        let mut r = U256::mul128(self.lo, m as u128);
        r.hi = r.hi.wrapping_add(self.hi.wrapping_mul(m as u128));
        r
    }
    pub fn is_zero(&self) -> bool {
        self.lo == 0 && self.hi == 0
    }
}
impl std::fmt::Display for U256 {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        if self.hi == 0 {
            return write!(f, "{}", self.lo);
        }
        let mut limb = [
            self.lo as u64,
            (self.lo >> 64) as u64,
            self.hi as u64,
            (self.hi >> 64) as u64,
        ];
        const BASE: u64 = 10_000_000_000_000_000_000;
        let mut parts: Vec<u64> = vec![];
        while limb.iter().any(|&x| x != 0) {
            let mut rem = 0u128;
            for i in (0..4).rev() {
                let cur = (rem << 64) | limb[i] as u128;
                limb[i] = (cur / BASE as u128) as u64;
                rem = cur % BASE as u128;
            }
            parts.push(rem as u64);
        }
        write!(f, "{}", parts.last().unwrap())?;
        for p in parts.iter().rev().skip(1) {
            write!(f, "{p:019}")?;
        }
        Ok(())
    }
}

// ---------------------------------------------------------------- configuration, orders, canonical forms

#[derive(Clone, Debug)]
pub struct Cfg {
    pub base: u64,
    pub fuse: usize,
    pub affine_max: usize,
    pub trace: bool,
}
impl Cfg {
    pub fn new(base: u64) -> Cfg {
        Cfg {
            base,
            fuse: 0,
            affine_max: 420,
            trace: false,
        }
    }
    /// ord_q(base)
    pub fn ord(&self, q: u32) -> Result<usize, String> {
        if !is_prime(q) {
            return Err(format!("{q} is not prime"));
        }
        let q = q as u64;
        // For prime q, these two residues are exactly the failures of gcd(q, b(b-1)) = 1.
        let b = self.base % q;
        if b == 0 || b == 1 {
            return Err(format!(
                "prime {q} divides {} (base b = {})",
                if b == 0 { "b" } else { "b-1" },
                self.base
            ));
        }
        let (mut x, mut d) = (b, 1usize);
        while x != 1 {
            x = x * b % q;
            d += 1;
        }
        Ok(d)
    }
}

fn is_prime(q: u32) -> bool {
    if q < 2 || q.is_multiple_of(2) {
        return q == 2;
    }
    let mut d = 3;
    while d <= q / d {
        if q.is_multiple_of(d) {
            return false;
        }
        d += 2;
    }
    true
}

// Flush before the hashbrown map reaches 7/8 of 2^23 slots.
const RAW_LIMIT: usize = 7_000_000;
const SIGMA_LIMIT: usize = 1 << 24;

fn gcd(a: usize, b: usize) -> usize {
    if b == 0 {
        a
    } else {
        gcd(b, a % b)
    }
}
fn lcm(a: usize, b: usize) -> Result<usize, String> {
    (a / gcd(a, b))
        .checked_mul(b)
        .ok_or_else(|| format!("order LCM overflow for {a} and {b}"))
}

struct Group<'a> {
    primes: &'a [u32],
    orders: Vec<usize>,
    m: u128,
    t: usize,
}

impl<'a> Group<'a> {
    fn new(cfg: &Cfg, primes: &'a [u32], seen: &mut HashSet<u32>) -> Result<Self, String> {
        if primes.is_empty() {
            return Err("empty prime group".into());
        }
        let mut orders = Vec::with_capacity(primes.len());
        let (mut m, mut t) = (1u128, 1usize);
        for &q in primes {
            if !seen.insert(q) {
                return Err(format!("duplicate prime {q}"));
            }
            let d = cfg.ord(q)?;
            orders.push(d);
            t = lcm(t, d)?;
            m = m
                .checked_mul(q as u128)
                .ok_or("prime product exceeds u128")?;
        }
        Ok(Self {
            primes,
            orders,
            m,
            t,
        })
    }
}

// A group may need padding to its interface, but that must never enlarge the global period.
fn check_interface(t: usize, g: usize) -> Result<(), String> {
    if g == 0 || !t.is_multiple_of(g) {
        return Err(format!(
            "interface {g} must be positive and divide the order LCM {t}"
        ));
    }
    Ok(())
}

/// Booth: start of the lexicographically least rotation, O(n).
fn least_rotation(s: &[u16], f: &mut Vec<i32>) -> usize {
    let n = s.len();
    f.clear();
    f.resize(2 * n, -1);
    let mut k: i64 = 0;
    for j in 1..(2 * n) as i64 {
        let sj = s[j as usize % n];
        let mut i = f[(j - k - 1) as usize] as i64;
        while i != -1 && sj != s[((k + i + 1) as usize) % n] {
            if sj < s[((k + i + 1) as usize) % n] {
                k = j - i - 1;
            }
            i = f[i as usize] as i64;
        }
        if i == -1 && sj != s[((k + i + 1) as usize) % n] {
            if sj < s[((k + i + 1) as usize) % n] {
                k = j;
            }
            f[(j - k) as usize] = -1;
        } else {
            f[(j - k) as usize] = (i + 1) as i32;
        }
    }
    k as usize
}

/// unit multiplication tables x -> u x mod L, built before threads start
#[derive(Default)]
struct Units {
    perms: HashMap<usize, Vec<Vec<u16>>>,
}
impl Units {
    fn ensure(&mut self, l: usize, affine_max: usize) {
        if l > 2 && l <= affine_max && !self.perms.contains_key(&l) {
            let mut ps = vec![];
            for u in 1..l {
                if gcd(u, l) == 1 {
                    ps.push((0..l).map(|x| (u * x % l) as u16).collect());
                }
            }
            self.perms.insert(l, ps);
        }
    }
}

struct Canon<'a> {
    ps: Option<&'a Vec<Vec<u16>>>,
    w: Vec<u16>,
    r: Vec<u16>,
    best: Vec<u16>,
    f: Vec<i32>,
    l: usize,
}
impl<'a> Canon<'a> {
    fn new(l: usize, u: &'a Units) -> Canon<'a> {
        Canon {
            ps: u.perms.get(&l),
            w: vec![0; l],
            r: vec![0; l],
            best: vec![0; l],
            f: vec![],
            l,
        }
    }
    fn rot(a: &[u16], out: &mut [u16], f: &mut Vec<i32>) {
        let n = a.len();
        let k = least_rotation(a, f);
        for i in 0..n {
            out[i] = a[(i + k) % n];
        }
    }
    /// canonical form of v (minimum over translations and, when tabulated, units)
    fn canon(&mut self, v: &[u16]) -> &[u16] {
        if self.l <= 1 {
            self.best.copy_from_slice(v);
            return &self.best;
        }
        match self.ps {
            None => Canon::rot(v, &mut self.best, &mut self.f),
            Some(ps) => {
                let mut first = true;
                for p in ps {
                    for x in 0..self.l {
                        self.w[p[x] as usize] = v[x];
                    }
                    Canon::rot(&self.w, &mut self.r, &mut self.f);
                    if first || self.r < self.best {
                        self.best.copy_from_slice(&self.r);
                        first = false;
                    }
                }
            }
        }
        &self.best
    }
}

fn pack(v: &[u16], width: usize) -> Vec<u8> {
    let mut k = vec![0u8; v.len() * width];
    for (i, &x) in v.iter().enumerate() {
        if width == 1 {
            k[i] = x as u8;
        } else {
            k[2 * i] = (x >> 8) as u8;
            k[2 * i + 1] = (x & 255) as u8;
        }
    }
    k
}
fn unpack(k: &[u8], width: usize, v: &mut Vec<u16>) {
    v.clear();
    for i in 0..k.len() / width {
        v.push(if width == 1 {
            k[i] as u16
        } else {
            (k[2 * i] as u16) << 8 | k[2 * i + 1] as u16
        });
    }
}

// ---------------------------------------------------------------- plain run

/// Result of a base-prime run: nu histogram (g == 1) or canonical final vectors over Z/g (g > 1).
#[derive(Default, Clone)]
pub struct Hist {
    pub h: BTreeMap<usize, u128>,
    pub h256: BTreeMap<usize, U256>,
    pub fin: BTreeMap<Vec<u16>, u128>,
    pub m: u128,
    pub t: usize,
}

struct TailLocal {
    h: Vec<u128>,
    raw: FMap<u128, u128>,
    fins: FMap<Vec<u16>, u128>,
}

struct Tail<'a> {
    primes: &'a [u32],
    d: &'a [usize],
    l: &'a [usize],
    n: usize,
    g: usize,
    packed: bool,
}
impl Tail<'_> {
    fn dfs(
        &self,
        i: usize,
        v: &[u16],
        w: u128,
        bufs: &mut [Vec<u16>],
        loc: &mut TailLocal,
        cg: &mut Canon,
    ) {
        let n = self.n;
        if i == n {
            if self.g == 1 {
                loc.h[v[0] as usize] += w;
            } else if self.packed {
                let mut key = 0u128;
                for (c, &value) in v[..self.g].iter().enumerate() {
                    key |= (value as u128) << (8 * c);
                }
                *loc.raw.entry(key).or_insert(0) += w;
            } else {
                *loc.fins.entry(cg.canon(v).to_vec()).or_insert(0) += w;
            }
            return;
        }
        let (q, dq, lc, ln) = (self.primes[i] as u128, self.d[i], self.l[i], self.l[i + 1]);
        if self.g == 1 && i + 1 == n {
            // lc == dq: nu = sum - v[s]
            let s: usize = v[..lc].iter().map(|&x| x as usize).sum();
            loc.h[s] += w * (q - dq as u128);
            for &value in &v[..dq] {
                loc.h[s - value as usize] += w;
            }
            return;
        }
        let mut o = std::mem::take(&mut bufs[i + 1]);
        o.iter_mut().for_each(|x| *x = 0);
        for x in 0..lc {
            o[x % ln] += v[x];
        }
        self.dfs(i + 1, &o, w * (q - dq as u128), bufs, loc, cg);
        for s in 0..dq {
            o.iter_mut().for_each(|x| *x = 0);
            for x in 0..lc {
                if x % dq != s {
                    o[x % ln] += v[x];
                }
            }
            self.dfs(i + 1, &o, w, bufs, loc, cg);
        }
        bufs[i + 1] = o;
    }
}

pub fn run(cfg: &Cfg, primes: &[u32], g: usize) -> Result<Hist, String> {
    let group = Group::new(cfg, primes, &mut HashSet::new())?;
    check_interface(group.t, g)?;
    run_group(cfg, &group, g)
}

fn run_group(cfg: &Cfg, group: &Group<'_>, g: usize) -> Result<Hist, String> {
    let primes = group.primes;
    let d = &group.orders;
    let n = primes.len();
    let mut l = vec![g; n + 1];
    for i in (0..n).rev() {
        l[i] = lcm(l[i + 1], d[i])?;
    }
    let t = l[0];
    if t > 65535 {
        return Err("T0 too large for uint16 counts".into());
    }
    let mut out = Hist {
        m: group.m,
        t,
        ..Default::default()
    };
    let width = |i: usize| if t / l[i] <= 255 { 1 } else { 2 };
    let nt = rayon::current_num_threads();

    let mut units = Units::default();
    for &li in &l {
        units.ensure(li, cfg.affine_max);
    }
    units.ensure(g, cfg.affine_max);
    let mut st: FMap<Vec<u8>, u128> = fmap();
    {
        let mut c = Canon::new(l[0], &units);
        let v0 = vec![(t / l[0]) as u16; l[0]];
        st.insert(pack(c.canon(&v0), width(0)), 1);
    }
    if cfg.trace {
        eprintln!("M0 = {}\nT0 = {}", out.m, t);
    }
    let k = cfg.fuse.min(n);
    for i in 0..n - k {
        let (q, dq, lc, ln) = (primes[i] as u128, d[i], l[i], l[i + 1]);
        let (wc, wn) = (width(i), width(i + 1));
        let sv: Vec<(Vec<u8>, u128)> = std::mem::take(&mut st).into_iter().collect();
        let parts: Vec<FMap<Vec<u8>, u128>> = (0..nt)
            .into_par_iter()
            .map(|tid| {
                let mut c = Canon::new(ln, &units);
                let mut v: Vec<u16> = vec![];
                let mut o = vec![0u16; ln];
                let mut nx = fmap();
                for (idx, (key, w)) in sv.iter().enumerate() {
                    if idx % nt != tid {
                        continue;
                    }
                    unpack(key, wc, &mut v);
                    o.iter_mut().for_each(|x| *x = 0);
                    for x in 0..lc {
                        o[x % ln] += v[x];
                    }
                    *nx.entry(pack(c.canon(&o), wn)).or_insert(0) += w * (q - dq as u128);
                    for s in 0..dq {
                        o.iter_mut().for_each(|x| *x = 0);
                        for x in 0..lc {
                            if x % dq != s {
                                o[x % ln] += v[x];
                            }
                        }
                        *nx.entry(pack(c.canon(&o), wn)).or_insert(0) += *w;
                    }
                }
                nx
            })
            .collect();
        drop(sv);
        let mut it = parts.into_iter();
        st = it.next().unwrap();
        for p in it {
            for (kk, w) in p {
                *st.entry(kk).or_insert(0) += w;
            }
        }
        if cfg.trace {
            eprintln!(
                "step {}: q={} ord={} L={}->{} states={}",
                i + 1,
                q,
                dq,
                lc,
                ln,
                st.len()
            );
        }
    }

    let i0 = n - k;
    let packed = g > 1 && g <= 16 && t / g <= 255;
    let sv: Vec<(Vec<u8>, u128)> = std::mem::take(&mut st).into_iter().collect();
    let tail = Tail {
        primes,
        d,
        l: &l,
        n,
        g,
        packed,
    };
    let locs: Vec<TailLocal> = (0..nt)
        .into_par_iter()
        .map(|tid| {
            let mut cg = Canon::new(g, &units);
            let mut bufs: Vec<Vec<u16>> = (0..=n)
                .map(|i| if i >= i0 { vec![0u16; l[i]] } else { vec![] })
                .collect();
            let mut loc = TailLocal {
                h: vec![0u128; t + 1],
                raw: fmap(),
                fins: fmap(),
            };
            let mut v: Vec<u16> = vec![];
            for (idx, (key, w)) in sv.iter().enumerate() {
                if idx % nt != tid {
                    continue;
                }
                unpack(key, width(i0), &mut v);
                tail.dfs(i0, &v, *w, &mut bufs, &mut loc, &mut cg);
            }
            loc
        })
        .collect();
    let mut tot = 0u128;
    for nu in 0..=t {
        let c: u128 = locs.iter().map(|x| x.h[nu]).sum();
        if c != 0 {
            out.h.insert(nu, c);
            tot += c;
        }
    }
    let mut cg = Canon::new(g, &units);
    for loc in locs {
        for (v, w) in loc.fins {
            *out.fin.entry(v).or_insert(0) += w;
            tot += w;
        }
        let mut v = vec![0u16; g];
        for (key, w) in loc.raw {
            for (c, value) in v.iter_mut().enumerate() {
                *value = ((key >> (8 * c)) & 255) as u16;
            }
            *out.fin.entry(cg.canon(&v).to_vec()).or_insert(0) += w;
            tot += w;
        }
    }
    if tot != out.m {
        return Err("histogram total != M0".into());
    }
    Ok(out)
}

// ---------------------------------------------------------------- groups over an interface Z/g

type Gv = [u16; 16];
type GMap = FMap<Gv, u128>;

// Weights within a side fit in u128. Only the final B x A pairing uses U256.
struct Side<'a> {
    groups: Vec<Group<'a>>,
    m: u128,
    t: usize,
}

fn prepare_side<'a>(
    cfg: &Cfg,
    groups: &'a [Vec<u32>],
    g: usize,
    seen: &mut HashSet<u32>,
) -> Result<Side<'a>, String> {
    let mut side = Side {
        groups: Vec::with_capacity(groups.len()),
        m: 1,
        t: 1,
    };
    for primes in groups {
        let group = Group::new(cfg, primes, seen)?;
        // Private periods after padding to g are coprime iff the common period divides g.
        if !g.is_multiple_of(gcd(side.t, group.t)) {
            return Err("private parts not independent".into());
        }
        side.t = lcm(side.t, group.t)?;
        side.m = side
            .m
            .checked_mul(group.m)
            .ok_or("prime product exceeds u128")?;
        side.groups.push(group);
    }
    Ok(side)
}

fn group_perms(g: usize, affine_max: usize) -> Vec<Vec<usize>> {
    let units: Vec<usize> = if g > 2 && g <= affine_max {
        (1..g).filter(|&u| gcd(u, g) == 1).collect()
    } else {
        vec![1]
    };
    let mut ps = vec![];
    for &u in &units {
        for t in 0..g {
            ps.push((0..g).map(|x| (u * x + t) % g).collect());
        }
    }
    ps
}

fn gcanon(v: &Gv, g: usize, ps: &[Vec<usize>]) -> Gv {
    let mut best = [0u16; 16];
    let mut first = true;
    let mut w = [0u16; 16];
    for p in ps {
        for x in 0..g {
            w[p[x]] = v[x];
        }
        if first || w < best {
            best = w;
            first = false;
        }
    }
    best
}

fn expand_orbits(hg: &Hist, g: usize, ps: &[Vec<usize>]) -> Result<Vec<(Gv, u128)>, String> {
    let mut el = vec![];
    if g == 1 {
        // In this case run_group stores scalar counts directly in the histogram.
        for (&nu, &w) in &hg.h {
            let mut v = [0; 16];
            v[0] = nu as u16;
            el.push((v, w));
        }
        return Ok(el);
    }
    let mut tot = 0u128;
    for (b, &wb) in &hg.fin {
        let mut bb = [0u16; 16];
        bb[..g].copy_from_slice(&b[..g]);
        let mut orbit: Vec<Gv> = ps
            .iter()
            .map(|p| {
                let mut im = [0u16; 16];
                for x in 0..g {
                    im[p[x]] = bb[x];
                }
                im
            })
            .collect();
        orbit.sort();
        orbit.dedup();
        if wb % orbit.len() as u128 != 0 {
            return Err("orbit weight not divisible".into());
        }
        let per = wb / orbit.len() as u128;
        el.extend(orbit.into_iter().map(|e| (e, per)));
        tot += wb;
    }
    if tot != hg.m {
        return Err("group weight mismatch".into());
    }
    Ok(el)
}

/// Group product over Z/g. Groups meet in r mod g, private parts independent: nu = sum_c prod_G alpha_G(c).
pub fn group_run(cfg: &Cfg, groups: &[Vec<u32>], g: usize) -> Result<Hist, String> {
    if !(1..=16).contains(&g) {
        return Err("interface g must be in 1..=16".into());
    }
    if groups.is_empty() {
        return Err("expected at least one prime group".into());
    }
    let side = prepare_side(cfg, groups, g, &mut HashSet::new())?;
    check_interface(side.t, g)?;
    if side.t / g > 65535 {
        return Err("T0/g too large for uint16 products".into());
    }
    let nt = rayon::current_num_threads();
    let ps = group_perms(g, cfg.affine_max);
    let mut out = Hist {
        m: side.m,
        t: side.t,
        ..Default::default()
    };
    let mut elems: Vec<Vec<(Gv, u128)>> = vec![];
    for gr in &side.groups {
        let hg = run_group(cfg, gr, g)?;
        let el = expand_orbits(&hg, g, &ps)?;
        if cfg.trace {
            eprintln!(
                "group L={} primes={}: {} orbits, {} elements",
                hg.t,
                gr.primes.len(),
                hg.fin.len(),
                el.len()
            );
        }
        elems.push(el);
    }
    let kk = groups.len();
    let mut st: GMap = fmap();
    for (v, w) in &elems[0] {
        *st.entry(gcanon(v, g, &ps)).or_insert(0) += w;
    }
    for (k, group) in elems.iter().enumerate().take(kk - 1).skip(1) {
        let sv: Vec<(Gv, u128)> = std::mem::take(&mut st).into_iter().collect();
        let outs: Vec<GMap> = (0..nt)
            .into_par_iter()
            .map(|tid| {
                let mut raw: GMap = fmap();
                let mut o: GMap = fmap();
                let flush = |raw: &mut GMap, o: &mut GMap| {
                    for (v, w) in raw.drain() {
                        *o.entry(gcanon(&v, g, &ps)).or_insert(0) += w;
                    }
                    *raw = fmap();
                };
                let mut i = tid;
                while i < sv.len() {
                    let (a, wa) = &sv[i];
                    for (b, wb) in group {
                        let mut p = [0u16; 16];
                        for c in 0..g {
                            p[c] = (a[c] as u32 * b[c] as u32) as u16;
                        }
                        *raw.entry(p).or_insert(0) += wa * wb;
                    }
                    if raw.len() > RAW_LIMIT {
                        flush(&mut raw, &mut o);
                    }
                    i += nt;
                }
                flush(&mut raw, &mut o);
                o
            })
            .collect();
        drop(sv);
        let mut it = outs.into_iter();
        st = it.next().unwrap();
        for o in it {
            for (v, w) in o {
                *st.entry(v).or_insert(0) += w;
            }
        }
        if cfg.trace {
            eprintln!("product with group {}: states={}", k + 1, st.len());
        }
    }
    let sv: Vec<(Gv, u128)> = std::mem::take(&mut st).into_iter().collect();
    let hs: Vec<Vec<u128>> = if kk == 1 {
        let mut h = vec![0u128; out.t + 1];
        for (v, w) in &sv {
            h[v[..g].iter().map(|&x| x as usize).sum::<usize>()] += w;
        }
        vec![h]
    } else {
        let last = &elems[kk - 1];
        (0..nt)
            .into_par_iter()
            .map(|tid| {
                let mut h = vec![0u128; out.t + 1];
                let mut i = tid;
                while i < sv.len() {
                    let (a, wa) = &sv[i];
                    for (b, wb) in last {
                        let mut nu = 0usize;
                        for c in 0..g {
                            nu += a[c] as usize * b[c] as usize;
                        }
                        h[nu] += wa * wb;
                    }
                    i += nt;
                }
                h
            })
            .collect()
    };
    let mut tot = 0u128;
    for nu in 0..=out.t {
        let c: u128 = hs.iter().map(|h| h[nu]).sum();
        if c != 0 {
            out.h.insert(nu, c);
            tot += c;
        }
    }
    if tot != out.m {
        return Err("group product total != M0".into());
    }
    if cfg.trace {
        eprintln!("pairing: {} states", sv.len());
    }
    Ok(out)
}

// ---------------------------------------------------------------- two-level interface

/// B groups meet in r mod 12; A groups have orders prime to 3, so alpha depends on c mod 4 only. With
/// sigma_s = sum_{c = s (4)} pi_B(c): nu = sum_{s mod 4} sigma_s * beta_A(s), beta_A = prod over A groups of alpha.
pub fn hier_run(cfg: &Cfg, bg: &[Vec<u32>], ag: &[Vec<u32>]) -> Result<Hist, String> {
    if bg.len() < 2 || ag.is_empty() {
        return Err("--hier requires at least two B groups and at least one A group".into());
    }
    let (g, h) = (12usize, 4usize);
    let mut seen = HashSet::new();
    let b = prepare_side(cfg, bg, g, &mut seen)?;
    let a = prepare_side(cfg, ag, h, &mut seen)?;
    if a.t % 3 == 0 {
        return Err("A group order divisible by 3".into());
    }
    if h % gcd(b.t, a.t) != 0 {
        return Err("private parts not independent".into());
    }
    let t = lcm(b.t, a.t)?;
    check_interface(t, g)?;
    if t / g > 65535 {
        return Err("T0 too large".into());
    }
    // Each packed sigma lane sums three B entries, each bounded by the B private period.
    if b.t / gcd(b.t, g) > u16::MAX as usize / 3 {
        return Err("B slice sums exceed uint16".into());
    }
    let nt = rayon::current_num_threads();
    let ps = group_perms(g, cfg.affine_max);
    let ps4 = group_perms(h, cfg.affine_max);
    let m256 = U256::mul128(b.m, a.m);
    let mut out = Hist {
        m: m256.lo,
        t,
        ..Default::default()
    };
    let mut be: Vec<Vec<(Gv, u128)>> = vec![];
    for gr in &b.groups {
        let hg = run_group(cfg, gr, g)?;
        be.push(expand_orbits(&hg, g, &ps)?);
        if cfg.trace {
            eprintln!("B group L={}: {} elements", hg.t, be.last().unwrap().len());
        }
    }
    let mut alaw: FMap<u64, u128> = fmap();
    alaw.insert(0x0001_0001_0001_0001, 1);
    for gr in &a.groups {
        let hg = run_group(cfg, gr, h)?;
        let el = expand_orbits(&hg, h, &ps4)?;
        let mut nx: FMap<u64, u128> = fmap();
        for (&k, &w) in &alaw {
            for (b, wb) in &el {
                let mut key = 0u64;
                for (s, &value) in b[..h].iter().enumerate() {
                    key |= (((k >> (16 * s)) & 0xFFFF) * value as u64) << (16 * s);
                }
                *nx.entry(key).or_insert(0) += w * wb;
            }
        }
        alaw = nx;
        if cfg.trace {
            eprintln!(
                "A group L={}: {} elements, A law {}",
                hg.t,
                el.len(),
                alaw.len()
            );
        }
    }
    let kk = bg.len();
    let mut st: GMap = fmap();
    for (v, w) in &be[0] {
        *st.entry(gcanon(v, g, &ps)).or_insert(0) += w;
    }
    for (k, group) in be.iter().enumerate().take(kk - 1).skip(1) {
        let mut nx: GMap = fmap();
        for (a, wa) in &st {
            for (b, wb) in group {
                let mut p = [0u16; 16];
                for c in 0..g {
                    p[c] = (a[c] as u32 * b[c] as u32) as u16;
                }
                *nx.entry(gcanon(&p, g, &ps)).or_insert(0) += wa * wb;
            }
        }
        st = nx;
        if cfg.trace {
            eprintln!("B product {}: states={}", k + 1, st.len());
        }
    }
    let sv: Vec<(Gv, u128)> = std::mem::take(&mut st).into_iter().collect();
    let last = &be[kk - 1];
    let nl = last.len();
    let lb: Vec<Vec<u16>> = (0..g)
        .map(|c| last.iter().map(|e| e.0[c]).collect())
        .collect();
    let lw: Vec<u128> = last.iter().map(|e| e.1).collect();
    let canon4 = |key: u64| -> u64 {
        let mut best = [u16::MAX; 4];
        for p in &ps4 {
            let mut e = [0u16; 4];
            for s in 0..h {
                e[p[s]] = ((key >> (16 * s)) & 0xFFFF) as u16;
            }
            if e < best {
                best = e;
            }
        }
        (0..h).fold(0u64, |k, s| k | (best[s] as u64) << (16 * s))
    };
    let mut avec: Vec<(u64, u128)> = alaw.into_iter().collect();
    let esum = |k: u64| (0..h).map(|t| (k >> (16 * t)) & 0xFFFF).sum::<u64>();
    avec.sort_by_key(|x| (esum(x.0), x.0));
    let na = avec.len();
    let ab: Vec<Vec<u32>> = (0..h)
        .map(|s| {
            avec.iter()
                .map(|e| ((e.0 >> (16 * s)) & 0xFFFF) as u32)
                .collect()
        })
        .collect();
    let aw: Vec<u128> = avec.iter().map(|e| e.1).collect();
    let tt = out.t;
    let hs: Vec<Vec<U256>> = (0..nt)
        .into_par_iter()
        .map(|tid| {
            let mut hh = vec![U256::default(); tt + 1];
            let mut nu = vec![0u64; na];
            let mut loc = vec![0u128; tt + 1];
            let mut touched: Vec<u32> = Vec::with_capacity(na);
            let mut pair_out = |o: &mut FMap<u64, u128>| {
                for (&key, &w) in o.iter() {
                    nu.iter_mut().for_each(|x| *x = 0);
                    for (s, row) in ab.iter().enumerate() {
                        let vs = (key >> (16 * s)) & 0xFFFF;
                        for (x, &a) in nu.iter_mut().zip(row) {
                            *x += vs * a as u64;
                        }
                    }
                    for j in 0..na {
                        let t = nu[j] as usize;
                        if loc[t] == 0 {
                            touched.push(t as u32);
                        }
                        loc[t] += aw[j];
                    }
                    for &t in &touched {
                        hh[t as usize].add_mul(w, loc[t as usize]);
                        loc[t as usize] = 0;
                    }
                    touched.clear();
                }
                *o = fmap();
            };
            let mut raw: FMap<u64, u128> = fmap();
            let mut o: FMap<u64, u128> = fmap();
            let mut part = vec![0u32; h * nl];
            let mut i = tid;
            while i < sv.len() {
                let (a, wa) = &sv[i];
                part.iter_mut().for_each(|x| *x = 0);
                for c in 0..g {
                    let ac = a[c] as u32;
                    let pp = &mut part[(c % h) * nl..(c % h + 1) * nl];
                    for (x, &l) in pp.iter_mut().zip(&lb[c]) {
                        *x += ac * l as u32;
                    }
                }
                for j in 0..nl {
                    let mut key = 0u64;
                    for s in 0..h {
                        key |= (part[s * nl + j] as u64) << (16 * s);
                    }
                    *raw.entry(key).or_insert(0) += wa * lw[j];
                }
                if raw.len() > RAW_LIMIT {
                    for (k, w) in raw.drain() {
                        *o.entry(canon4(k)).or_insert(0) += w;
                    }
                    raw = fmap();
                    if o.len() > SIGMA_LIMIT {
                        pair_out(&mut o);
                    }
                }
                i += nt;
            }
            for (k, w) in raw.drain() {
                *o.entry(canon4(k)).or_insert(0) += w;
            }
            pair_out(&mut o);
            hh
        })
        .collect();
    let mut tot = U256::default();
    for nu in 0..=tt {
        let mut c = U256::default();
        for hh in &hs {
            c.add(hh[nu]);
        }
        if !c.is_zero() {
            out.h256.insert(nu, c);
            out.h.insert(nu, c.lo);
            tot.add(c);
        }
    }
    if tot != m256 {
        return Err("hier total != M0".into());
    }
    Ok(out)
}

// ---------------------------------------------------------------- brute force (known-answer reference)

/// Direct enumeration over a mod M0 and r mod T0 (only for tiny prime sets).
pub fn brute(cfg: &Cfg, primes: &[u32]) -> Result<BTreeMap<usize, u128>, String> {
    let group = Group::new(cfg, primes, &mut HashSet::new())?;
    let m = u64::try_from(group.m).map_err(|_| "brute-force prime product exceeds u64")?;
    let t = group.t;
    // residue b^r mod q for r in 0..T
    let pw: Vec<Vec<u64>> = primes
        .iter()
        .map(|&q| {
            let b = cfg.base % q as u64;
            let mut x = 1;
            (0..t)
                .map(|_| {
                    let y = x;
                    x = x * b % q as u64;
                    y
                })
                .collect()
        })
        .collect();
    let mut h = BTreeMap::new();
    for a in 0..m {
        let nu = (0..t)
            .filter(|&r| {
                primes
                    .iter()
                    .zip(&pw)
                    .all(|(&q, powers)| a % q as u64 != powers[r])
            })
            .count();
        *h.entry(nu).or_insert(0u128) += 1;
    }
    Ok(h)
}

// ---------------------------------------------------------------- CLI

/// `romlow upper-hist --base B [--groups G | --hier] [--fuse K] [--threads N] [--affine-max L] [--quiet] q.. [/ q.. | q..]`
/// Prints `nu count` lines on stdout, trace on stderr.
pub fn cli(args: &[String]) -> Result<(), String> {
    let mut cfg = Cfg::new(2);
    cfg.trace = true;
    let mut groups_g = None;
    let mut hier = false;
    let mut threads = 0usize;
    let mut groups: Vec<Vec<u32>> = vec![vec![]];
    let mut a_start = None;
    let mut i = 0;
    let num = |s: Option<&String>| -> Result<usize, String> {
        s.ok_or("missing value")?
            .parse::<usize>()
            .map_err(|e| e.to_string())
    };
    while i < args.len() {
        match args[i].as_str() {
            "--base" => {
                i += 1;
                cfg.base = args
                    .get(i)
                    .ok_or("missing base")?
                    .parse()
                    .map_err(|_| "invalid u64 base")?
            }
            "--fuse" => {
                i += 1;
                cfg.fuse = num(args.get(i))?
            }
            "--threads" => {
                i += 1;
                threads = num(args.get(i))?
            }
            "--affine-max" => {
                i += 1;
                cfg.affine_max = num(args.get(i))?
            }
            "--groups" => {
                i += 1;
                groups_g = Some(num(args.get(i))?)
            }
            "--hier" => hier = true,
            "--quiet" => cfg.trace = false,
            "/" => groups.push(vec![]),
            "|" => {
                if a_start.replace(groups.len()).is_some() {
                    return Err("--hier requires exactly one '|' separator".into());
                }
                groups.push(vec![])
            }
            s => {
                let q: u32 = s.parse().map_err(|_| format!("bad argument {s}"))?;
                groups.last_mut().unwrap().push(q);
            }
        }
        i += 1;
    }
    if hier && groups_g.is_some() {
        return Err("--groups and --hier are mutually exclusive".into());
    }
    if !hier && a_start.is_some() {
        return Err("'|' requires --hier".into());
    }
    if !hier && groups_g.is_none() && groups.len() > 1 {
        return Err("'/' requires --groups or --hier".into());
    }
    if threads > 0 {
        rayon::ThreadPoolBuilder::new()
            .num_threads(threads)
            .build_global()
            .map_err(|e| e.to_string())?;
    }
    let print = |h: &BTreeMap<usize, u128>| {
        for (nu, c) in h {
            println!("{nu} {c}");
        }
    };
    if hier {
        let a_start = a_start.ok_or("--hier requires exactly one '|' separator")?;
        let r = hier_run(&cfg, &groups[..a_start], &groups[a_start..])?;
        for (nu, c) in &r.h256 {
            println!("{nu} {c}");
        }
        eprintln!("entries = {}", r.h.len());
    } else if let Some(g) = groups_g {
        let r = group_run(&cfg, &groups, g)?;
        print(&r.h);
        eprintln!("entries = {}", r.h.len());
    } else {
        let r = run(&cfg, &groups[0], 1)?;
        print(&r.h);
        eprintln!("entries = {}", r.h.len());
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cfg(base: u64, fuse: usize, am: usize) -> Cfg {
        Cfg {
            base,
            fuse,
            affine_max: am,
            trace: false,
        }
    }

    fn rejects(input: &str, reason: &str) {
        let args: Vec<_> = input.split_whitespace().map(String::from).collect();
        let err = cli(&args).expect_err(input);
        assert!(
            err.contains(reason),
            "{input}: expected {reason:?}, got {err:?}"
        );
    }

    #[test]
    fn rejects_invalid_moduli_before_order_loop() {
        for q in [0, 1, 6, 9, 49, 561, u32::MAX] {
            rejects(&format!("--base 2 {q}"), "not prime");
        }
        rejects("--base 6 3", "divides b");
        rejects("--base 10 3", "divides b-1");
        rejects("--base 2 --groups 2 3 / 9", "not prime");
        rejects("--base 2 --hier 3 / 7 | 9", "not prime");
    }

    #[test]
    fn rejects_duplicate_primes_across_groups_and_sides() {
        rejects("--base 2 3 3", "duplicate prime 3");
        rejects("--base 2 --groups 2 3 / 3", "duplicate prime 3");
        rejects("--hier 3 / 7 3 | 5", "duplicate prime 3");
        rejects("--hier 3 / 7 | 5 / 5", "duplicate prime 5");
        rejects("--hier 3 / 7 | 3", "duplicate prime 3");
    }

    #[test]
    fn interface_must_divide_global_order_lcm() {
        rejects("--base 2 --groups 4 3", "order LCM 2");
        rejects("--groups 0 3", "interface");
        rejects("--hier 3 / 7 | 31", "order LCM 30");
        let c = Cfg::new(2);
        for g in [1, 2, 3, 6] {
            let r = group_run(&c, &[vec![3], vec![7]], g).unwrap();
            assert_eq!(r.t, 6);
            assert_eq!(r.h, brute(&c, &[3, 7]).unwrap());
        }
    }

    #[test]
    fn rejects_malformed_groups() {
        rejects("--hier 3 / 7", "exactly one '|'");
        rejects("--hier 3 / 7 | 5 | 17", "exactly one '|'");
        rejects("--hier 7 | 5", "at least two B groups");
        for s in [
            "3 / 7 |",
            "3 / / 7 | 5",
            "/ 3 / 7 | 5",
            "3 / 7 | / 5",
            "3 / 7 | 5 /",
        ] {
            rejects(&format!("--hier {s}"), "empty prime group");
        }
        rejects("--groups 2 3 /", "empty prime group");
        rejects("--hier --groups 12 3 / 7 | 5", "mutually exclusive");
        rejects("3 / 7", "requires --groups");
        rejects("--groups 2 3 | 7", "requires --hier");
    }

    #[test]
    fn huge_base_matches_known_histogram() {
        let c = Cfg::new(18_446_744_073_709_551_610); // 3 mod 7, order 6
        let expected = BTreeMap::from([(5, 6), (6, 1)]);
        assert_eq!(brute(&c, &[7]).unwrap(), expected);
        assert_eq!(run(&c, &[7], 1).unwrap().h, expected);
    }

    #[test]
    fn rejects_overflow_before_building_histogram() {
        assert!(lcm(usize::MAX, 2).is_err());
        assert_eq!(lcm(usize::MAX, usize::MAX).unwrap(), usize::MAX);
        rejects(
            "--base 2 394783681 4278255361 61681 65537 6700417 641 257",
            "prime product",
        );
        rejects(
            "--base 2 --hier 7 / 131071 / 524287 / 439 | 5",
            "B slice sums",
        );
    }

    #[test]
    fn plain_equals_brute_force_bases() {
        let sets: Vec<(u64, Vec<Vec<u32>>)> = vec![
            (
                2,
                vec![
                    vec![3, 5, 7, 13],
                    vec![7, 3, 31, 5],
                    vec![17, 3, 5],
                    vec![13, 7, 5, 3],
                    vec![43, 127, 3, 7],
                ],
            ),
            (
                3,
                vec![
                    vec![5, 7, 13],
                    vec![7, 13, 41],
                    vec![5, 11, 7],
                    vec![73, 7, 13],
                    vec![61, 11, 5],
                ],
            ),
            (
                5,
                vec![
                    vec![3, 7, 11],
                    vec![13, 7, 3],
                    vec![31, 3, 7],
                    vec![11, 71, 3],
                ],
            ),
            (
                6,
                vec![
                    vec![7, 11, 13],
                    vec![37, 7, 11],
                    vec![31, 7, 13],
                    vec![17, 7, 13],
                ],
            ),
            (
                7,
                vec![
                    vec![5, 11, 13],
                    vec![19, 5, 11],
                    vec![29, 5, 13],
                    vec![43, 5, 11],
                ],
            ),
            (
                10,
                vec![
                    vec![7, 11, 13],
                    vec![37, 7, 11],
                    vec![41, 7, 13],
                    vec![101, 7, 11],
                ],
            ),
        ];
        for (b, ss) in sets {
            for am in [0, 420] {
                for f in [0, 2, 4] {
                    for p in &ss {
                        let c = cfg(b, f, am);
                        assert_eq!(
                            run(&c, p, 1).unwrap().h,
                            brute(&c, p).unwrap(),
                            "base {b} {p:?} fuse {f} am {am}"
                        );
                    }
                }
            }
        }
    }

    /// groups and hier against the plain run on the union (itself checked against brute force above)
    #[test]
    fn groups_and_hier_equal_plain() {
        for am in [0, 420] {
            let c = cfg(2, 2, am);
            let g1: Vec<Vec<u32>> = vec![vec![3, 7, 5, 13], vec![29], vec![73, 19]];
            let g2: Vec<Vec<u32>> = vec![vec![29, 43], vec![3, 5], vec![73], vec![17, 7]];
            for gg in [&g1, &g2] {
                let all: Vec<u32> = gg.iter().flatten().copied().collect();
                let r = run(&cfg(2, 0, am), &all, 1).unwrap().h;
                for g in [12usize, 4] {
                    match group_run(&c, gg, g) {
                        Ok(h) => assert_eq!(h.h, r),
                        Err(e) => assert!(e.contains("private parts"), "{e}"),
                    }
                }
            }
            let b: Vec<Vec<u32>> = vec![vec![3, 7, 5, 13], vec![73, 19], vec![17]];
            let a: Vec<Vec<u32>> = vec![vec![29, 43], vec![23]];
            let b2: Vec<Vec<u32>> = vec![vec![3, 7], vec![31, 11]];
            let a2: Vec<Vec<u32>> = vec![vec![29], vec![8191, 53]];
            for (bb, aa) in [(b, a), (b2, a2)] {
                let mut all = bb.clone();
                all.extend(aa.iter().cloned());
                assert_eq!(
                    hier_run(&c, &bb, &aa).unwrap().h,
                    group_run(&c, &all, 12).unwrap().h
                );
            }
        }
    }

    #[test]
    fn u256_arith_and_print() {
        let x = U256::mul128(!0u128, !0u128); // 2^256 - 2^129 + 1
        assert_eq!((x.lo, x.hi), (1, !0u128 - 1));
        let mut y = U256 { lo: 1, hi: 0 };
        for _ in 0..40 {
            y = y.mul_small(10);
        }
        assert_eq!(y.to_string(), format!("1{}", "0".repeat(40)));
        let z = U256::mul128(
            12345678901234567u128 * 1_000_000_000_000,
            98765432109876543u128 * 1_000_000_000,
        );
        assert_eq!(
            z.to_string(),
            "1219326311370217861743636654061881000000000000000000000"
        );
    }
}

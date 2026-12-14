//! Exact enumeration of the residue classes k mod l for Proposition 4.2 of Tomar (Hexagon 2611.00472).
//!
//! l = BASE * CORE * IND primes. r in Z/P is written (x, y_q) with x = r mod Pc and y_q = r mod q for the independent
//! primes q (P = Pc * prod q). BASE and CORE primes have orders dividing Pc and exclude classes of x; an independent
//! prime p has order q * m_p (m_p | M | Pc) and excludes {x = a (m_p), y_q = b}. Then (Tomar, Appendix A)
//!   S_g(U) = sum_{u,v mod M} W^{g_ind}(u,v) T_{g_c}(u,v),   s = sum_u N^M_u F(u),
//! with T_{g_c}(u,v) = #{(x1,x2) in X^2 : x1 = x2 (g_c), x1 = u, x2 = v (M)} for the core mask X, and W, F products over
//! q of per-component tables. Classes are grouped: BASE masks by rotation orbit (period P0), CORE rows explicitly with
//! identical masks merged, independent option tuples by their (F, W) signature.
//!
//! Output per Pintz index j: A1[j] = sum of weight * s and SJ[j][g] = sum of weight * S_g over all classes with s > 0,
//! exact (u128, every product checked). j is chosen in floating point at the tail vertex alpha = theta e_P; any j >= 1
//! is valid, so the choice only affects tightness.
use rayon::prelude::*;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashMap};

const WORDS: usize = 8; // core masks up to 512 bits
type Mask = [u64; WORDS];

#[derive(Deserialize, Serialize, Clone)]
pub struct EnumIn {
    pub base: Vec<(u64, u64)>,
    pub core: Vec<(u64, u64)>,
    /// q -> [(p, order)]
    pub ind: BTreeMap<u64, Vec<(u64, u64)>>,
    pub divs: Vec<u64>,
    pub bf: Vec<f64>,
    pub capk: f64,
    pub ptheta: f64,
    #[serde(default)]
    pub orbit_range: Option<(usize, usize)>,
    /// base b of p + b^k (default 2); the masks need b^r mod p for the base primes
    #[serde(default = "two", skip_serializing_if = "is_two")]
    pub b: u64,
}

fn two() -> u64 {
    2
}
fn is_two(b: &u64) -> bool {
    *b == 2
}

#[derive(Serialize, Deserialize)]
pub struct EnumOut {
    pub per: u64,
    pub pc: u64,
    pub p0: u64,
    pub m: u64,
    pub n_orbits: usize,
    pub n_patterns: usize,
    pub rows: u64,
    pub totw: String,
    pub a1: BTreeMap<i64, String>,
    pub sj: BTreeMap<i64, Vec<String>>,
}

fn gcd(mut a: u64, mut b: u64) -> u64 {
    while b != 0 {
        let t = a % b;
        a = b;
        b = t;
    }
    a
}
fn lcm(a: u64, b: u64) -> u64 {
    a / gcd(a, b) * b
}
/// ord_p(b) by iteration (p small: the primes of l)
fn ordb(b: u64, p: u64) -> u64 {
    assert!(!b.is_multiple_of(p), "base prime divides b");
    let (mut x, mut o) = (b % p, 1);
    while x != 1 {
        x = x * b % p;
        o += 1;
    }
    o
}

/// One independent-component signature: multiplicity, F(u), W^1(u,v) = F(u)F(v), W^q(u,v).
struct IndPat {
    mult: u128,
    f: Vec<u64>,
    wq: Vec<u64>,
}

fn ind_patterns(q: u64, ps: &[(u64, u64)], m: usize) -> Vec<IndPat> {
    // options per prime: None (weight p - o) or class j mod o -> (a = j mod m_p, b = j mod q)
    let mut acc: HashMap<(Vec<u64>, Vec<u64>), u128> = HashMap::new();
    let mut choice: Vec<Option<u64>> = vec![None; ps.len()];
    fn rec(
        i: usize,
        q: u64,
        ps: &[(u64, u64)],
        m: usize,
        choice: &mut Vec<Option<u64>>,
        acc: &mut HashMap<(Vec<u64>, Vec<u64>), u128>,
    ) {
        if i == ps.len() {
            let mut w: u128 = 1;
            let mut excl: Vec<u64> = vec![0; m]; // bitset over y in Z/q (q < 64)
            for (k, &(p, o)) in ps.iter().enumerate() {
                match choice[k] {
                    None => w *= (p - o) as u128,
                    Some(j) => {
                        let mp = o / q;
                        let (a, b) = (j % mp, j % q);
                        for u in 0..m as u64 {
                            if u % mp == a {
                                excl[u as usize] |= 1 << b;
                            }
                        }
                    }
                }
            }
            if w == 0 {
                return;
            }
            let f: Vec<u64> = excl.iter().map(|e| q - e.count_ones() as u64).collect();
            let mut wq = vec![0u64; m * m];
            for u in 0..m {
                for v in 0..m {
                    wq[u * m + v] = q - (excl[u] | excl[v]).count_ones() as u64;
                }
            }
            *acc.entry((f, wq)).or_insert(0) += w;
            return;
        }
        let (_, o) = ps[i];
        choice[i] = None;
        rec(i + 1, q, ps, m, choice, acc);
        for j in 0..o {
            choice[i] = Some(j);
            rec(i + 1, q, ps, m, choice, acc);
        }
        choice[i] = None;
    }
    assert!(q < 64);
    rec(0, q, ps, m, &mut choice, &mut acc);
    let tot: u128 = acc.values().sum();
    let prodp: u128 = ps.iter().map(|&(p, _)| p as u128).product();
    assert_eq!(
        tot, prodp,
        "independent multiplicities must add up to prod p"
    );
    let mut v: Vec<IndPat> = acc
        .into_iter()
        .map(|((f, wq), mult)| IndPat { mult, f, wq })
        .collect();
    v.sort_by(|a, b| (&a.f, &a.wq).cmp(&(&b.f, &b.wq)));
    v
}

fn mask_full(n: usize) -> Mask {
    let mut m = [0u64; WORDS];
    for r in 0..n {
        m[r / 64] |= 1 << (r % 64);
    }
    m
}
fn class_mask(n: usize, o: usize, i: usize) -> Mask {
    let mut m = [0u64; WORDS];
    let mut r = i;
    while r < n {
        m[r / 64] |= 1 << (r % 64);
        r += o;
    }
    m
}

type ClassPair = (usize, usize, Vec<(usize, usize)>);

struct Plan {
    per: u64,
    pc: usize,
    p0: usize,
    m: usize,
    ndiv: usize,
    divsc: Vec<u64>,
    ng: usize,
    /// div index of g_c * prod(selected q), [ci][gi]
    gidx: Vec<Vec<usize>>,
    /// distinct L = lcm(g_c, M) values and, per g_c, which L and the pair index lists
    ls: Vec<usize>,
    tl: Vec<(usize, Vec<ClassPair>)>, // per ci: (l-index, [(u, v, [(xu, xv)])])
    // combined independent patterns
    np: usize,
    pmult: Vec<u128>,
    pf: Vec<Vec<u64>>, // [P][u]
    pw: Vec<Vec<u64>>, // [P][gi*M*M + u*M + v]
    bf: Vec<f64>,      // per div
    capk: f64,
    ptheta: f64,
    core: Vec<(u64, u64)>,
    core_cls: Vec<Vec<Mask>>, // per core prime, class masks on Z/Pc
}

#[derive(Clone)]
struct Acc {
    a1: u128,
    sj: Vec<u128>,
}

fn add_ck(a: &mut u128, b: u128) {
    *a = a.checked_add(b).expect("u128 overflow");
}

fn eval_row(pl: &Plan, x: &Mask, w: u128, out: &mut HashMap<i64, Acc>) {
    let m = pl.m;
    // class counts mod each needed L
    let mut nl: Vec<Vec<u64>> = pl.ls.iter().map(|&l| vec![0u64; l]).collect();
    let mut nm = vec![0u64; m];
    for (wi, &word) in x.iter().enumerate() {
        let mut b = word;
        while b != 0 {
            let r = wi * 64 + b.trailing_zeros() as usize;
            b &= b - 1;
            for (k, &l) in pl.ls.iter().enumerate() {
                nl[k][r % l] += 1;
            }
            nm[r % m] += 1;
        }
    }
    // T[ci][u*M+v]
    let ndc = pl.divsc.len();
    let mm = m * m;
    let mut t = vec![0u64; ndc * mm];
    for ci in 0..ndc {
        let (li, ref pairs) = pl.tl[ci];
        let n = &nl[li];
        for (u, v, xs) in pairs {
            let mut s = 0u64;
            for &(a, b) in xs {
                s += n[a] * n[b];
            }
            t[ci * mm + u * m + v] = s;
            t[ci * mm + v * m + u] = s;
        }
    }
    // R[gi][uv] = sum_ci B[g(ci,gi)] T[ci][uv]
    let mut r = vec![0.0f64; pl.ng * mm];
    for gi in 0..pl.ng {
        for ci in 0..ndc {
            let b = pl.bf[pl.gidx[ci][gi]];
            for k in 0..mm {
                r[gi * mm + k] += b * t[ci * mm + k] as f64;
            }
        }
    }
    // per pattern: s, Q, j; group C_j
    let mut cj: HashMap<i64, (u128, Vec<u128>)> = HashMap::new();
    for p in 0..pl.np {
        let f = &pl.pf[p];
        let mut s = 0u64;
        for u in 0..m {
            s += nm[u] * f[u];
        }
        if s == 0 {
            continue;
        }
        let pw = &pl.pw[p];
        let mut q = 0.0f64;
        for k in 0..pl.ng * mm {
            q += pw[k] as f64 * r[k];
        }
        let j = (1.0 + pl.capk * (q / s as f64 + pl.ptheta)).floor() as i64;
        let mult = pl.pmult[p];
        let e = cj.entry(j).or_insert_with(|| (0, vec![0u128; pl.ng * mm]));
        e.0 += mult * s as u128;
        // u128: with three q=7 primes (l_E*113*397*683) mult*W passes 2^64
        for (sum, &weight) in e.1.iter_mut().zip(pw) {
            *sum = sum
                .checked_add(mult.checked_mul(weight as u128).expect("mult*W"))
                .expect("C_j");
        }
    }
    for (j, (a1, c)) in cj {
        let acc = out.entry(j).or_insert_with(|| Acc {
            a1: 0,
            sj: vec![0; pl.ndiv],
        });
        add_ck(&mut acc.a1, w.checked_mul(a1).expect("w*a1"));
        for ci in 0..ndc {
            for gi in 0..pl.ng {
                let mut s: u128 = 0;
                for k in 0..mm {
                    s = s
                        .checked_add(
                            c[gi * mm + k]
                                .checked_mul(t[ci * mm + k] as u128)
                                .expect("C*T"),
                        )
                        .expect("S");
                }
                add_ck(&mut acc.sj[pl.gidx[ci][gi]], w.checked_mul(s).expect("w*S"));
            }
        }
    }
}

fn orbit(pl: &Plan, rep: u128, cnt: u128) -> (HashMap<i64, Acc>, u128, u64) {
    // lift the base mask to Z/Pc
    let mut x = [0u64; WORDS];
    for r in 0..pl.pc {
        if (rep >> (r % pl.p0)) & 1 == 1 {
            x[r / 64] |= 1 << (r % 64);
        }
    }
    let mut rows: HashMap<Mask, u128> = HashMap::new();
    fn rec(pl: &Plan, i: usize, x: Mask, w: u128, rows: &mut HashMap<Mask, u128>) {
        if i == pl.core.len() {
            *rows.entry(x).or_insert(0) += w;
            return;
        }
        let (p, o) = pl.core[i];
        rec(pl, i + 1, x, w * (p - o) as u128, rows);
        for cm in &pl.core_cls[i] {
            let mut y = x;
            for k in 0..WORDS {
                y[k] &= !cm[k];
            }
            rec(pl, i + 1, y, w, rows);
        }
    }
    rec(pl, 0, x, 1, &mut rows);
    let tw: u128 = rows.values().sum();
    let mut out = HashMap::new();
    let nrows = rows.len() as u64;
    for (mask, w) in rows {
        if mask.iter().all(|&b| b == 0) {
            continue;
        }
        eval_row(pl, &mask, w * cnt, &mut out);
    }
    (out, tw * cnt, nrows)
}

pub fn run(inp: &EnumIn) -> EnumOut {
    run_on(inp, None)
}

/// Pass the list from `base_orbits` for the same input to skip building the pattern table in each pool job.
pub fn run_on(inp: &EnumIn, items: Option<&[(u128, u128)]>) -> EnumOut {
    for &(p, o) in inp.base.iter().chain(inp.core.iter()) {
        assert_eq!(ordb(inp.b, p), o, "order of b mod {p}");
    }
    for (q, ps) in &inp.ind {
        for &(p, o) in ps {
            assert_eq!(ordb(inp.b, p), o, "order of b mod {p}");
            assert!(o % q == 0 && (o / q) % q != 0);
        }
    }
    let p0 = inp.base.iter().fold(1, |a, &(_, o)| lcm(a, o)) as usize;
    let pc = inp.core.iter().fold(p0 as u64, |a, &(_, o)| lcm(a, o)) as usize;
    assert!(p0 <= 128 && pc <= 64 * WORDS);
    let m = inp
        .ind
        .iter()
        .flat_map(|(q, ps)| ps.iter().map(move |&(_, o)| o / q))
        .fold(1, lcm) as usize;
    assert_eq!(pc % m, 0);
    let per = inp.ind.keys().fold(pc as u64, |a, &q| {
        assert!(!(pc as u64).is_multiple_of(q), "IND prime divides Pc");
        a * q
    });
    let divs = &inp.divs;
    assert_eq!(
        *divs,
        (1..=per).filter(|g| per % g == 0).collect::<Vec<_>>(),
        "divs must be the divisors of PER"
    );
    let didx: HashMap<u64, usize> = divs.iter().enumerate().map(|(i, &g)| (g, i)).collect();
    let divsc: Vec<u64> = (1..=pc as u64)
        .filter(|g| (pc as u64).is_multiple_of(*g))
        .collect();
    let qs: Vec<u64> = inp.ind.keys().cloned().collect();
    let ng = 1usize << qs.len();
    let gidx: Vec<Vec<usize>> = divsc
        .iter()
        .map(|&gc| {
            (0..ng)
                .map(|gi| {
                    let g =
                        qs.iter()
                            .enumerate()
                            .fold(gc, |a, (k, &q)| if gi >> k & 1 == 1 { a * q } else { a });
                    didx[&g]
                })
                .collect()
        })
        .collect();
    // T plans
    let mut ls: Vec<usize> = Vec::new();
    let mut tl = Vec::new();
    for &gc in &divsc {
        let gc = gc as usize;
        let l = lcm(gc as u64, m as u64) as usize;
        let li = match ls.iter().position(|&z| z == l) {
            Some(i) => i,
            None => {
                ls.push(l);
                ls.len() - 1
            }
        };
        // idx[u][c] = x mod L with x = c (gc), x = u (M)
        let mut idx = vec![vec![usize::MAX; gc]; m];
        for xx in 0..l {
            idx[xx % m][xx % gc] = xx;
        }
        let mut pairs = Vec::new();
        for u in 0..m {
            for v in u..m {
                let xs: Vec<(usize, usize)> = (0..gc)
                    .filter(|&c| idx[u][c] != usize::MAX && idx[v][c] != usize::MAX)
                    .map(|c| (idx[u][c], idx[v][c]))
                    .collect();
                pairs.push((u, v, xs));
            }
        }
        tl.push((li, pairs));
    }
    // independent patterns, combined
    let comps: Vec<Vec<IndPat>> = inp
        .ind
        .iter()
        .map(|(&q, ps)| ind_patterns(q, ps, m))
        .collect();
    let mm = m * m;
    let mut pmult = vec![1u128];
    let mut pf = vec![vec![1u64; m]];
    let mut pw = vec![vec![1u64; ng * mm]];
    for (k, comp) in comps.iter().enumerate() {
        let (mut nm_, mut nf, mut nw) = (Vec::new(), Vec::new(), Vec::new());
        for i in 0..pmult.len() {
            for c in comp {
                nm_.push(pmult[i] * c.mult);
                nf.push((0..m).map(|u| pf[i][u] * c.f[u]).collect::<Vec<u64>>());
                let mut w = pw[i].clone();
                for gi in 0..ng {
                    for u in 0..m {
                        for v in 0..m {
                            let z = if gi >> k & 1 == 1 {
                                c.wq[u * m + v]
                            } else {
                                c.f[u] * c.f[v]
                            };
                            w[gi * mm + u * m + v] *= z;
                        }
                    }
                }
                nw.push(w);
            }
        }
        pmult = nm_;
        pf = nf;
        pw = nw;
    }
    let indprod: u128 = inp
        .ind
        .values()
        .flatten()
        .map(|&(p, _)| p as u128)
        .product();
    assert_eq!(pmult.iter().sum::<u128>(), indprod);
    let core_cls: Vec<Vec<Mask>> = inp
        .core
        .iter()
        .map(|&(_, o)| {
            (0..o as usize)
                .map(|i| class_mask(pc, o as usize, i))
                .collect()
        })
        .collect();
    let _ = mask_full;
    let pl = Plan {
        per,
        pc,
        p0,
        m,
        ndiv: divs.len(),
        divsc,
        ng,
        gidx,
        ls,
        tl,
        np: pmult.len(),
        pmult,
        pf,
        pw,
        bf: inp.bf.clone(),
        capk: inp.capk,
        ptheta: inp.ptheta,
        core: inp.core.clone(),
        core_cls,
    };
    let items_own;
    let items: &[(u128, u128)] = match items {
        Some(x) => x,
        None => {
            items_own = base_orbits(inp);
            &items_own
        }
    };
    let n_orbits = items.len();
    let (i0, i1) = inp.orbit_range.unwrap_or((0, n_orbits));
    let res = items[i0..i1.min(n_orbits)]
        .par_iter()
        .map(|&(rep, cnt)| orbit(&pl, rep, cnt))
        .fold(
            || (HashMap::<i64, Acc>::new(), 0u128, 0u64),
            |mut a, (o, tw, nr)| {
                for (j, x) in o {
                    let e = a.0.entry(j).or_insert_with(|| Acc {
                        a1: 0,
                        sj: vec![0; pl.ndiv],
                    });
                    add_ck(&mut e.a1, x.a1);
                    for k in 0..pl.ndiv {
                        add_ck(&mut e.sj[k], x.sj[k]);
                    }
                }
                a.1 += tw;
                a.2 += nr;
                a
            },
        )
        .reduce(
            || (HashMap::new(), 0, 0),
            |mut a, b| {
                for (j, x) in b.0 {
                    let e = a.0.entry(j).or_insert_with(|| Acc {
                        a1: 0,
                        sj: vec![0; pl.ndiv],
                    });
                    add_ck(&mut e.a1, x.a1);
                    for k in 0..pl.ndiv {
                        add_ck(&mut e.sj[k], x.sj[k]);
                    }
                }
                (a.0, a.1 + b.1, a.2 + b.2)
            },
        );
    let a1 = res.0.iter().map(|(&j, x)| (j, x.a1.to_string())).collect();
    let sj = res
        .0
        .iter()
        .map(|(&j, x)| (j, x.sj.iter().map(|v| v.to_string()).collect()))
        .collect();
    EnumOut {
        per: pl.per,
        pc: pl.pc as u64,
        p0: pl.p0 as u64,
        m: pl.m as u64,
        n_orbits,
        n_patterns: pl.np,
        rows: res.2,
        totw: res.1.to_string(),
        a1,
        sj,
    }
}

/// BASE patterns on Z/P0 and their rotation orbits: (canonical mask, number of classes), sorted by mask.
pub fn base_orbits(inp: &EnumIn) -> Vec<(u128, u128)> {
    let p0 = inp.base.iter().fold(1, |a, &(_, o)| lcm(a, o)) as usize;
    assert!(p0 <= 128);
    let full0: u128 = if p0 == 128 {
        u128::MAX
    } else {
        (1u128 << p0) - 1
    };
    let mut pat: HashMap<u128, u128> = HashMap::new();
    pat.insert(0, 1);
    for &(p, o) in &inp.base {
        let mut opts: HashMap<u128, u128> = HashMap::new();
        let mut pw2 = HashMap::new();
        let mut x = 1u64;
        for r in 0..o {
            pw2.insert(x, r);
            x = x * inp.b % p;
        }
        for k in 0..p {
            let mut msk = 0u128;
            if let Some(&r0) = pw2.get(&k) {
                let mut r = r0 as usize;
                while r < p0 {
                    msk |= 1 << r;
                    r += o as usize;
                }
            }
            *opts.entry(msk).or_insert(0) += 1;
        }
        let mut new = HashMap::new();
        for (&ex, &c) in &pat {
            for (&mk, &d) in &opts {
                *new.entry(ex | mk).or_insert(0) += c * d;
            }
        }
        pat = new;
    }
    let ell0: u128 = inp.base.iter().map(|&(p, _)| p as u128).product();
    assert_eq!(pat.values().sum::<u128>(), ell0);
    let canon = |mk: u128| {
        let mut best = mk;
        let mut x = mk;
        for _ in 1..p0 {
            x = ((x << 1) | (x >> (p0 - 1))) & full0;
            if x < best {
                best = x;
            }
        }
        best
    };
    let mut orb: BTreeMap<u128, u128> = BTreeMap::new();
    for (&ex, &c) in &pat {
        let mk = full0 & !ex;
        if mk != 0 {
            *orb.entry(canon(mk)).or_insert(0) += c;
        }
    }
    orb.into_iter().collect()
}

/// The orbit list as bytes: 32 per orbit, mask then count, little-endian u128.
pub fn orbits_to_bytes(v: &[(u128, u128)]) -> Vec<u8> {
    v.iter()
        .flat_map(|&(a, b)| a.to_le_bytes().into_iter().chain(b.to_le_bytes()))
        .collect()
}

pub fn orbits_from_bytes(b: &[u8]) -> Vec<(u128, u128)> {
    let (orbits, rest) = b.as_chunks::<32>();
    assert!(rest.is_empty(), "orbit file length");
    orbits
        .iter()
        .map(|c| {
            (
                u128::from_le_bytes(c[..16].try_into().unwrap()),
                u128::from_le_bytes(c[16..].try_into().unwrap()),
            )
        })
        .collect()
}

/// One class k mod l at a time (the definition), for the known-answer check of every binary: A1[j] and SJ[j][g].
pub fn brute(inp: &EnumIn) -> (BTreeMap<i64, u128>, BTreeMap<i64, Vec<u128>>) {
    let ps: Vec<(u64, u64)> = inp
        .base
        .iter()
        .chain(inp.core.iter())
        .cloned()
        .chain(inp.ind.values().flatten().cloned())
        .collect();
    let per = ps.iter().fold(1, |a, &(_, o)| lcm(a, o));
    let ell: u64 = ps.iter().map(|&(p, _)| p).product();
    let (mut a1, mut sj) = (BTreeMap::new(), BTreeMap::new());
    for k in 0..ell {
        let u: Vec<u64> = (0..per)
            .filter(|&r| {
                ps.iter().all(|&(p, o)| {
                    let mut x = 1u64;
                    for _ in 0..(r % o) {
                        x = x * inp.b % p;
                    }
                    !(k + p - x).is_multiple_of(p)
                })
            })
            .collect();
        let s = u.len() as u64;
        if s == 0 {
            continue;
        }
        let sg: Vec<u128> = inp
            .divs
            .iter()
            .map(|&g| {
                let mut c = vec![0u128; g as usize];
                for &r in &u {
                    c[(r % g) as usize] += 1;
                }
                c.iter().map(|x| x * x).sum()
            })
            .collect();
        let q: f64 = inp.bf.iter().zip(&sg).map(|(b, &x)| b * x as f64).sum();
        let j = (1.0 + inp.capk * (q / s as f64 + inp.ptheta)).floor() as i64;
        *a1.entry(j).or_insert(0u128) += s as u128;
        let v = sj.entry(j).or_insert_with(|| vec![0u128; inp.divs.len()]);
        for (i, x) in sg.iter().enumerate() {
            v[i] += x;
        }
    }
    (a1, sj)
}

/// Known answer for the pool: enumerator == brute force on l = 3*5*7*13*23 (P = 132, 31,395 classes) and on
/// l = 3*5*29*17 (a component with M = 4). Returns a one-line report, or Err on the first difference.
pub fn self_check() -> Result<String, String> {
    let cases: Vec<EnumIn> = vec![
        serde_json::from_str(r#"{"base":[[3,2],[7,3]],"core":[[5,4],[13,12]],"ind":{"11":[[23,11]]},"divs":[1,2,3,4,6,11,12,22,33,44,66,132],
            "bf":[1.0,0.5,0.3333,0.25,0.2,0.1667,0.1429,0.125,0.1111,0.1,0.0909,0.0833],"capk":0.3,"ptheta":0.2}"#).unwrap(),
        serde_json::from_str(r#"{"base":[[3,2],[5,4]],"core":[[17,8]],"ind":{"7":[[29,28]]},"divs":[1,2,4,7,8,14,28,56],
            "bf":[1.0,0.5,0.3333,0.25,0.2,0.1667,0.1429,0.125],"capk":0.7,"ptheta":0.2}"#).unwrap(),
        // base b != 2 (p + b^k): orders of 3 and of 5
        serde_json::from_str(r#"{"b":3,"base":[[13,3],[5,4]],"core":[[7,6]],"ind":{"11":[[23,11]]},"divs":[1,2,3,4,6,11,12,22,33,44,66,132],
            "bf":[1.0,0.5,0.3333,0.25,0.2,0.1667,0.1429,0.125,0.1111,0.1,0.0909,0.0833],"capk":0.3,"ptheta":0.2}"#).unwrap(),
        serde_json::from_str(r#"{"b":5,"base":[[3,2],[31,3]],"core":[[13,4]],"ind":{"7":[[29,14]]},"divs":[1,2,3,4,6,7,12,14,21,28,42,84],
            "bf":[1.0,0.5,0.3333,0.25,0.2,0.1667,0.1429,0.125,0.1111,0.1,0.0909,0.0833],"capk":0.5,"ptheta":0.2}"#).unwrap(),
        // primes dividing b - 1 (order 1) inside l: b = 7 (3), b = 10 (3), b = 6 (5)
        serde_json::from_str(r#"{"b":7,"base":[[3,1],[5,4]],"core":[[19,3]],"ind":{},"divs":[1,2,3,4,6,12],
            "bf":[1.0,0.5,0.3333,0.25,0.1667,0.0833],"capk":0.5,"ptheta":0.2}"#).unwrap(),
        serde_json::from_str(r#"{"b":10,"base":[[3,1],[7,6]],"core":[[11,2]],"ind":{},"divs":[1,2,3,6],
            "bf":[1.0,0.5,0.3333,0.1667],"capk":0.5,"ptheta":0.2}"#).unwrap(),
        serde_json::from_str(r#"{"b":6,"base":[[5,1],[7,2]],"core":[[43,3]],"ind":{},"divs":[1,2,3,6],
            "bf":[1.0,0.5,0.3333,0.1667],"capk":0.5,"ptheta":0.2}"#).unwrap(),
    ];
    let mut groups = 0;
    for (i, c) in cases.iter().enumerate() {
        let e = run(c);
        let (a1, sj) = brute(c);
        let ea1: BTreeMap<i64, u128> = e.a1.iter().map(|(&j, x)| (j, x.parse().unwrap())).collect();
        let esj: BTreeMap<i64, Vec<u128>> =
            e.sj.iter()
                .map(|(&j, v)| (j, v.iter().map(|x| x.parse().unwrap()).collect()))
                .collect();
        if ea1 != a1 || esj != sj {
            return Err(format!("case {i}: enumerator differs from brute force"));
        }
        groups += a1.len();
    }
    Ok(format!("romlow check: {} moduli (bases 2, 3, 5, 6, 7, 10), {groups} Pintz groups, enumerator == brute force", cases.len()))
}

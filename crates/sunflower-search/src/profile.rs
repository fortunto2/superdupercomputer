//! Profile (labelled) families: a set is (c, Lu, Lv) with c a core mask and Lu, Lv classes of
//! pendant traces. Generalises the argument of Fultz's note: each class is a family of traces on
//! the pendant's coordinates, and a triple of profiles is bad iff some choice of traces makes the
//! expanded triple a nonconstant equal-intersection triple. Pendants are disjoint coordinate
//! blocks, so this factorises: the core pattern must be admissible on every core bit, and each
//! pendant's class triple must admit an equal-intersection trace triple (`rel` != NONE), with at
//! least one part nonconstant.

use sunflower::valid;

pub const NONE: u8 = 0;
/// only constant trace triples (t, t, t) have equal intersections
pub const CONST: u8 = 1;
/// some nonconstant trace triple has equal intersections
pub const NONCONST: u8 = 2;

/// Classes of pendant traces and their triple relation.
pub struct Pendant {
    pub classes: Vec<Vec<u32>>,
    /// rel[i][j][k] for ordered class triples
    pub rel: Vec<Vec<Vec<u8>>>,
}

impl Pendant {
    pub fn new(classes: Vec<Vec<u32>>) -> Self {
        let n = classes.len();
        let mut rel = vec![vec![vec![NONE; n]; n]; n];
        for i in 0..n {
            for j in 0..n {
                for k in 0..n {
                    let mut r = NONE;
                    'outer: for &a in &classes[i] {
                        for &b in &classes[j] {
                            for &c in &classes[k] {
                                if (a & b) == (a & c) && (a & b) == (b & c) {
                                    if a == b && b == c {
                                        r = r.max(CONST);
                                    } else {
                                        r = NONCONST;
                                        break 'outer;
                                    }
                                }
                            }
                        }
                    }
                    rel[i][j][k] = r;
                }
            }
        }
        Pendant { classes, rel }
    }

    pub fn size(&self, l: usize) -> u64 {
        self.classes[l].len() as u64
    }
}

/// The four classes of the 49a block: {0}, P_0, P_1, {full} on 10 points.
pub fn h_pendant() -> Pendant {
    Pendant::new(vec![
        vec![0],
        sunflower::data::pendant(0),
        sunflower::data::pendant(1),
        vec![1023],
    ])
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Profile {
    pub c: u32,
    pub u: u8,
    pub v: u8,
}

/// Is the ordered profile triple bad (yields a nonconstant equal-intersection triple)?
#[inline]
pub fn bad(p: &Pendant, core_bits: u32, a: Profile, b: Profile, c: Profile) -> bool {
    for bit in 0..core_bits {
        let pat = (((a.c >> bit) & 1) << 2) | (((b.c >> bit) & 1) << 1) | ((c.c >> bit) & 1);
        if !valid(pat as u8) {
            return false;
        }
    }
    let ru = p.rel[a.u as usize][b.u as usize][c.u as usize];
    let rv = p.rel[a.v as usize][b.v as usize][c.v as usize];
    if ru == NONE || rv == NONE {
        return false;
    }
    !(a.c == b.c && b.c == c.c && ru == CONST && rv == CONST)
}

/// Port counts of the expansion (ports = core bits 0, 1).
pub fn ports(p: &Pendant, fam: &[Profile]) -> [[u64; 2]; 2] {
    let mut n = [[0u64; 2]; 2];
    for q in fam {
        n[(q.c & 1) as usize][((q.c >> 1) & 1) as usize] +=
            p.size(q.u as usize) * p.size(q.v as usize);
    }
    n
}

/// Expand to 26-bit masks c | u << core_bits | v << (core_bits + pendant_bits).
pub fn expand(p: &Pendant, fam: &[Profile], core_bits: u32, pendant_bits: u32) -> Vec<u32> {
    let mut out = Vec::new();
    for q in fam {
        for &u in &p.classes[q.u as usize] {
            for &v in &p.classes[q.v as usize] {
                out.push(q.c | (u << core_bits) | (v << (core_bits + pendant_bits)));
            }
        }
    }
    out
}

/// Can `x` join the (valid) family `fam`? Checks every ordered triple containing x.
pub fn fits(p: &Pendant, core_bits: u32, fam: &[Profile], x: Profile) -> bool {
    if bad(p, core_bits, x, x, x) {
        return false;
    }
    for &q in fam {
        if bad(p, core_bits, x, x, q) || bad(p, core_bits, x, q, x) || bad(p, core_bits, q, x, x) {
            return false;
        }
    }
    for (i, &q) in fam.iter().enumerate() {
        for &r in &fam[i..] {
            if bad(p, core_bits, x, q, r)
                || bad(p, core_bits, x, r, q)
                || bad(p, core_bits, q, x, r)
            {
                return false;
            }
        }
    }
    true
}

/// Fultz's block as profiles: Du's X/E1/E2 lists plus ten (full, empty) profiles.
pub fn fultz_profiles() -> Vec<Profile> {
    use sunflower::data::*;
    let mut f = Vec::new();
    for &x in &X {
        f.push(Profile {
            c: x >> 2,
            u: 1 + (x & 1) as u8,
            v: 1 + ((x >> 1) & 1) as u8,
        });
    }
    for &x in &E1 {
        f.push(Profile {
            c: x >> 2,
            u: 0,
            v: 1 + ((x >> 1) & 1) as u8,
        });
    }
    for &x in &E2 {
        f.push(Profile {
            c: x >> 2,
            u: 1 + (x & 1) as u8,
            v: 0,
        });
    }
    for &c in &FULTZ_U_FULL {
        f.push(Profile { c, u: 3, v: 0 });
    }
    for &c in &FULTZ_V_FULL {
        f.push(Profile { c, u: 0, v: 3 });
    }
    f
}

/// Bad triples (x, q, r) with q, r in fam (indices; q == r allowed), and (x, x, q).
fn conflicts(p: &Pendant, core_bits: u32, fam: &[Profile], x: Profile) -> Vec<(usize, usize)> {
    let mut out = Vec::new();
    for (i, &q) in fam.iter().enumerate() {
        if bad(p, core_bits, x, x, q) {
            out.push((i, i));
        }
        for (j, &r) in fam.iter().enumerate().skip(i) {
            if bad(p, core_bits, x, q, r) {
                out.push((i, j));
            }
        }
    }
    out
}

pub struct Search<'a> {
    pub p: &'a Pendant,
    pub core_bits: u32,
    pub fam: Vec<Profile>,
    rng: u64,
}

impl<'a> Search<'a> {
    pub fn new(p: &'a Pendant, core_bits: u32, fam: Vec<Profile>, seed: u64) -> Self {
        Search {
            p,
            core_bits,
            fam,
            rng: seed | 1,
        }
    }

    fn rnd(&mut self) -> u64 {
        self.rng ^= self.rng << 13;
        self.rng ^= self.rng >> 7;
        self.rng ^= self.rng << 17;
        self.rng
    }

    pub fn rho(&self, fam: &[Profile]) -> f64 {
        crate::rho_f64(ports(self.p, fam))
    }

    fn all_profiles(&self) -> Vec<Profile> {
        let nl = self.p.classes.len() as u8;
        let mut v = Vec::new();
        for c in 0..(1u32 << self.core_bits) {
            for u in 0..nl {
                for w in 0..nl {
                    v.push(Profile { c, u, v: w });
                }
            }
        }
        v
    }

    /// Add every profile that fits, in random order (heaviest first with prob 1/2).
    fn fill(&mut self, fam: &mut Vec<Profile>) {
        let mut all = self.all_profiles();
        for i in (1..all.len()).rev() {
            let j = (self.rnd() % (i as u64 + 1)) as usize;
            all.swap(i, j);
        }
        if self.rnd().is_multiple_of(2) {
            let p = self.p;
            all.sort_by_key(|q| std::cmp::Reverse(p.size(q.u as usize) * p.size(q.v as usize)));
        }
        for x in all {
            if !fam.contains(&x) && fits(self.p, self.core_bits, fam, x) {
                fam.push(x);
            }
        }
    }

    /// Simulated annealing: force x in, drop a hitting set of its conflicts (greedy), refill.
    pub fn anneal(&mut self, iters: u64, t0: f64, t1: f64, log_every: u64) -> (f64, Vec<Profile>) {
        let mut cur = self.fam.clone();
        self.fill(&mut cur);
        let mut cur_r = self.rho(&cur);
        let mut best = (cur_r, cur.clone());
        let all = self.all_profiles();
        for it in 0..iters {
            let t = t0 * (t1 / t0).powf(it as f64 / iters as f64);
            let x = all[(self.rnd() % all.len() as u64) as usize];
            if cur.contains(&x) || bad(self.p, self.core_bits, x, x, x) {
                continue;
            }
            let mut cand = cur.clone();
            loop {
                let cf = conflicts(self.p, self.core_bits, &cand, x);
                if cf.is_empty() {
                    break;
                }
                // drop the member in most conflicts, lighter first on ties
                let mut cnt = vec![0usize; cand.len()];
                for &(i, j) in &cf {
                    cnt[i] += 1;
                    if j != i {
                        cnt[j] += 1;
                    }
                }
                let p = self.p;
                let k = (0..cand.len())
                    .max_by_key(|&i| {
                        (
                            cnt[i],
                            std::cmp::Reverse(
                                p.size(cand[i].u as usize) * p.size(cand[i].v as usize),
                            ),
                        )
                    })
                    .unwrap();
                cand.swap_remove(k);
            }
            cand.push(x);
            self.fill(&mut cand);
            let r = self.rho(&cand);
            if r >= cur_r || (self.rnd() as f64 / u64::MAX as f64) < ((r - cur_r) / t).exp() {
                cur = cand;
                cur_r = r;
                if r > best.0 + 1e-9 {
                    best = (r, cur.clone());
                }
            }
            if log_every > 0 && it % log_every == 0 {
                eprintln!(
                    "it {it} T {t:.3} cur {:.6} best {:.6} rate {:.12} |F| {}",
                    cur_r,
                    best.0,
                    best.0.powf(1.0 / 24.0),
                    cur.len()
                );
            }
        }
        (best.0, best.1)
    }
}

/// Exact best extension: max rho over valid families fixed ∪ S, S ⊆ cands (branch and bound;
/// rho is monotone in the counts, so rho(all remaining added) bounds a branch).
pub fn best_extension(
    p: &Pendant,
    core_bits: u32,
    fixed: &[Profile],
    cands: &[Profile],
) -> (f64, Vec<Profile>) {
    let mut cs: Vec<Profile> = cands
        .iter()
        .copied()
        .filter(|&x| fits(p, core_bits, fixed, x))
        .collect();
    cs.sort_by_key(|q| std::cmp::Reverse(p.size(q.u as usize) * p.size(q.v as usize)));
    let base = ports(p, fixed);
    let mut cur: Vec<Profile> = fixed.to_vec();
    let mut best = (crate::rho_f64(base), Vec::new());
    let mut chosen = Vec::new();
    bb(p, core_bits, &cs, 0, &mut cur, &mut chosen, &mut best);
    best
}

fn add_ports(p: &Pendant, mut n: [[u64; 2]; 2], qs: &[Profile]) -> [[u64; 2]; 2] {
    for q in qs {
        n[(q.c & 1) as usize][((q.c >> 1) & 1) as usize] +=
            p.size(q.u as usize) * p.size(q.v as usize);
    }
    n
}

fn bb(
    p: &Pendant,
    cb: u32,
    cs: &[Profile],
    i: usize,
    cur: &mut Vec<Profile>,
    chosen: &mut Vec<Profile>,
    best: &mut (f64, Vec<Profile>),
) {
    let n = ports(p, cur);
    let r = crate::rho_f64(n);
    if r > best.0 + 1e-9 {
        *best = (r, chosen.clone());
    }
    if i == cs.len() {
        return;
    }
    // bound: add every remaining candidate that still fits now
    let rest: Vec<Profile> = cs[i..]
        .iter()
        .copied()
        .filter(|&x| fits(p, cb, cur, x))
        .collect();
    if crate::rho_f64(add_ports(p, n, &rest)) <= best.0 + 1e-9 {
        return;
    }
    let x = cs[i];
    if fits(p, cb, cur, x) {
        cur.push(x);
        chosen.push(x);
        bb(p, cb, cs, i + 1, cur, chosen, best);
        chosen.pop();
        cur.pop();
    }
    bb(p, cb, cs, i + 1, cur, chosen, best);
}

/// Large-neighbourhood pass: for every k-subset of cores (k <= 3 exhaustive), drop the family's
/// profiles on those cores and refill them optimally. Returns improvements found (rho, family).
pub fn lns_cores(
    p: &Pendant,
    core_bits: u32,
    fam: &[Profile],
    k: usize,
) -> Vec<(f64, Vec<Profile>)> {
    use rayon::prelude::*;
    let nc = 1u32 << core_bits;
    let nl = p.classes.len() as u8;
    let r0 = crate::rho_f64(ports(p, fam));
    let mut subsets: Vec<Vec<u32>> = vec![vec![]];
    for _ in 0..k {
        subsets = subsets
            .into_iter()
            .flat_map(|s| {
                let start = s.last().map(|&c| c + 1).unwrap_or(0);
                (start..nc).map(move |c| {
                    let mut t = s.clone();
                    t.push(c);
                    t
                })
            })
            .collect();
    }
    subsets
        .par_iter()
        .filter_map(|cores| {
            let fixed: Vec<Profile> = fam
                .iter()
                .copied()
                .filter(|q| !cores.contains(&q.c))
                .collect();
            let mut cands = Vec::new();
            for &c in cores {
                for u in 0..nl {
                    for v in 0..nl {
                        cands.push(Profile { c, u, v });
                    }
                }
            }
            let (r, add) = best_extension(p, core_bits, &fixed, &cands);
            (r > r0 + 1e-6).then(|| {
                let mut f = fixed;
                f.extend(add);
                (r, f)
            })
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fultz_profiles_expand_to_fultz_block_and_pass() {
        let p = h_pendant();
        let fam = fultz_profiles();
        assert_eq!(fam.len(), 49);
        let mut a = expand(&p, &fam, 6, 10);
        let mut b = sunflower::data::fultz_block();
        a.sort_unstable();
        b.sort_unstable();
        assert_eq!(a, b);
        assert_eq!(ports(&p, &fam), [[16010, 26421], [26421, 36634]]);
        for i in 0..fam.len() {
            let rest: Vec<Profile> = fam[..i].to_vec();
            assert!(fits(&p, 6, &rest, fam[i]), "profile {i}");
        }
    }

    #[test]
    fn profile_check_agrees_with_raw_check() {
        // random small profile families: profile verdict == raw trie verdict on the expansion
        let p = h_pendant();
        let mut s = 0x2545F4914F6CDD1Du64;
        let mut rnd = || {
            s ^= s << 13;
            s ^= s >> 7;
            s ^= s << 17;
            s
        };
        for _ in 0..40 {
            let k = 2 + (rnd() % 4) as usize;
            let fam: Vec<Profile> = (0..k)
                .map(|_| Profile {
                    c: (rnd() % 64) as u32,
                    u: (rnd() % 4) as u8,
                    v: (rnd() % 4) as u8,
                })
                .collect();
            let mut fam = fam;
            fam.sort();
            fam.dedup();
            let mut ok = true;
            for i in 0..fam.len() {
                if !fits(&p, 6, &fam[..i], fam[i]) {
                    ok = false;
                }
            }
            let masks = expand(&p, &fam, 6, 10);
            let raw = sunflower::check_block(&sunflower::Family::new(masks, 26)).nonconstant == 0;
            assert_eq!(ok, raw, "{fam:?}");
        }
    }
}

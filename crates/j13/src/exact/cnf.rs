//! SMS encoding of a J13 cell. Variable and clause order match the earlier Python
//! implementation byte for byte so resumed searches can check the CNF digest.
//!
//! The n x m incidence matrix is a bipartite graph on n + m SMS vertices, vertex rows first; variables
//! 1..C(n+m, 2) are its edge variables (u < w, lexicographic). Exactly 3 vertices per column, linear (two
//! columns share <= 1 vertex), triple indicators y; tau >= t eager (aux per (t-1)-set and column) or by the
//! patched smsg's propagator (`--tau-lb`), F7 by the propagator (`--f7-free`) or a 2QBF matrix (`--qcir`).
use std::{fmt::Write as _, path::Path};

/// How tau >= t is enforced.
#[derive(Copy, Clone, PartialEq, Eq, Debug)]
pub enum Mode {
    /// (t-1)-set clauses with aux variables in the CNF; F7 by a QCIR co-certificate
    Eager,
    /// tau and F7 by the patched smsg's partial-assignment propagators
    Prop,
}

pub struct Cnf {
    pub top: usize,
    pub clauses: Vec<Vec<i64>>,
}
impl Cnf {
    fn new_var(&mut self) -> i64 {
        self.top += 1;
        self.top as i64
    }
    fn add(&mut self, c: Vec<i64>) {
        self.clauses.push(c);
    }
    pub fn text(&self) -> String {
        let mut s = String::with_capacity(self.clauses.len() * 24);
        writeln!(s, "p cnf {} {}", self.top, self.clauses.len()).unwrap();
        for c in &self.clauses {
            for x in c {
                write!(s, "{x} ").unwrap();
            }
            s.push_str("0\n");
        }
        s
    }
}

/// Every k-subset of 0..n in itertools.combinations order.
pub fn combinations(n: usize, k: usize, mut f: impl FnMut(&[usize])) {
    if k > n {
        return;
    }
    let mut idx: Vec<usize> = (0..k).collect();
    loop {
        f(&idx);
        let mut i = k; // idx[i-1] is the rightmost entry that can still grow
        while i > 0 && idx[i - 1] == i - 1 + n - k {
            i -= 1;
        }
        if i == 0 {
            return;
        }
        idx[i - 1] += 1;
        for j in i..k {
            idx[j] = idx[j - 1] + 1;
        }
    }
}

/// Variable of the bipartite edge (u, w), u < w < N.
fn ev(nn: usize, u: usize, w: usize) -> i64 {
    (u * nn - u * (u + 1) / 2 + (w - u)) as i64
}

/// Build the incidence encoding with lazy F7 checks.
pub fn build(n: usize, m: usize, t: usize, lazy_tau: bool) -> Cnf {
    let nn = n + m;
    let mut cnf = Cnf {
        top: nn * (nn - 1) / 2,
        clauses: Vec::new(),
    };
    let inc = |v: usize, e: usize| ev(nn, v, n + e);
    for u in 0..n {
        for w in u + 1..n {
            cnf.add(vec![-ev(nn, u, w)]);
        }
    }
    for u in n..nn {
        for w in u + 1..nn {
            cnf.add(vec![-ev(nn, u, w)]);
        }
    }
    for e in 0..m {
        let mut c = Vec::new();
        combinations(n, 4, |s| c.push(s.iter().map(|&v| -inc(v, e)).collect()));
        combinations(n, n - 2, |s| c.push(s.iter().map(|&v| inc(v, e)).collect()));
        cnf.clauses.extend(c);
    }
    for e in 0..m {
        for f in e + 1..m {
            for u in 0..n {
                for v in u + 1..n {
                    cnf.add(vec![-inc(u, e), -inc(v, e), -inc(u, f), -inc(v, f)]);
                }
            }
        }
    }
    if !lazy_tau {
        let mut sets = Vec::new();
        combinations(n, t - 1, |s| sets.push(s.to_vec()));
        for tt in sets {
            let mut xs = Vec::with_capacity(m);
            for e in 0..m {
                let x = cnf.new_var();
                xs.push(x);
                for &v in &tt {
                    cnf.add(vec![-x, -inc(v, e)]);
                }
            }
            cnf.add(xs);
        }
    }
    let mut tris = Vec::new();
    combinations(n, 3, |s| tris.push([s[0], s[1], s[2]]));
    for [a, b, c] in tris {
        let y = cnf.new_var();
        for e in 0..m {
            cnf.add(vec![-inc(a, e), -inc(b, e), -inc(c, e), y]);
        }
    }
    cnf
}

/// Max degree dmax (subset clauses, only when dmax < m), min degree dmin.
pub fn add_degree(cnf: &mut Cnf, n: usize, m: usize, dmax: Option<usize>, dmin: Option<usize>) {
    let nn = n + m;
    let inc = |v: usize, e: usize| ev(nn, v, n + e);
    for v in 0..n {
        if let Some(d) = dmax.filter(|&d| d < m) {
            combinations(m, d + 1, |s| {
                cnf.clauses.push(s.iter().map(|&e| -inc(v, e)).collect())
            });
        }
        if let Some(d) = dmin.filter(|&d| d > 0) {
            combinations(m, m - d + 1, |s| {
                cnf.clauses.push(s.iter().map(|&e| inc(v, e)).collect())
            });
        }
    }
}

/// The 5 lines of F7 = AG(2,3) minus the points (0,0), (0,1), on points 0..6.
fn f7_lines() -> Vec<[usize; 3]> {
    let pts: Vec<(i32, i32)> = (0..3).flat_map(|x| (0..3).map(move |y| (x, y))).collect();
    let mut lines: Vec<Vec<(i32, i32)>> = Vec::new();
    for i in 0..9 {
        for j in i + 1..9 {
            let (a, b) = (pts[i], pts[j]);
            let c = ((-a.0 - b.0).rem_euclid(3), (-a.1 - b.1).rem_euclid(3));
            let mut l = vec![a, b, c];
            l.sort();
            if !lines.contains(&l) {
                lines.push(l);
            }
        }
    }
    let keep: Vec<_> = lines
        .into_iter()
        .filter(|l| !l.iter().any(|p| *p == (0, 0) || *p == (0, 1)))
        .collect();
    let mut rest: Vec<(i32, i32)> = keep.iter().flatten().copied().collect();
    rest.sort();
    rest.dedup();
    let idx = |p: &(i32, i32)| rest.iter().position(|q| q == p).unwrap();
    let mut out: Vec<[usize; 3]> = keep
        .iter()
        .map(|l| {
            let mut t = [idx(&l[0]), idx(&l[1]), idx(&l[2])];
            t.sort();
            t
        })
        .collect();
    out.sort();
    assert!(rest.len() == 7 && out.len() == 5);
    out
}

/// QCIR gate list with consecutive ids.
struct Gates {
    next: i64,
    list: Vec<String>,
}
impl Gates {
    fn gate(&mut self, kind: &str, ins: &[i64]) -> i64 {
        self.next += 1;
        let ins: Vec<String> = ins.iter().map(|x| x.to_string()).collect();
        self.list
            .push(format!("{} = {kind}({})", self.next, ins.join(",")));
        self.next
    }
    fn var(&mut self) -> i64 {
        self.next += 1;
        self.next
    }
}

/// QCIR F7 co-certificate for eager tau checks. Every gate
/// the Python writer declares, in its order, unused tau gates included. Index loops mirror the Python.
#[allow(clippy::needless_range_loop)]
pub fn qcir(n: usize, m: usize, t: usize, top: usize) -> String {
    let nn = n + m;
    let inc = |v: usize, e: usize| ev(nn, v, n + e);
    let s: Vec<i64> = (0..n).map(|v| (top + 1 + v) as i64).collect();
    let mut g = Gates {
        next: (top + n) as i64,
        list: Vec::new(),
    };
    for e in 0..m {
        let ors: Vec<i64> = (0..n).map(|v| g.gate("or", &[-inc(v, e), -s[v]])).collect();
        g.gate("and", &ors);
    }
    let mut c: Vec<Option<i64>> = vec![None; t + 1]; // c[j] = "at least j of s_0..s_{i-1}"
    for i in 0..n {
        let mut new = c.clone();
        for j in (1..=(i + 1).min(t)).rev() {
            let take = if j == 1 {
                Some(s[i])
            } else {
                c[j - 1].map(|prev| g.gate("and", &[s[i], prev]))
            };
            let parts: Vec<i64> = [c[j], take].into_iter().flatten().collect();
            new[j] = match parts.len() {
                0 => None,
                1 => Some(parts[0]),
                _ => Some(g.gate("or", &parts)),
            };
        }
        c = new;
    }
    let mut univ: Vec<i64> = s.clone();
    let p: Vec<Vec<i64>> = (0..7).map(|_| (0..n).map(|_| g.var()).collect()).collect();
    univ.extend(p.iter().flatten());
    let mut bad = Vec::new();
    for row in &p {
        let neg: Vec<i64> = row.iter().map(|x| -x).collect();
        bad.push(g.gate("and", &neg));
        for v in 0..n {
            for w in v + 1..n {
                bad.push(g.gate("and", &[row[v], row[w]]));
            }
        }
    }
    for i in 0..7 {
        for j in i + 1..7 {
            for v in 0..n {
                bad.push(g.gate("and", &[p[i][v], p[j][v]]));
            }
        }
    }
    let mut has = vec![vec![0i64; m]; 7];
    for i in 0..7 {
        for e in 0..m {
            let ands: Vec<i64> = (0..n)
                .map(|v| g.gate("and", &[p[i][v], inc(v, e)]))
                .collect();
            has[i][e] = g.gate("or", &ands);
        }
    }
    for ln in f7_lines() {
        let per: Vec<i64> = (0..m)
            .map(|e| g.gate("and", &[has[ln[0]][e], has[ln[1]][e], has[ln[2]][e]]))
            .collect();
        let present = g.gate("or", &per);
        bad.push(-present);
    }
    let out = g.gate("or", &bad);
    let free: Vec<String> = (1..=nn * (nn - 1) / 2).map(|x| x.to_string()).collect();
    let univ: Vec<String> = univ.iter().map(|x| x.to_string()).collect();
    format!(
        "#QCIR-G14\nfree({})\nforall({})\noutput({out})\n{}\n",
        free.join(","),
        univ.join(","),
        g.list.join("\n")
    )
}

/// A prepared smsg call: the CNF (and QCIR) written into a directory, the argument list after the
/// program name, and the file stem.
pub struct Prepared {
    pub args: Vec<String>,
    pub cnf: std::path::PathBuf,
    pub tag: String,
}

/// Encoding modes: Prop (tau and F7 by propagators) and Eager (eager tau + QCIR F7).
pub fn prepare(
    n: usize,
    m: usize,
    t: usize,
    mode: Mode,
    dmax: Option<usize>,
    dmin: Option<usize>,
    dir: &Path,
) -> std::io::Result<Prepared> {
    let mut cnf = build(n, m, t, mode == Mode::Prop);
    add_degree(&mut cnf, n, m, dmax, dmin);
    std::fs::create_dir_all(dir)?;
    let mut tag = format!(
        "{n}_{m}_{t}_{}",
        if mode == Mode::Prop { "prop" } else { "eager" }
    );
    tag += if mode == Mode::Prop { "_pf7" } else { "_lf7" };
    if let Some(d) = dmax.filter(|&d| d > 0) {
        tag += &format!("_D{d}");
    }
    if let Some(d) = dmin.filter(|&d| d > 0) {
        tag += &format!("_d{d}");
    }
    let cnf_path = dir.join(format!("{tag}.cnf"));
    std::fs::write(&cnf_path, cnf.text())?;
    let mut args: Vec<String> = [
        "-v",
        &(n + m).to_string(),
        "--initial-partition",
        &n.to_string(),
        &m.to_string(),
    ]
    .iter()
    .map(|s| s.to_string())
    .collect();
    args.push("--dimacs".into());
    args.push(cnf_path.display().to_string());
    match mode {
        Mode::Prop => {
            for a in [
                "--tau-lb",
                &t.to_string(),
                "--tau-n",
                &n.to_string(),
                "--f7-free",
            ] {
                args.push(a.to_string());
            }
        }
        Mode::Eager => {
            let q = dir.join(format!("{tag}.qcir"));
            std::fs::write(&q, qcir(n, m, t, cnf.top))?;
            args.push("--qcir".into());
            args.push(q.display().to_string());
        }
    }
    Ok(Prepared {
        args,
        cnf: cnf_path,
        tag,
    })
}

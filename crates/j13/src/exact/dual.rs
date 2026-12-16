//! H cells through the dual: geng Q or genbg triples piped into
//! dualgen, then F7 and the exact canonical form here. Cell = every linear F7-free 3-graph H with n vertices
//! (none isolated), m edges, max degree 3, tau >= t. Connectivity is optional.
//! Rows by n1 (degree-1 vertices): n3 = n1 + 3m - 2n, n2 = 3m - n - 2 n3.
use super::{attach::Found, ffi, util, verify, Graph};
use crate::domain::hypergraph::f7_with;
use std::{
    io::{BufRead, BufReader, Read},
    process::{Command, Stdio},
    sync::atomic::{AtomicBool, Ordering},
    time::{Duration, Instant},
};

/// dualgen flags: -o K isomorph rejection with up to K automorphisms per base, -i tau through the new piece,
/// -b look-ahead bound.
pub fn flags(orbits: usize, plain: bool) -> Vec<String> {
    let mut f = Vec::new();
    if orbits > 0 {
        f.push("-o".into());
        f.push(orbits.to_string());
    }
    if !plain {
        f.push("-i".into());
        f.push("-b".into());
    }
    f
}

/// dualgen line -> H as vertex triples (one per node = edge of H); the second value counts vertices.
fn primal(line: &str, m: usize) -> (Graph, usize) {
    let mut inc: Vec<Vec<usize>> = vec![Vec::new(); m];
    let mut v = 0;
    for tok in line.split_whitespace() {
        // "a-b" = a degree-2 vertex, "a.b.c" = a degree-3 vertex
        for x in tok.split(['-', '.']) {
            inc[x.parse::<usize>().unwrap()].push(v);
        }
        v += 1;
    }
    for e in inc.iter_mut() {
        while e.len() < 3 {
            e.push(v); // degree-1 vertices (marks), forced
            v += 1;
        }
    }
    let g = inc
        .into_iter()
        .map(|mut e| {
            e.sort_unstable();
            [e[0], e[1], e[2]]
        })
        .collect();
    (g, v)
}

fn has_f7(h: &Graph) -> bool {
    let masks: Vec<u32> = h
        .iter()
        .map(|e| e.iter().fold(0u32, |a, &v| a | 1 << v))
        .collect();
    (0..masks.len()).any(|k| {
        let others: Vec<u32> = masks
            .iter()
            .enumerate()
            .filter(|(j, _)| *j != k)
            .map(|(_, &x)| x)
            .collect();
        f7_with(&others, masks[k])
    })
}

/// Base enumerator and dualgen command lines for one row (Q base once 2 n3 < n2, else the triple base).
fn pipeline(
    m: usize,
    n2: usize,
    n3: usize,
    t: usize,
    part: Option<&str>,
    fl: &[String],
) -> (Vec<String>, Vec<String>) {
    let s = |x: usize| x.to_string();
    let mut dg = vec!["dualgen".to_string(), s(m), s(n3), s(t)];
    if 2 * n3 >= n2 {
        let mut base = vec![
            "genbg".into(),
            "-q".into(),
            "-d0:3".into(),
            "-D3:3".into(),
            "-Z1".into(),
            s(m),
            s(n3),
        ];
        if let Some(p) = part {
            base.push(format!("{}:{}", 3 * n3, 3 * n3));
            base.push(p.into());
        }
        dg.push("-t".into());
        dg.push(s(n2));
        dg.extend(fl.iter().cloned());
        (base, dg)
    } else {
        let mut base = vec![
            "geng".into(),
            "-q".into(),
            "-D3".into(),
            s(m),
            format!("{n2}:{n2}"),
        ];
        if let Some(p) = part {
            base.push(p.into());
        }
        dg.extend(fl.iter().cloned());
        (base, dg)
    }
}

/// Every row (or the given n1 rows); returns (classes, complete). `log` gets one JSON line per row.
#[allow(clippy::too_many_arguments)]
pub fn gen(
    n: usize,
    m: usize,
    t: usize,
    n1s: &[usize],
    budget: f64,
    part: Option<&str>,
    fl: &[String],
    log: &mut impl FnMut(String),
) -> (Found, bool) {
    let exe = util::exe();
    let (mut found, mut complete) = (Found::new(), true);
    let deadline = Instant::now() + Duration::from_secs_f64(budget.max(0.0));
    let lo = (2 * n).saturating_sub(3 * m);
    let rows: Vec<usize> = if n1s.is_empty() {
        (lo..=n).collect()
    } else {
        n1s.to_vec()
    };
    for n1 in rows {
        let Some(n3) = (n1 + 3 * m).checked_sub(2 * n) else {
            continue;
        };
        let Some(n2) = (3 * m).checked_sub(n + 2 * n3) else {
            continue;
        };
        let left = deadline.saturating_duration_since(Instant::now());
        if left.is_zero() {
            complete = false;
            break;
        }
        let (c0, w0) = (util::cpu(), Instant::now());
        let (base, dg) = pipeline(m, n2, n3, t, part, fl);
        let mut g = Command::new(&exe)
            .args(&base)
            .stdout(Stdio::piped())
            .spawn()
            .expect("run base generator");
        let mut d = Command::new(&exe)
            .args(&dg)
            .stdin(g.stdout.take().unwrap())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .expect("run dualgen");
        let pid = d.id() as i32;
        let done = AtomicBool::new(false);
        let (mut cand, mut f7, mut new) = (0usize, 0usize, Found::new());
        let mut err = String::new();
        std::thread::scope(|s| {
            s.spawn(|| {
                // dualgen prints its stats, marked STOPPED, on SIGTERM
                let t0 = Instant::now();
                while !done.load(Ordering::Relaxed) {
                    if t0.elapsed() >= left.max(Duration::from_secs(1)) {
                        unsafe { libc::kill(pid, libc::SIGTERM) };
                        return;
                    }
                    std::thread::sleep(Duration::from_millis(100));
                }
            });
            for line in BufReader::new(d.stdout.take().unwrap()).lines() {
                let line = line.unwrap();
                cand += 1;
                let (h, nv) = primal(&line, m);
                assert_eq!(nv, n, "dualgen line with {nv} vertices: {line}");
                if has_f7(&h) {
                    f7 += 1;
                    continue;
                }
                new.entry(ffi::canon(n, &h)).or_insert(h);
            }
            d.stderr.take().unwrap().read_to_string(&mut err).unwrap();
            d.wait().unwrap();
            done.store(true, Ordering::Relaxed);
        });
        let _ = g.kill();
        let _ = g.wait();
        let ok = !err.contains("STOPPED");
        let classes = new.len();
        found.extend(new);
        log(format!(
            "{{\"n1\": {n1}, \"n2\": {n2}, \"n3\": {n3}, \"cand\": {cand}, \"f7\": {f7}, \"classes\": {classes}, \"complete\": {ok}, \"cpu_s\": {:.2}, \"wall\": {:.2}, \"dualgen\": {}}}",
            util::cpu() - c0,
            w0.elapsed().as_secs_f64(),
            util::py_str(err.trim())
        ));
        complete &= ok;
    }
    for h in found.values() {
        assert!(
            verify::tau(h) >= t && !has_f7(h),
            "dual output fails the check: {h:?}"
        );
    }
    (found, complete)
}

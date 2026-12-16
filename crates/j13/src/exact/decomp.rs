//! Search methods: `direct` and `h1` with options `bits` (`--tau-bits`) and `d2`
//! (max degree 2 also by H1).
//!
//! h1: v = a vertex of MAXIMUM degree D of G, case split over every feasible D. D < direct_below: smsg on G
//! with --dmax D. Otherwise smsg enumerates every H = G - v at (n-1, m-D, t-1) with max degree D, not
//! necessarily connected (isolated vertices allowed unless G is pendant-free), then every star is attached.
use super::{
    attach::{attach, Found},
    cnf::Mode,
    smsg::Runner,
    util::{cpu, die},
    verify, Graph,
};
use std::time::{Duration, Instant};

/// Proved degree bounds of G and the time budget.
#[derive(Clone, Copy, Debug)]
pub struct Cell {
    pub n: usize,
    pub m: usize,
    pub t: usize,
    pub gdmax: Option<usize>,
    pub gdmin: Option<usize>,
}

pub fn degree_range(c: &Cell) -> (usize, usize) {
    let lo = (3 * c.m).div_ceil(c.n); // some vertex has degree >= the average
    let hi = c.gdmax.unwrap_or(c.m).min(c.m - (c.t - 1)); // tau(H) <= m - D
    (lo, hi)
}

/// Returns the classes found and whether the run is complete; `log` gets decomp's per-D lines.
pub fn run(
    r: &Runner,
    method: &str,
    c: &Cell,
    budget: f64,
    log: &mut impl FnMut(String),
) -> (Found, bool) {
    let mut parts = method.split('+');
    let base = parts.next().unwrap();
    let opts: Vec<&str> = parts.collect();
    let hx: Vec<&str> = if opts.contains(&"bits") {
        vec!["--tau-bits"]
    } else {
        vec![]
    };
    let direct_below = if opts.contains(&"d2") { 2 } else { 3 };
    let deadline = Instant::now() + Duration::from_secs_f64(budget.max(0.0));
    let (n, m, t) = (c.n, c.m, c.t);
    let mut found = Found::new();
    let mut complete = true;
    let keep = |found: &mut Found, sols: &[Graph]| {
        for g in sols {
            if verify::hunt_ok(n, t, g).0 {
                found
                    .entry(super::ffi::canon(n, g))
                    .or_insert_with(|| g.clone());
            }
        }
    };
    if base == "direct" {
        let (sols, ok) = r.sms(
            (n, m, t),
            Mode::Eager,
            c.gdmax,
            c.gdmin,
            true,
            budget,
            "direct",
            &[],
        );
        keep(&mut found, &sols);
        log(format!(
            "direct: {} models, complete={}",
            sols.len(),
            py_bool(ok)
        ));
        return (found, ok);
    }
    if base != "h1" {
        die(&format!("unknown method {base} (j13 ports direct and h1)"));
    }
    let (lo, hi) = degree_range(c);
    for d in lo..=hi {
        let left = deadline
            .saturating_duration_since(Instant::now())
            .as_secs_f64();
        if left <= 0.0 {
            return (found, false);
        }
        let c0 = cpu();
        if d < direct_below {
            let dmin = if 3 * m == d * n { Some(d) } else { c.gdmin }; // max degree D and average D: D-regular
            let (sols, ok) = r.sms(
                (n, m, t),
                Mode::Eager,
                Some(d),
                dmin,
                true,
                left,
                &format!("g{d}"),
                &[],
            );
            keep(&mut found, &sols);
            log(format!(
                "D={d}: G direct, {} models, complete={}, {:.1} cpu s",
                sols.len(),
                py_bool(ok),
                cpu() - c0
            ));
            complete &= ok;
            continue;
        }
        let hdmin = if c.gdmin.unwrap_or(0) >= 2 {
            Some(1)
        } else {
            None
        }; // pendant-free G: no isolated vertex in G - v
        let (hs, ok) = r.sms(
            (n - 1, m - d, t - 1),
            Mode::Prop,
            Some(d),
            hdmin,
            false,
            left,
            &format!("h{d}"),
            &hx,
        );
        let c1 = cpu();
        let (tried, ok2) = attach(&hs, n, t, d, d, &mut found, deadline);
        log(format!(
            "D={d}: H ({},{},{}) dmax {d} {} graphs complete={} {:.1} cpu s; attach {tried} stars {:.1} cpu s; classes {}",
            n - 1,
            m - d,
            t - 1,
            hs.len(),
            py_bool(ok),
            c1 - c0,
            cpu() - c1,
            found.len()
        ));
        complete &= ok && ok2;
    }
    (found, complete)
}

pub fn py_bool(b: bool) -> &'static str {
    if b {
        "True"
    } else {
        "False"
    }
}

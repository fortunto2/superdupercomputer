//! Compare complete sets of canonical classes with the bundled known answers.
//!   k17  (17,13,7) pendant-free, h1+d2+bits: the 10 K17 classes
//!   e18  (18,12,7) all degrees: EMPTY
//!   c19  (19,12,7) max degree 3: 836 classes (our genbg enumeration)
//!   h175 / h187  H cells (16,10,6) and (18,12,7), max degree 3, no isolated vertex, not connected: the sets
//!        in fixtures/exact/, by SMS (`s`) and by the dual (`d`)
use super::{
    attach::Found,
    cnf::Mode,
    decomp::{self, py_bool, Cell},
    dual, ffi,
    smsg::Runner,
    util, Graph,
};
use std::collections::HashSet;

const K17: &str = include_str!("../../fixtures/exact/k17.txt");
const C19: &str = include_str!("../../fixtures/exact/c19.txt");
const H175: &str = include_str!("../../fixtures/exact/h16_10_6.txt");
const H187: &str = include_str!("../../fixtures/exact/h18_12_7.txt");

pub const ITEMS: [&str; 7] = ["k17", "e18", "c19", "h175s", "h175d", "h187s", "h187d"];

fn keys(text: &str, n: usize) -> HashSet<Vec<u64>> {
    text.lines()
        .filter(|l| l.starts_with('['))
        .map(|l| ffi::canon(n, &util::parse_graph(l)))
        .collect()
}

/// One item: (cpu s, classes, complete, known_ok).
fn item(name: &str, budget: f64, r: &Runner) -> (f64, usize, bool, bool) {
    let c0 = util::cpu();
    let quiet = &mut |_: String| {};
    let (known, found, complete): (HashSet<Vec<u64>>, Found, bool) = match name {
        "k17" | "e18" | "c19" => {
            let (c, known) = match name {
                "k17" => (
                    Cell {
                        n: 17,
                        m: 13,
                        t: 7,
                        gdmax: None,
                        gdmin: Some(2),
                    },
                    keys(K17, 17),
                ),
                "e18" => (
                    Cell {
                        n: 18,
                        m: 12,
                        t: 7,
                        gdmax: None,
                        gdmin: None,
                    },
                    HashSet::new(),
                ),
                _ => (
                    Cell {
                        n: 19,
                        m: 12,
                        t: 7,
                        gdmax: Some(3),
                        gdmin: None,
                    },
                    keys(C19, 19),
                ),
            };
            let (f, ok) = decomp::run(r, "h1+d2+bits", &c, budget, quiet);
            (known, f, ok)
        }
        _ => {
            let (n, m, t, text) = if name.starts_with("h175") {
                (16, 10, 6, H175)
            } else {
                (18, 12, 7, H187)
            };
            let (f, ok) = if name.ends_with('s') {
                let (hs, ok) = r.sms(
                    (n, m, t),
                    Mode::Prop,
                    Some(3),
                    Some(1),
                    false,
                    budget,
                    "bench",
                    &["--tau-bits"],
                );
                (
                    hs.into_iter()
                        .map(|h: Graph| (ffi::canon(n, &h), h))
                        .collect(),
                    ok,
                )
            } else {
                dual::gen(n, m, t, &[], budget, None, &dual::flags(4096, false), quiet)
            };
            (keys(text, n), f, ok)
        }
    };
    let got: HashSet<Vec<u64>> = found.keys().cloned().collect();
    (
        util::cpu() - c0,
        got.len(),
        complete,
        complete && got == known,
    )
}

/// Runs the items (all by default); prints TSV; true when every item is known_ok.
/// `r` = how smsg runs: uncubed by default; cubed, resumable or on the compute pool for the pool's evaluator.
pub fn run(items: &[String], budget: f64, r: &Runner) -> bool {
    let list: Vec<String> = if items.is_empty() {
        ITEMS.iter().map(|s| s.to_string()).collect()
    } else {
        items.to_vec()
    };
    println!("item\tcpu_s\tclasses\tcomplete\tknown_ok");
    let mut all = true;
    for it in &list {
        if !ITEMS.contains(&it.as_str()) {
            util::die(&format!("unknown item {it} ({})", ITEMS.join(" ")));
        }
        let (s, k, c, ok) = item(it, budget, r);
        println!("{it}\t{s:.1}\t{k}\t{}\t{}", py_bool(c), py_bool(ok));
        all &= ok;
    }
    all
}

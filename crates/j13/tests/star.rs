//! Star move: known answer on the tight K17 graphs, and the exact optimum against brute force.
use j13nn::domain::{
    cover::Covers,
    hypergraph::{components_of, f7_with, triples, Cell, Hypergraph, Triple, DMAX},
    star::{star_move, StarLimits},
};
use rand::{Rng, SeedableRng};
use rand_xoshiro::Xoshiro256PlusPlus;
use std::path::Path;

fn k17() -> Vec<Vec<Triple>> {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("fixtures/seed.json");
    let v: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(path).unwrap()).unwrap();
    serde_json::from_value(v["known"].clone()).unwrap()
}
const FRESH: StarLimits = StarLimits {
    covers: 1 << 16,
    nodes: 50_000_000,
    incumbent: false,
    connected: true,
};

/// Remove any vertex's star from a tight K17 graph: the search, without v's own star as a hint,
/// finds a star that kills every minimum cover, and the result is tight again.
#[test]
fn k17_every_vertex_star_refound() {
    let cell = Cell { n: 17, m: 13 };
    let graphs = k17();
    assert_eq!(graphs.len(), 10);
    let mut deg3 = 0;
    for edges in &graphs {
        let g = Hypergraph::from_edges(17, edges).unwrap();
        assert!(g.score().tight(cell));
        for v in 0..17 {
            let s = star_move(&g, v, FRESH).unwrap();
            assert!(s.exact);
            assert_eq!((s.survivors, s.tau_h), (0, 6), "graph {edges:?} v {v}");
            let h = Hypergraph::from_edges(17, &s.edges).unwrap();
            assert!(h.score().tight(cell), "v {v}: {:?}", s.edges);
            deg3 += usize::from(s.pairs.len() == 3);
        }
    }
    assert!(deg3 > 0);
}

/// Every set of d disjoint legal pairs, F7-free: the fewest surviving minimum covers of H.
fn brute(h: &Hypergraph, v: usize, d: usize, sets: &[u32], connected: bool) -> Option<u32> {
    let n = h.n();
    let deg = |u: usize| h.edges().iter().filter(|e| e.contains(&u)).count();
    let adj = |a: usize, b: usize| h.edges().iter().any(|e| e.contains(&a) && e.contains(&b));
    let pairs: Vec<[usize; 2]> = (0..n)
        .flat_map(|a| (a + 1..n).map(move |b| [a, b]))
        .filter(|&[a, b]| {
            a != v && b != v && deg(a) < DMAX as usize && deg(b) < DMAX as usize && !adj(a, b)
        })
        .collect();
    #[allow(clippy::too_many_arguments)]
    fn go(
        pairs: &[[usize; 2]],
        start: usize,
        left: usize,
        chosen: &mut Vec<[usize; 2]>,
        masks: &mut Vec<u32>,
        v: usize,
        sets: &[u32],
        best: &mut Option<u32>,
        connected: bool,
    ) {
        if left == 0 {
            if connected && components_of(masks) != 1 {
                return;
            }
            let alive = sets
                .iter()
                .filter(|&&s| chosen.iter().all(|&[a, b]| s & ((1 << a) | (1 << b)) != 0))
                .count() as u32;
            *best = Some(best.map_or(alive, |b| b.min(alive)));
            return;
        }
        for i in start..pairs.len() {
            let [a, b] = pairs[i];
            if chosen.iter().any(|p| p.contains(&a) || p.contains(&b)) {
                continue;
            }
            let e = (1u32 << v) | (1 << a) | (1 << b);
            if f7_with(masks, e) {
                continue;
            }
            chosen.push([a, b]);
            masks.push(e);
            go(
                pairs,
                i + 1,
                left - 1,
                chosen,
                masks,
                v,
                sets,
                best,
                connected,
            );
            chosen.pop();
            masks.pop();
        }
    }
    let mut best = None;
    go(
        &pairs,
        0,
        d,
        &mut Vec::new(),
        &mut h.masks().to_vec(),
        v,
        sets,
        &mut best,
        connected,
    );
    best
}

#[test]
fn star_is_the_brute_force_optimum() {
    let mut rng = Xoshiro256PlusPlus::seed_from_u64(17);
    let mut checked = 0;
    let mut zero = 0;
    while checked < 300 {
        let n = rng.gen_range(8..=12);
        let m = rng.gen_range(5..=n + 2);
        let Some(g) = Hypergraph::fill(n, m, &mut rng, &triples(n)) else {
            continue;
        };
        let v = rng.gen_range(0..n);
        let d = g.edges().iter().filter(|e| e.contains(&v)).count();
        if d == 0 {
            continue;
        }
        let rest: Vec<Triple> = g
            .edges()
            .iter()
            .copied()
            .filter(|e| !e.contains(&v))
            .collect();
        let h = Hypergraph::from_edges(n, &rest).unwrap();
        let covers = Covers::new(h.masks());
        let tau_h = covers.tau();
        let mut sets = Vec::new();
        covers.visit(tau_h, u32::MAX, &mut |s| sets.push(s));
        for (incumbent, connected) in [(false, false), (true, false), (false, true), (true, true)] {
            let want = brute(&h, v, d, &sets, connected);
            let lim = StarLimits {
                incumbent,
                connected,
                ..FRESH
            };
            let got = star_move(&g, v, lim);
            assert_eq!(
                got.as_ref().map(|s| s.survivors),
                want,
                "n {n} v {v} {:?}",
                g.edges()
            );
            if let Some(s) = got {
                assert!(s.exact);
                let g2 = Hypergraph::from_edges(n, &s.edges).unwrap();
                assert!(g2.masks().iter().enumerate().all(|(i, &e)| {
                    let mut o = g2.masks().to_vec();
                    o.remove(i);
                    !f7_with(&o, e)
                }));
                let sc = g2.score();
                if s.survivors == 0 {
                    assert_eq!(sc.tau, tau_h + 1);
                } else {
                    assert_eq!((sc.tau, sc.count), (tau_h, s.survivors));
                }
                zero += usize::from(s.survivors == 0);
            }
        }
        checked += 1;
    }
    assert!(zero > 0);
}

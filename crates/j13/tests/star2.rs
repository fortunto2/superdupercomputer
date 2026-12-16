//! Double star: known answer on the tight K17 graphs, and the exact optimum against brute force.
use j13nn::domain::{
    cover::Covers,
    hypergraph::{components_of, f7_with, triples, Cell, Hypergraph, Triple},
    star::StarLimits,
    star2::double_star,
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
    covers: 1 << 18,
    nodes: 200_000_000,
    incumbent: false,
    connected: true,
};
fn degree(edges: &[Triple], u: usize) -> usize {
    edges.iter().filter(|e| e.contains(&u)).count()
}

/// Remove two vertices from a tight K17 graph (every pair, adjacent or not; 81 pairs of degree
/// >= 3): the search, without the old stars as a hint, re-attaches both so that G' is tight again.
#[test]
fn k17_every_pair_refound() {
    let cell = Cell { n: 17, m: 13 };
    let (mut pairs, mut deg3, mut adjacent, mut tau5) = (0, 0, 0, 0);
    for edges in &k17() {
        let g = Hypergraph::from_edges(17, edges).unwrap();
        assert!(g.score().tight(cell));
        for v in 0..17 {
            for w in v + 1..17 {
                let s = double_star(&g, v, w, 7, FRESH).unwrap();
                assert!(s.exact);
                assert_eq!(s.survivors, 0, "graph {edges:?} v {v} w {w}");
                let h = Hypergraph::from_edges(17, &s.edges).unwrap();
                assert!(h.score().tight(cell), "v {v} w {w}: {:?}", s.edges);
                pairs += 1;
                deg3 += usize::from(degree(edges, v) >= 3 && degree(edges, w) >= 3);
                adjacent += usize::from(s.shared.is_some());
                tau5 += usize::from(s.tau_h == 5);
            }
        }
    }
    assert_eq!((pairs, deg3), (1360, 81));
    assert!(adjacent > 0 && tau5 > 0, "adjacent {adjacent} tau5 {tau5}");
}

/// Number of k-subsets of 0..n meeting every edge.
fn exact_covers(n: usize, masks: &[u32], k: usize) -> u32 {
    (0u32..1 << n)
        .filter(|s| s.count_ones() as usize == k && masks.iter().all(|e| e & s != 0))
        .count() as u32
}

/// Every re-attachment (x', disjoint v-pairs, disjoint w-pairs; linear, degree <= 4, F7-free,
/// connected when asked): the fewest covers of G' of size goal - 1.
fn brute(g: &Hypergraph, v: usize, w: usize, goal: usize, connected: bool) -> Option<u32> {
    let n = g.n();
    let rest: Vec<Triple> = (g.edges().iter())
        .filter(|e| !e.contains(&v) && !e.contains(&w))
        .copied()
        .collect();
    let shared = g.edges().iter().any(|e| e.contains(&v) && e.contains(&w));
    let dv = degree(g.edges(), v) - usize::from(shared);
    let dw = degree(g.edges(), w) - usize::from(shared);
    let us: Vec<usize> = (0..n).filter(|&u| u != v && u != w).collect();
    let pairs: Vec<[usize; 2]> = (0..us.len())
        .flat_map(|i| (i + 1..us.len()).map(move |j| (i, j)))
        .map(|(i, j)| [us[i], us[j]])
        .collect();
    fn stars(
        pairs: &[[usize; 2]],
        d: usize,
        from: usize,
        cur: &mut Vec<[usize; 2]>,
        out: &mut Vec<Vec<[usize; 2]>>,
    ) {
        if d == 0 {
            return out.push(cur.clone());
        }
        for i in from..pairs.len() {
            let [a, b] = pairs[i];
            if cur.iter().all(|p| !p.contains(&a) && !p.contains(&b)) {
                cur.push(pairs[i]);
                stars(pairs, d - 1, i + 1, cur, out);
                cur.pop();
            }
        }
    }
    let (mut sv, mut sw) = (Vec::new(), Vec::new());
    stars(&pairs, dv, 0, &mut Vec::new(), &mut sv);
    stars(&pairs, dw, 0, &mut Vec::new(), &mut sw);
    let xs: Vec<Option<usize>> = if shared {
        us.iter().map(|&x| Some(x)).collect()
    } else {
        vec![None]
    };
    let mut best: Option<u32> = None;
    for x in &xs {
        for a in &sv {
            for b in &sw {
                let mut edges = rest.clone();
                edges.extend(x.map(|x| [v, w, x]));
                edges.extend(a.iter().map(|&[p, q]| [v, p, q]));
                edges.extend(b.iter().map(|&[p, q]| [w, p, q]));
                let Ok(h) = Hypergraph::from_edges(n, &edges) else {
                    continue;
                };
                let m = h.masks();
                let f7 = (rest.len()..m.len()).any(|i| {
                    let mut o = m.to_vec();
                    let e = o.remove(i);
                    f7_with(&o, e)
                });
                if f7 || (connected && components_of(m) != 1) {
                    continue;
                }
                let c = exact_covers(n, m, goal - 1);
                best = Some(best.map_or(c, |b| b.min(c)));
            }
        }
    }
    best
}

#[test]
fn double_star_is_the_brute_force_optimum() {
    let mut rng = Xoshiro256PlusPlus::seed_from_u64(29);
    let (mut checked, mut zero, mut adjacent, mut joined) = (0, 0, 0, 0);
    while checked < 150 {
        let n = rng.gen_range(8..=10);
        let m = rng.gen_range(4..=n);
        let Some(g) = Hypergraph::fill(n, m, &mut rng, &triples(n)) else {
            continue;
        };
        let (v, w) = (rng.gen_range(0..n), rng.gen_range(0..n));
        let (dv, dw) = (degree(g.edges(), v), degree(g.edges(), w));
        if v == w || dv == 0 || dw == 0 || dv + dw > 5 {
            continue;
        }
        let rest: Vec<Triple> = (g.edges().iter())
            .filter(|e| !e.contains(&v) && !e.contains(&w))
            .copied()
            .collect();
        let tau_h = Covers::new(Hypergraph::from_edges(n, &rest).unwrap().masks()).tau();
        let goal = tau_h + rng.gen_range(1..=2);
        joined += usize::from(goal == tau_h + 2);
        for (incumbent, connected) in [(false, false), (true, true), (false, true)] {
            let want = brute(&g, v, w, goal, connected);
            let lim = StarLimits {
                incumbent,
                connected,
                ..FRESH
            };
            let got = double_star(&g, v, w, goal, lim);
            assert_eq!(
                got.as_ref().map(|s| s.survivors),
                want,
                "n {n} v {v} w {w} goal {goal} {:?}",
                g.edges()
            );
            if let Some(s) = got {
                assert!(s.exact);
                let g2 = Hypergraph::from_edges(n, &s.edges).unwrap();
                assert_eq!(g2.edges().len(), g.edges().len());
                assert_eq!(exact_covers(n, g2.masks(), goal - 1), s.survivors);
                if connected {
                    assert_eq!(components_of(g2.masks()), 1);
                }
                let sc = g2.score();
                if s.survivors == 0 {
                    assert!(sc.tau >= goal);
                } else if sc.tau == goal - 1 {
                    assert_eq!(sc.count, s.survivors);
                }
                zero += usize::from(s.survivors == 0);
                adjacent += usize::from(s.shared.is_some());
            }
        }
        checked += 1;
    }
    assert!(
        zero > 0 && adjacent > 0 && joined > 50,
        "{zero} {adjacent} {joined}"
    );
}

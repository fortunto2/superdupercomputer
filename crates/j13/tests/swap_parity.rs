//! The swap table, the true swap scores and the heat proposal against C and Python reference outputs.
use j13nn::{
    domain::{
        cover::CAP,
        hypergraph::{triples, Hypergraph, Triple, N},
    },
    search::proposal::{Heat, Proposal},
    search::swap::SwapTable,
};
use serde::Deserialize;
use std::path::Path;

#[derive(Deserialize)]
struct State {
    n: usize,
    m: usize,
    ecap: u32,
    edges: Vec<Triple>,
    swaps: bool,
    rows: Vec<(usize, u32)>,
    sum: f64,
    tau: usize,
    heat: usize,
}
struct Bytes(Vec<u8>, usize);
impl Bytes {
    fn open(name: &str) -> Self {
        let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("fixtures");
        Self(std::fs::read(dir.join(name)).unwrap(), 0)
    }
    fn take<const K: usize>(&mut self) -> [u8; K] {
        self.1 += K;
        self.0[self.1 - K..self.1].try_into().unwrap()
    }
    fn done(&self) -> bool {
        self.1 == self.0.len()
    }
}

#[test]
fn swap_scores_legal_sets_and_heat_match_c() {
    let states: Vec<State> = serde_json::from_slice(&Bytes::open("swap_states.json").0).unwrap();
    let (mut scores, mut swaps, mut heat) = (
        Bytes::open("swap_scores.bin"),
        Bytes::open("swaps.bin"),
        Bytes::open("heat.bin"),
    );
    let mut table = SwapTable::default();
    let choices = triples(N);
    let mut logits = vec![0.; choices.len()];
    let (mut n_scores, mut n_swaps, mut n_f7, mut n_capped, mut n_fast, mut heat_err) =
        (0, 0, 0, 0, 0, 0f32);
    for (si, s) in states.iter().enumerate() {
        let mut g = Hypergraph::empty(s.n);
        for &e in &s.edges {
            assert!(g.try_add(e));
        }
        assert_eq!(s.edges.len(), s.m);
        assert_eq!(g.score().tau, s.tau);
        table.fill(&mut g, s.tau, s.ecap);
        assert_eq!(g.edges(), s.edges, "fill must restore the graph");
        // table scores and the degree/linearity-legal set of every removed edge
        let mut j = 0;
        let mut sum = 0.;
        for (i, &(tau, count)) in s.rows.iter().enumerate() {
            let row = table.rows[i];
            assert_eq!(
                (row.tau, row.count),
                (tau, count.max(1).min(s.ecap)),
                "state {si} edge {i}"
            );
            n_capped += usize::from(row.count == s.ecap);
            for _ in 0..u32::from_le_bytes(scores.take()) {
                let (k, left) = (
                    u16::from_le_bytes(scores.take()),
                    u16::from_le_bytes(scores.take()),
                );
                let c = table.swaps[j];
                let [a, b, d] = c.inn();
                assert_eq!(
                    (c.out as usize, (a * s.n + b) * s.n + d, c.left()),
                    (i, k as usize, left as u32),
                    "state {si}"
                );
                let expected = tau as f64 - (left as f64).ln_1p() / (CAP as f64).ln_1p();
                assert!((table.score(&c) - expected).abs() < 1e-12);
                sum += table.score(&c);
                j += 1;
            }
        }
        assert_eq!(j, table.swaps.len(), "state {si}: extra legal swaps");
        assert!(
            (sum - s.sum).abs() < 1e-9 * (1. + s.sum.abs()),
            "state {si}: {sum} vs {}",
            s.sum
        );
        n_scores += j;
        // F7-free set and true scores (score of the swapped graph)
        if s.swaps {
            let mut left = u32::from_le_bytes(swaps.take());
            for j in 0..table.swaps.len() {
                let c = table.swaps[j];
                let Some((score, old)) = table.apply(&mut g, j) else {
                    n_f7 += 1;
                    continue;
                };
                let [i, a, b, d] = swaps.take::<4>().map(usize::from);
                let expected = f64::from_le_bytes(swaps.take());
                assert_eq!(
                    (c.out as usize, c.inn()),
                    (i, [a, b, d]),
                    "state {si}: F7-free set differs"
                );
                assert!(
                    (score.value - expected).abs() < 1e-12,
                    "state {si} swap {j}: {} vs {expected}",
                    score.value
                );
                let full = g.score();
                assert_eq!(
                    (score.tau, score.count, score.components, score.used),
                    (full.tau, full.count, full.components, full.used)
                );
                n_fast += usize::from(table.rows[c.out as usize].count < s.ecap && c.left() > 0);
                SwapTable::undo(&mut g, c.out as usize, old);
                left -= 1;
                n_swaps += 1;
            }
            assert_eq!(left, 0, "state {si}: F7-free swaps missing");
            assert_eq!(g.edges(), s.edges);
        }
        // heat proposal on the state itself
        Heat::new(0.02).logits(&g, s.m, 0., &choices, &mut logits);
        let mut legal = 0;
        for (&e, &v) in choices.iter().zip(&logits) {
            if !g.masked_in(e) {
                assert_eq!(v, -1e9);
                continue;
            }
            let expected = f32::from_le_bytes(heat.take());
            heat_err = heat_err.max((v - expected).abs());
            assert!(
                (v - expected).abs() <= 1e-4 + 1e-4 * expected.abs(),
                "state {si} {e:?}: {v} vs {expected}"
            );
            legal += 1;
        }
        assert_eq!(legal, s.heat);
    }
    assert!(scores.done() && swaps.done() && heat.done());
    assert!(n_f7 > 0 && n_capped > 0 && n_fast > 0);
    println!(
        "{} states, {n_scores} table scores ({n_capped} capped passes), {n_swaps} true swap scores \
         ({n_fast} by the shortcut), {n_f7} F7 rejections, heat max abs error {heat_err}",
        states.len()
    );
}

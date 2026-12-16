use j13nn::{
    domain::hypergraph::{triples, Hypergraph, Triple, N},
    search::proposal::{Model, Uniform},
};
use serde::Deserialize;
use std::path::{Path, PathBuf};

#[derive(Deserialize)]
struct Row {
    n: usize,
    m: usize,
    cond: f32,
    edges: Vec<Triple>,
    legal: Vec<usize>,
    f7: Vec<usize>,
    tau: usize,
    count: u32,
    rot: usize,
    cover: u32,
    components: usize,
    score: f64,
}
fn fixture(name: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("fixtures")
        .join(name)
}

#[test]
fn python_torch_and_c_goldens() {
    let rows: Vec<Row> =
        serde_json::from_slice(&std::fs::read(fixture("states.json")).unwrap()).unwrap();
    let bytes = std::fs::read(fixture("logits.bin")).unwrap();
    let mut golden = bytes
        .as_chunks::<4>()
        .0
        .iter()
        .map(|b| f32::from_le_bytes(*b));
    let choices = triples(N);
    let mut models =
        ["eq.json", "pair.json", "cram_x17.json"].map(|s| Model::load(&fixture(s), 1.).unwrap());
    let mut uniform = Model::Uniform(Uniform);
    let mut logits = vec![0.; choices.len()];
    let mut max_err = [0f32; 3];
    let mut f7_rejections = 0;
    for (i, r) in rows.iter().enumerate() {
        let mut g = Hypergraph::empty(r.n);
        for &e in &r.edges {
            assert!(g.try_add(e));
        }
        // An accepted edit followed by its inverse must restore all cached features.
        if let Some(&extra) = choices.iter().find(|&&e| g.can_add(e)) {
            assert!(g.try_add(extra));
            g.remove(g.edges().len() - 1);
        }
        assert_eq!(g.edges(), r.edges);
        let sc = g.score();
        assert_eq!(
            (sc.tau, sc.count, sc.components),
            (r.tau, r.count, r.components)
        );
        assert!((sc.value - r.score).abs() < 1e-12);
        assert_eq!(g.cover_search().find(sc.tau, r.rot), Some(r.cover));
        uniform
            .proposal()
            .logits(&g, r.m, r.cond, &choices, &mut logits);
        for (j, &e) in choices.iter().enumerate() {
            let legal = r.legal.binary_search(&j).is_ok();
            assert_eq!(g.masked_in(e), legal);
            assert_eq!(logits[j], if legal { 0. } else { -1e9 });
            let f7 = r.f7.binary_search(&j).is_ok();
            f7_rejections += usize::from(f7);
            assert_eq!(g.can_add(e), legal && !f7, "C legality {i} {e:?}");
        }
        for (k, model) in models.iter_mut().enumerate() {
            model
                .proposal()
                .logits(&g, r.m, r.cond, &choices, &mut logits);
            for (j, &v) in logits.iter().enumerate() {
                if r.legal.binary_search(&j).is_err() {
                    assert_eq!(v, -1e9);
                    continue;
                }
                let expected = golden.next().unwrap();
                let err = (v - expected).abs();
                max_err[k] = max_err[k].max(err);
                let tolerance = if k == 2 {
                    0.
                } else {
                    1e-4 + 1e-4 * expected.abs()
                };
                assert!(
                    err <= tolerance,
                    "model {k} state {i} triple {j}: {v} vs {expected}"
                );
            }
        }
    }
    assert!(f7_rejections > 0);
    assert!(golden.next().is_none());
    println!("maximum absolute error (EqNet, PairNet, CRAM) {max_err:?}");
}

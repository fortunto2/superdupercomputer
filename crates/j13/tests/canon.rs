//! Class key: invariant under relabelling, and it separates the 10 tight K17 classes.
use j13nn::{
    domain::hypergraph::{Hypergraph, Triple},
    search::canon::class_key,
};
use rand::{seq::SliceRandom, SeedableRng};
use rand_xoshiro::Xoshiro256PlusPlus;
use std::{collections::HashSet, path::Path};

#[test]
fn relabelled_graphs_share_a_key_and_k17_classes_differ() {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("fixtures/seed.json");
    let v: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(path).unwrap()).unwrap();
    let graphs: Vec<Vec<Triple>> = serde_json::from_value(v["known"].clone()).unwrap();
    let mut rng = Xoshiro256PlusPlus::seed_from_u64(3);
    let mut keys = HashSet::new();
    for edges in &graphs {
        let key = class_key(&Hypergraph::from_edges(17, edges).unwrap());
        for _ in 0..20 {
            let mut perm: Vec<usize> = (0..17).collect();
            perm.shuffle(&mut rng);
            let mut moved: Vec<Triple> = edges.iter().map(|e| e.map(|x| perm[x])).collect();
            moved.shuffle(&mut rng);
            assert_eq!(class_key(&Hypergraph::from_edges(17, &moved).unwrap()), key);
        }
        keys.insert(key);
    }
    assert_eq!(keys.len(), 10);
}

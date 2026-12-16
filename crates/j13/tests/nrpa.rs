//! NRPA at K17 from failed (non-tight) swap anneals: the nest accounting, the freeze control on the same code path,
//! and tight graphs found and rebuilt from the events.
use j13nn::{
    domain::{
        hypergraph::{triples, Cell, Hypergraph, Triple},
        star::StarLimits,
    },
    search::{
        ils::{Found, IlsSink},
        nrpa::{default_band, nrpa, NrpaConfig},
        swap::{anneal_swap, SwapConfig, SwapTable},
    },
};
use rand::SeedableRng;
use rand_xoshiro::Xoshiro256PlusPlus;
use std::{io, sync::Mutex};

#[derive(Default)]
struct Keep(Vec<(Vec<Triple>, bool)>);
impl IlsSink for Keep {
    fn found(&mut self, f: &Found) -> io::Result<()> {
        self.0.push((f.edges.clone(), f.tight));
        Ok(())
    }
}

fn cfg(freeze: bool) -> NrpaConfig {
    let cell = Cell { n: 17, m: 13 };
    NrpaConfig {
        swap: SwapConfig {
            cell,
            steps: 16,
            temp: 0.04,
            ecap: 1024,
        },
        level: 2,
        iters: 6,
        alpha: 1.,
        freeze,
        band: default_band(cell),
        star: false,
        limits: StarLimits::default(),
        elite: 4,
        budget: 60.,
        threads: 1,
        seed: 5,
        stop_on_tight: false,
        nests: Some(3),
    }
}

#[test]
fn nests_count_rollouts_and_tight_events_rebuild() {
    let mut rng = Xoshiro256PlusPlus::seed_from_u64(1);
    let choices = triples(17);
    let mut table = SwapTable::default();
    let anneal = SwapConfig {
        steps: 40,
        temp: 0.02,
        ..cfg(false).swap
    };
    let mut starts: Vec<Vec<Triple>> = Vec::new();
    while starts.len() < 8 {
        let g = Hypergraph::fill(17, 13, &mut rng, &choices).unwrap();
        let out = anneal_swap(g, &anneal, &mut table, &mut rng, false, || false).unwrap();
        if out.hit.is_none() {
            starts.push(out.best.edges);
        }
    }
    for freeze in [false, true] {
        let sink = Mutex::new(Keep::default());
        let r = nrpa(&cfg(freeze), &starts, &sink).unwrap();
        assert_eq!(r.nests, 3);
        assert_eq!(r.rollouts, 3 * 6 * 6);
        assert_eq!(r.level1_calls, 3 * 6);
        assert!(r.level1_first10.is_finite() && r.level1_last10.is_finite());
        let events = sink.into_inner().unwrap().0;
        assert_eq!(events.len(), r.band_classes);
        let tight = events.iter().filter(|e| e.1).count();
        assert_eq!(tight, r.tight_classes);
        assert!(
            r.hits > 0 && tight > 0,
            "K17 from failed anneals finds tight graphs"
        );
        for (edges, is_tight) in events {
            let s = Hypergraph::from_edges(17, &edges).unwrap().score();
            assert_eq!(s.tight(Cell { n: 17, m: 13 }), is_tight);
            assert!(s.value >= default_band(Cell { n: 17, m: 13 }));
        }
    }
}

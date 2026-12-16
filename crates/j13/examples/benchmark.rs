//! Fixed-work timing harness (fixed seeds and steps, prints wall time).
use clap::Parser;
use j13nn::{
    domain::hypergraph::{triples, Cell, Hypergraph, Triple},
    search::anneal::{anneal, Config},
    search::proposal::Model,
};
use rand::SeedableRng;
use rand_xoshiro::Xoshiro256PlusPlus as SmallRng;
use rayon::prelude::*;
use std::{path::PathBuf, time::Instant};
#[derive(Parser)]
struct Args {
    model: PathBuf,
    starts: PathBuf,
    n: usize,
    steps: usize,
    threads: usize,
    beta: f32,
}
fn main() {
    let a = Args::parse();
    let all: Vec<Vec<Triple>> = serde_json::from_slice(&std::fs::read(a.starts).unwrap()).unwrap();
    let cfg = Config {
        cell: Cell {
            n: a.n,
            m: all[0].len(),
        },
        steps: a.steps,
        cands: 4,
        cond: 1.3,
    };
    let states: Vec<_> = all
        .into_iter()
        .map(|edges| {
            let mut g = Hypergraph::empty(a.n);
            for e in edges {
                assert!(g.try_add(e));
            }
            g
        })
        .collect();
    let choices = triples(a.n);
    let model = Model::load(&a.model, a.beta).unwrap();
    let pool = rayon::ThreadPoolBuilder::new()
        .num_threads(a.threads)
        .build()
        .unwrap();
    let mut jobs: Vec<_> = states
        .into_iter()
        .enumerate()
        .map(|(i, g)| (g, model.clone(), SmallRng::seed_from_u64(456 + i as u64)))
        .collect();
    let count = jobs.len() * a.steps;
    let start = Instant::now();
    pool.install(|| {
        jobs.par_iter_mut().for_each(|(g, p, rng)| {
            std::hint::black_box(
                anneal(g.clone(), &cfg, &choices, p.proposal(), rng, false, || {
                    false
                })
                .unwrap(),
            );
        })
    });
    println!("{}", count as f64 / start.elapsed().as_secs_f64());
}

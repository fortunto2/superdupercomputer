//! Where the swap heat bath spends its time: the stages of anneal_swap timed over real restarts.
//!   cargo run --release --example swapprof -- 17 13 40 500      (n m steps restarts)
use j13nn::{
    domain::hypergraph::{triples, Hypergraph},
    search::swap::SwapTable,
};
use rand::{Rng, SeedableRng};
use rand_xoshiro::Xoshiro256PlusPlus;
use std::time::Instant;

fn main() {
    let a: Vec<usize> = std::env::args()
        .skip(1)
        .map(|s| s.parse().unwrap())
        .collect();
    let (n, m, steps, restarts) = (a[0], a[1], a[2], a[3]);
    let choices = triples(n);
    let mut rng = Xoshiro256PlusPlus::seed_from_u64(1);
    let mut table = SwapTable::default();
    let mut us = [0f64; 5];
    let (mut draws, mut swaps, mut capped, mut rows, mut covers, mut total) =
        (0u64, 0u64, 0u64, 0u64, 0u64, 0u64);
    let (mut same, mut drop) = (0u64, 0u64);
    let mut lap = |slot: usize, t: &mut Instant| {
        us[slot] += t.elapsed().as_secs_f64() * 1e6;
        *t = Instant::now();
    };
    for _ in 0..restarts {
        let mut t = Instant::now();
        let Some(mut g) = Hypergraph::fill(n, m, &mut rng, &choices) else {
            continue;
        };
        let mut cur = g.score();
        lap(0, &mut t);
        for s in 0..steps {
            let temp = 0.02 * (1. - s as f64 / steps as f64) + 1e-4;
            table.fill(&mut g, cur.tau, 1024);
            lap(1, &mut t);
            table.weigh(temp);
            lap(2, &mut t);
            total += 1;
            swaps += table.swaps.len() as u64;
            rows += table.rows.len() as u64;
            capped += table.rows.iter().filter(|r| r.count >= 1024).count() as u64;
            covers += table.rows.iter().map(|r| r.count as u64).sum::<u64>();
            same += table
                .rows
                .iter()
                .filter(|r| r.tau == cur.tau && r.count == table.base_count())
                .count() as u64;
            drop += table.rows.iter().filter(|r| r.tau < cur.tau).count() as u64;
            for _ in 0..8 {
                let j = table.draw(&mut rng);
                lap(3, &mut t);
                let Some(j) = j else { break };
                draws += 1;
                let moved = table.apply(&mut g, j);
                let Some((new, old)) = moved else {
                    lap(4, &mut t);
                    continue;
                };
                if new.value >= cur.value
                    || rng.gen::<f64>() < ((new.value - cur.value) / temp).exp()
                {
                    cur = new;
                    lap(4, &mut t);
                    break;
                }
                SwapTable::undo(&mut g, table.swaps[j].out as usize, old);
                lap(4, &mut t);
            }
        }
    }
    let per = total as f64;
    for (name, v) in [
        "start (fill + score)",
        "table",
        "weights",
        "draw",
        "apply + score",
    ]
    .iter()
    .zip(us)
    {
        println!("{name:22} {:8.2} us per step", v / per);
    }
    println!(
        "per step: {:.0} swaps, {:.2} draws; per removed edge: {:.0} covers, {:.1}% capped",
        swaps as f64 / per,
        draws as f64 / per,
        covers as f64 / rows as f64,
        100. * capped as f64 / rows as f64
    );
    println!(
        "removed edges: {:.1}% leave the minimum covers unchanged, {:.1}% lower tau",
        100. * same as f64 / rows as f64,
        100. * drop as f64 / rows as f64
    );
}

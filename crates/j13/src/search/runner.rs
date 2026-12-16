//! Restarts of independent Chains over a rayon pool. Each worker owns its scratch (SwapTable,
//! model buffers); chains wait in a queue, so results depend on the seed and the chain count,
//! not on the thread count.
use super::{
    anneal::{anneal, Config, Outcome},
    proposal::Model,
    swap::{anneal_swap, SwapConfig, SwapTable},
};
use crate::domain::hypergraph::{triples, Cell, Hypergraph};
use rand::SeedableRng;
use rand_xoshiro::Xoshiro256PlusPlus as SmallRng;
use rayon::prelude::*;
use std::{
    collections::VecDeque,
    io,
    sync::{
        atomic::{AtomicBool, Ordering},
        Mutex,
    },
    time::Instant,
};

/// One annealing run after another on its own RNG stream (seed + chain id).
pub struct Chain {
    pub id: usize,
    /// restarts finished so far
    pub restart: usize,
    rng: SmallRng,
}
impl Chain {
    pub fn new(id: usize, seed: u64) -> Self {
        Self {
            id,
            restart: 0,
            rng: SmallRng::seed_from_u64(
                seed.wrapping_add((id as u64).wrapping_mul(0x9e3779b97f4a7c15)),
            ),
        }
    }
}

pub enum Engine {
    /// exact heat bath over the whole swap neighbourhood
    Swap(SwapConfig),
    /// remove a random edge, add one drawn from the proposal
    Lns(Config, Model),
}
pub struct Plan {
    pub cell: Cell,
    pub engine: Engine,
    pub chains: usize,
    /// rayon pool size; None honours RAYON_NUM_THREADS
    pub threads: Option<usize>,
    /// wall seconds to start new restarts; in-flight restarts finish
    pub budget: f64,
    pub seed: u64,
    /// maximum finished restarts per chain
    pub restarts: Option<usize>,
    pub stop_on_tight: bool,
}
/// Where finished restarts go (io::events::Log). Called under a lock, one restart at a time.
pub trait Sink: Send {
    fn finished(&mut self, chain: &Chain, out: &Outcome, secs: f64) -> io::Result<()>;
}

impl Plan {
    /// The pool's worker count, before running.
    pub fn pool(&self) -> Result<(rayon::ThreadPool, usize), rayon::ThreadPoolBuildError> {
        let pool = rayon::ThreadPoolBuilder::new()
            .num_threads(self.threads.unwrap_or(0))
            .build()?;
        let workers = pool.current_num_threads().min(self.chains);
        Ok((pool, workers))
    }
    /// Run the plan until the budget, the restart count or a tight hit (with stop_on_tight).
    pub fn run(
        &self,
        pool: &rayon::ThreadPool,
        workers: usize,
        sink: &Mutex<impl Sink>,
        start: Instant,
    ) -> io::Result<()> {
        let queue: Mutex<VecDeque<_>> = Mutex::new(
            (0..self.chains)
                .map(|id| Chain::new(id, self.seed))
                .collect(),
        );
        let stop = AtomicBool::new(false);
        pool.install(|| {
            (0..workers).into_par_iter().try_for_each(|_| {
                let result = self.worker(&queue, sink, &stop, start);
                if result.is_err() {
                    stop.store(true, Ordering::Relaxed)
                }
                result
            })
        })
    }
    fn worker(
        &self,
        queue: &Mutex<VecDeque<Chain>>,
        sink: &Mutex<impl Sink>,
        stop: &AtomicBool,
        start: Instant,
    ) -> io::Result<()> {
        let Cell { n, m } = self.cell;
        let choices = triples(n);
        let mut model = match &self.engine {
            Engine::Lns(_, model) => Some(model.clone()),
            Engine::Swap(_) => None,
        };
        let mut table = SwapTable::default();
        while !stop.load(Ordering::Relaxed) && start.elapsed().as_secs_f64() < self.budget {
            let Some(mut chain) = queue.lock().unwrap().pop_front() else {
                break;
            };
            if Some(chain.restart) == self.restarts {
                continue;
            }
            let Some(g) = Hypergraph::fill(n, m, &mut chain.rng, &choices) else {
                queue.lock().unwrap().push_back(chain);
                continue;
            };
            let cancelled = || stop.load(Ordering::Relaxed);
            let out = match (&self.engine, &mut model) {
                (Engine::Swap(cfg), _) => anneal_swap(
                    g,
                    cfg,
                    &mut table,
                    &mut chain.rng,
                    self.stop_on_tight,
                    cancelled,
                ),
                (Engine::Lns(cfg, _), Some(model)) => {
                    let p = model.proposal();
                    anneal(
                        g,
                        cfg,
                        &choices,
                        p,
                        &mut chain.rng,
                        self.stop_on_tight,
                        cancelled,
                    )
                }
                (Engine::Lns(..), None) => unreachable!(),
            };
            let Some(out) = out else {
                break;
            };
            let mut sink = sink.lock().unwrap();
            if self.stop_on_tight && out.hit.is_some() {
                stop.store(true, Ordering::Relaxed)
            }
            sink.finished(&chain, &out, start.elapsed().as_secs_f64())?;
            drop(sink);
            chain.restart += 1;
            queue.lock().unwrap().push_back(chain);
        }
        Ok(())
    }
}

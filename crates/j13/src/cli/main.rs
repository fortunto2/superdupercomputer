//! `j13nn-cli`: restarts of the swap heat bath or the lns anneal, or the ILS around start graphs;
//! events as JSONL, one summary line.
mod ils;
mod nrpa;
use clap::{Parser, ValueEnum};
use j13nn::{
    domain::{hypergraph::Cell, star::StarLimits},
    io::events::Log,
    search::{
        anneal::Config,
        ils::IlsConfig,
        nrpa::{default_band, NrpaConfig},
        proposal::{Heat, Model, Uniform},
        runner::{Engine, Plan},
        swap::SwapConfig,
    },
};
use serde_json::json;
use std::{path::PathBuf, sync::Mutex, time::Instant};

#[derive(Copy, Clone, PartialEq, ValueEnum)]
enum Mode {
    /// exact heat bath over the whole swap neighbourhood, no proposal
    Swap,
    /// remove a random edge, add one drawn from the proposal (--arch)
    Lns,
    /// iterated swap search around the --start graphs, tabu on class keys
    Ils,
    /// nested rollout policy adaptation over the swap heat bath from the --start graphs
    Nrpa,
}
#[derive(Copy, Clone, PartialEq, ValueEnum)]
enum Arch {
    Uniform,
    Heat,
    Cram,
    Eq,
    Pair,
}
#[derive(Parser)]
#[command(
    about = "Restarts of J13 annealing chains: tight linear F7-free 3-graphs at fixed (n, m)"
)]
struct Args {
    #[arg(long, value_enum, default_value = "swap")]
    mode: Mode,
    /// lns proposal. cram, eq and pair read --model; default: the manifest's kind, else uniform.
    #[arg(long, value_enum)]
    arch: Option<Arch>,
    /// swap: start temperature of the heat bath; heat: temperature of the proposal.
    #[arg(long, default_value_t = 0.02)]
    temp: f64,
    /// swap: minimum covers enumerated per removed edge (beyond it a sample).
    #[arg(long, default_value_t = 1024)]
    ecap: u32,
    #[arg(long)]
    n: usize,
    #[arg(long)]
    m: usize,
    #[arg(long, default_value_t = 300)]
    steps: usize,
    #[arg(long, default_value_t = 1)]
    chains: usize,
    #[arg(long, default_value_t = 1)]
    cands: usize,
    /// Wall seconds to start new restarts. In-flight restarts finish.
    #[arg(long, default_value_t = 600.)]
    budget: f64,
    #[arg(long, default_value_t = 1.3)]
    cond: f32,
    #[arg(long, default_value_t = 0)]
    seed: u64,
    /// Exported JSON manifest of a learned proposal (export_weights.py).
    #[arg(long)]
    model: Option<PathBuf>,
    /// Inverse temperature applied only to a CRAM table.
    #[arg(long, default_value_t = 1.)]
    beta: f32,
    /// Append one best graph per completed restart.
    #[arg(long)]
    dump: Option<PathBuf>,
    /// Append JSONL events here (default: stderr). Summary always goes to stdout.
    #[arg(long)]
    events: Option<PathBuf>,
    #[arg(long)]
    stop_on_tight: bool,
    /// Maximum completed restarts per logical chain, within the budget.
    #[arg(long)]
    restarts: Option<usize>,
    /// Size of the Rayon pool. Default honors RAYON_NUM_THREADS. ils: workers (default 1).
    #[arg(long)]
    threads: Option<usize>,
    /// ils: dump files (JSONL rows with n, m, edges) holding the start graphs.
    #[arg(long, value_delimiter = ',')]
    start: Vec<PathBuf>,
    /// ils: size of the elite set.
    #[arg(long, default_value_t = 20)]
    elite: usize,
    /// ils: edges replaced at random before each anneal.
    #[arg(long, default_value_t = 3)]
    kick: usize,
    /// ils: polish every anneal result with the exact star move (all vertices).
    #[arg(long)]
    star: bool,
    /// ils --star: minimum covers of G - v enumerated per star search (beyond it: not exact).
    #[arg(long, default_value_t = 65536)]
    star_covers: usize,
    /// ils --star: search nodes per star search (beyond it: not exact).
    #[arg(long, default_value_t = 20_000_000)]
    star_nodes: u64,
    /// nrpa: swaps per rollout (the heat bath runs at the fixed --temp; pass 0.03-0.05).
    #[arg(long, default_value_t = 16)]
    length: usize,
    /// nrpa: nesting level.
    #[arg(long, default_value_t = 2)]
    level: usize,
    /// nrpa: iterations per level (N).
    #[arg(long, default_value_t = 100)]
    iters: usize,
    /// nrpa: policy step.
    #[arg(long, default_value_t = 1.)]
    alpha: f64,
    /// nrpa: keep the policy at zero (the control: the same rollouts, no adaptation).
    #[arg(long)]
    freeze: bool,
    /// nrpa: top band (new classes reported, star-polished with --star); default tight tau - 1.2157.
    #[arg(long)]
    band: Option<f64>,
}

fn limits(a: &Args) -> StarLimits {
    StarLimits {
        covers: a.star_covers,
        nodes: a.star_nodes,
        ..StarLimits::default()
    }
}
/// --mode ils and --mode nrpa: searches around start graphs.
fn around_starts(a: &Args, cell: Cell) -> Result<(), Box<dyn std::error::Error>> {
    let swap = |steps| SwapConfig {
        cell,
        steps,
        temp: a.temp,
        ecap: a.ecap,
    };
    let (dump, events) = (a.dump.as_deref(), a.events.as_deref());
    if a.mode == Mode::Nrpa {
        let cfg = NrpaConfig {
            swap: swap(a.length),
            level: a.level,
            iters: a.iters,
            alpha: a.alpha,
            freeze: a.freeze,
            band: a.band.unwrap_or_else(|| default_band(cell)),
            star: a.star,
            limits: limits(a),
            elite: a.elite,
            budget: a.budget,
            threads: a.threads.unwrap_or(1),
            seed: a.seed,
            stop_on_tight: a.stop_on_tight,
            nests: a.restarts,
        };
        return nrpa::run(&cfg, &a.start, dump, events);
    }
    let cfg = IlsConfig {
        swap: swap(a.steps),
        elite: a.elite,
        kick: a.kick,
        star: a.star,
        limits: limits(a),
        budget: a.budget,
        threads: a.threads.unwrap_or(1),
        seed: a.seed,
        stop_on_tight: a.stop_on_tight,
        runs: a.restarts,
    };
    ils::run(&cfg, &a.start, dump, events)
}

fn model(a: &Args) -> Result<Model, Box<dyn std::error::Error>> {
    Ok(match (a.arch, &a.model) {
        (None | Some(Arch::Uniform), None) => Model::Uniform(Uniform),
        (Some(Arch::Heat), None) => Model::Heat(Heat::new(a.temp as f32)),
        (arch, Some(path)) => {
            let model = Model::load(path, a.beta)?;
            let name = arch.map(|x| x.to_possible_value().unwrap().get_name().to_owned());
            if name.as_deref().is_some_and(|x| x != model.kind()) {
                return Err(format!("--model holds a {} proposal", model.kind()).into());
            }
            model
        }
        _ => return Err("this --arch needs --model".into()),
    })
}
fn main() -> Result<(), Box<dyn std::error::Error>> {
    let a = Args::parse();
    let cell = Cell { n: a.n, m: a.m };
    let cfg = Config {
        cell,
        steps: a.steps,
        cands: a.cands,
        cond: a.cond,
    };
    cfg.validate()?;
    if a.chains == 0
        || a.threads == Some(0)
        || !a.beta.is_finite()
        || a.beta < 0.
        || !a.budget.is_finite()
        || a.budget < 0.
        || !a.temp.is_finite()
        || a.temp <= 0.
        || a.ecap == 0
    {
        return Err("invalid chains, threads, beta, budget, temp or ecap".into());
    }
    if a.dump.is_some() && a.dump == a.events {
        return Err("use separate dump and event files".into());
    }
    if matches!(a.mode, Mode::Ils | Mode::Nrpa) {
        return around_starts(&a, cell);
    }
    let model = model(&a)?;
    let (mode, arch) = match a.mode {
        Mode::Swap => ("swap", "-"),
        Mode::Lns => ("lns", model.kind()),
        Mode::Ils | Mode::Nrpa => unreachable!(),
    };
    let engine = match a.mode {
        Mode::Swap => Engine::Swap(SwapConfig {
            cell,
            steps: a.steps,
            temp: a.temp,
            ecap: a.ecap,
        }),
        Mode::Lns => Engine::Lns(cfg, model),
        Mode::Ils | Mode::Nrpa => unreachable!(),
    };
    let plan = Plan {
        cell,
        engine,
        chains: a.chains,
        threads: a.threads,
        budget: a.budget,
        seed: a.seed,
        restarts: a.restarts,
        stop_on_tight: a.stop_on_tight,
    };
    let (pool, workers) = plan.pool()?;
    let log = Mutex::new(Log::open(
        a.seed,
        cell,
        a.dump.as_deref(),
        a.events.as_deref(),
    )?);
    let start = Instant::now();
    plan.run(&pool, workers, &log, start)?;
    let log = log.into_inner().unwrap();
    let secs = start.elapsed().as_secs_f64();
    println!(
        "{}",
        json!({"mode":mode,"arch":arch,"temp":a.temp,"ecap":a.ecap,
        "n":a.n,"m":a.m,"seed":a.seed,"steps":a.steps,"cands":a.cands,"chains":a.chains,
        "threads":workers,"budget":a.budget,"cond":a.cond,"model":a.model,"beta":a.beta,
        "secs":secs,"restarts":log.runs,"hits":log.hits,"first_hit_s":log.first,"best":log.best,
        "hits_per_100s":100.*log.hits as f64/secs,"restarts_per_s":log.runs as f64/secs,
        "mean":log.sum/log.runs as f64,"top20":log.top.iter().sum::<f64>()/log.top.len() as f64,
        "chain_steps":log.steps,"chain_steps_per_s":log.steps as f64/secs})
    );
    Ok(())
}

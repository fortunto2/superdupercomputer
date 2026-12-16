//! Exact J13 window search (J13.md). Subcommands also expose the linked C/C++ engines.
use clap::{Parser, Subcommand};
use j13nn::exact::{
    bench,
    cnf::Mode,
    decomp::{self, Cell},
    dual, ffi, pool,
    smsg::{Runner, TailCfg},
    util,
};
use std::path::PathBuf;

#[derive(Parser)]
#[command(
    version,
    about = "Exact J13 cells: SMS H-cell enumeration + exact star attach, dual generator, bench"
)]
struct Cli {
    #[command(subcommand)]
    cmd: Cmd,
}

#[derive(Subcommand)]
enum Cmd {
    /// Enumerate every linear connected F7-free 3-graph with n vertices, m edges, tau >= t
    Decomp {
        /// h1[+bits][+d2] or direct
        method: String,
        n: usize,
        m: usize,
        t: usize,
        /// proved max degree of G
        #[arg(long)]
        gdmax: Option<usize>,
        /// 2 = pendant-free G (proved)
        #[arg(long)]
        gdmin: Option<usize>,
        #[arg(long, default_value_t = 300.0)]
        budget: f64,
        /// cube H cells at this depth (box); 0 = one smsg
        #[arg(long, default_value_t = 0)]
        cubes: usize,
        /// parallel cube solvers
        #[arg(long, default_value_t = 1)]
        jobs: usize,
        /// per-cube CPU cap at depth 0 (s); 0 = none
        #[arg(long, default_value_t = 0)]
        tail_cap: u64,
        #[arg(long, default_value_t = 6)]
        tail_split: usize,
        #[arg(long, default_value_t = 3)]
        tail_depth: usize,
        /// resumable cube state directory
        #[arg(long)]
        state: Option<PathBuf>,
        #[arg(long)]
        out: Option<PathBuf>,
        /// solve the cubes on the compute pool at this URL (duper serve; token in DUPER_TOKEN)
        #[arg(long)]
        pool: Option<String>,
    },
    /// Pool worker side: solve one cube (a pool job), print one JSON line
    Cube { cnf: PathBuf, job: PathBuf },
    /// Enumerate an H cell (no isolated vertex, max degree 3) by geng/genbg + dualgen, rows by n1
    Dual {
        n: usize,
        m: usize,
        t: usize,
        /// only these n1 rows (default: all)
        #[arg(long, num_args = 1..)]
        n1: Vec<usize>,
        #[arg(long, default_value_t = 290.0)]
        budget: f64,
        /// res/mod: only this part of the base graphs (estimates; the result is then incomplete)
        #[arg(long)]
        part: Option<String>,
        /// isomorph rejection with up to K automorphisms of each base (0: off)
        #[arg(long, default_value_t = 4096)]
        orbits: usize,
        /// no -i (tau through the new piece) and no -b (look-ahead bound)
        #[arg(long)]
        plain: bool,
        /// also run the SMS H cell and compare the class sets
        #[arg(long)]
        sms: bool,
        #[arg(long)]
        out: Option<PathBuf>,
    },
    /// Known answers built in: k17 10, e18 EMPTY, c19 836, H cells 175 and 187 by SMS and by the dual
    Bench {
        /// items (default all): k17 e18 c19 h175s h175d h187s h187d
        items: Vec<String>,
        #[arg(long, default_value_t = 300.0)]
        budget: f64,
        /// cube the H cells at this depth (0 = one smsg)
        #[arg(long, default_value_t = 0)]
        cubes: usize,
        #[arg(long, default_value_t = 1)]
        jobs: usize,
        #[arg(long)]
        state: Option<PathBuf>,
        /// solve the cubes on the compute pool at this URL (token in DUPER_TOKEN)
        #[arg(long)]
        pool: Option<String>,
    },
    /// Build provenance: sources and flags compiled into this binary
    Info,
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    if args.len() > 1 && ffi::ENGINES.contains(&args[1].as_str()) {
        std::process::exit(ffi::run_engine(&args[1], &args[1..]));
    }
    if args.len() > 2 && args[1] == "setsid" {
        // Start a new session (PGID = PID), then exec the command
        use std::os::unix::process::CommandExt;
        unsafe { libc::setsid() };
        let e = std::process::Command::new(&args[2]).args(&args[3..]).exec();
        util::die(&format!("j13 setsid: {}: {e}", args[2]));
    }
    match Cli::parse().cmd {
        Cmd::Decomp {
            method,
            n,
            m,
            t,
            gdmax,
            gdmin,
            budget,
            cubes,
            jobs,
            tail_cap,
            tail_split,
            tail_depth,
            state,
            out,
            pool,
        } => {
            let mut r = Runner::new(
                cubes,
                jobs,
                TailCfg {
                    cap: tail_cap,
                    split: tail_split,
                    depth: tail_depth,
                },
                state,
            );
            if let Some(u) = pool {
                if cubes == 0 {
                    util::die("--pool needs --cubes");
                }
                r.pool = Some(std::sync::Arc::new(pool::Pool::new(&u)));
            }
            let c0 = util::cpu();
            let cell = Cell {
                n,
                m,
                t,
                gdmax,
                gdmin,
            };
            let (found, complete) =
                decomp::run(&r, &method, &cell, budget, &mut |s| println!("{s}"));
            let dt = util::cpu() - c0;
            if let Some(out) = out {
                let text: String = found.values().map(|g| util::repr(g) + "\n").collect();
                std::fs::write(out, text).expect("write --out");
            }
            println!(
                "{{\"method\": \"{method}\", \"cell\": [{n}, {m}, {t}], \"classes\": {}, \"complete\": {complete}, \"cpu_s\": {}}}",
                found.len(),
                util::py_float((dt * 10.0).round() / 10.0)
            );
        }
        Cmd::Dual {
            n,
            m,
            t,
            n1,
            budget,
            part,
            orbits,
            plain,
            sms,
            out,
        } => {
            let c0 = util::cpu();
            let fl = dual::flags(orbits, plain);
            let (found, complete) =
                dual::gen(n, m, t, &n1, budget, part.as_deref(), &fl, &mut |s| {
                    println!("{s}")
                });
            let dc = util::cpu() - c0;
            if let Some(out) = out {
                std::fs::write(
                    out,
                    found
                        .values()
                        .map(|g| util::repr(g) + "\n")
                        .collect::<String>(),
                )
                .expect("write --out");
            }
            let mut res = format!(
                "{{\"cell\": [{n}, {m}, {t}], \"dual_classes\": {}, \"complete\": {}, \"dual_cpu_s\": {:.1}",
                found.len(),
                complete && part.is_none(),
                dc
            );
            if sms {
                let c1 = util::cpu();
                let r = Runner::new(0, 1, TailCfg::default(), None);
                let (hs, ok) = r.sms(
                    (n, m, t),
                    Mode::Prop,
                    Some(3),
                    Some(1),
                    false,
                    600.0,
                    "dualcmp",
                    &[],
                );
                let keys: std::collections::HashSet<Vec<u64>> =
                    hs.iter().map(|h| ffi::canon(n, h)).collect();
                let mine: std::collections::HashSet<Vec<u64>> = found.keys().cloned().collect();
                res += &format!(
                    ", \"sms_cpu_s\": {:.1}, \"sms_classes\": {}, \"sms_complete\": {ok}, \"equal\": {}, \"only_dual\": {}, \"only_sms\": {}",
                    util::cpu() - c1,
                    keys.len(),
                    keys == mine,
                    mine.difference(&keys).count(),
                    keys.difference(&mine).count()
                );
            }
            println!("{res}}}");
        }
        Cmd::Bench {
            items,
            budget,
            cubes,
            jobs,
            state,
            pool,
        } => {
            let mut r = Runner::new(cubes, jobs, TailCfg::default(), state);
            r.pool = pool.map(|u| std::sync::Arc::new(pool::Pool::new(&u)));
            if !bench::run(&items, budget, &r) {
                std::process::exit(1);
            }
        }
        Cmd::Cube { cnf, job } => std::process::exit(pool::cube_main(&cnf, &job)),
        Cmd::Info => println!("{}", env!("J13_INFO")),
    }
}

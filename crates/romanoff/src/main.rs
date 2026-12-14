//! romlow: Romanoff density bounds.
//!   romlow tails IN.json OUT.json        singular-series bounds (B_g, R0 parts)
//!   romlow enum IN.json OUT.json         exact class sums, all cores
//!   romlow job IN.json I0 I1 [ORB]       base orbits [I0, I1) on one thread, JSON to stdout (pool job); ORB = the
//!                                        `orbits` file of IN, so the job skips building the pattern table
//!   romlow orbits IN.json OUT            the base-orbit list (32 bytes per orbit)
//!   romlow norb IN.json                  number of base orbits
//!   romlow l4s-run IN.json               C45 lower bound from grouped prime data, JSON to stdout
//!   romlow upper-hist --base B [--groups G | --hier] [--fuse K] [--threads N] q.. [/ q..] [| A groups]
//!                                        the upper-bound seed histogram (dp_seed2 port): `nu count` lines
//!   romlow check                         known answer: enumerator == brute force (pool check)
#[cfg(target_env = "musl")]
#[global_allocator]
static GLOBAL: mimalloc::MiMalloc = mimalloc::MiMalloc;

use romanoff::{enumerate, tails};

fn main() {
    let a: Vec<String> = std::env::args().collect();
    let rd = |i: usize| std::fs::File::open(&a[i]).expect("input");
    let t0 = std::time::Instant::now();
    match a.get(1).map(|s| s.as_str()) {
        Some("check") => match enumerate::self_check() {
            Ok(s) => println!("{s}"),
            Err(e) => {
                eprintln!("{e}");
                std::process::exit(1)
            }
        },
        Some("upper-hist") => {
            if let Err(e) = romanoff::upper::cli(&a[2..]) {
                eprintln!("{e}");
                std::process::exit(1)
            }
            eprintln!("upper-hist done in {:.1} s", t0.elapsed().as_secs_f64());
        }
        Some("job") => {
            let mut inp: enumerate::EnumIn = serde_json::from_reader(rd(2)).expect("json");
            inp.orbit_range = Some((a[3].parse().unwrap(), a[4].parse().unwrap()));
            let pool = rayon::ThreadPoolBuilder::new()
                .num_threads(1)
                .build()
                .unwrap();
            let orb = a
                .get(5)
                .map(|f| enumerate::orbits_from_bytes(&std::fs::read(f).expect("orbits")));
            let out = pool.install(|| enumerate::run_on(&inp, orb.as_deref()));
            println!("{}", serde_json::to_string(&out).unwrap());
        }
        Some("r0large") => {
            // romlow r0large X TMIN: sum over primes q < X with ord_q(2) > TMIN of 1/((q-2) ord_q(2))
            let (x, tmin): (u64, u64) = (a[2].parse().unwrap(), a[3].parse().unwrap());
            let (lo, hi, n) = romanoff::r0::large_order_sum(x, tmin);
            println!(
                "{{\"x\": {x}, \"tmin\": {tmin}, \"n\": {n}, \"lo\": {lo:e}, \"hi\": {hi:e}}}"
            );
        }
        Some("r0c") => {
            // romlow r0c TAILS_IN X T1: lower bound for R0 class (c) from primes q < X with ord_q(2) > T1
            let inp: tails::TailsIn = serde_json::from_reader(rd(2)).expect("json");
            let (x, t1): (u64, u64) = (a[3].parse().unwrap(), a[4].parse().unwrap());
            let (lo, n, crude) = tails::r0c_lower(&inp, x, t1);
            println!("{{\"x\": {x}, \"t1\": {t1}, \"n\": {n}, \"r0c_lo\": {lo:e}, \"crude\": {crude:e}}}");
        }
        Some("r0states") => {
            let inp: tails::TailsIn = serde_json::from_reader(rd(2)).expect("json");
            std::fs::write(
                &a[3],
                serde_json::to_string(&tails::r0a_states(&inp)).unwrap(),
            )
            .expect("write");
        }
        Some("r0up") => {
            // romlow r0up ELL X H LMAX [THREADS] [BASE]: rigorous upper bound for the R0 sum over m coprime to ELL
            // (comma list, "-" for none) and to BASE (default 2, orders of BASE); THREADS 1 for a pool job (one slot)
            let ell: Vec<u64> = if a[2] == "-" || a[2].is_empty() {
                vec![]
            } else {
                a[2].split(',').map(|s| s.parse().unwrap()).collect()
            };
            let th: usize = a.get(6).map_or(0, |s| s.parse().unwrap());
            let pool = rayon::ThreadPoolBuilder::new()
                .num_threads(th)
                .build()
                .unwrap();
            let r = pool.install(|| {
                let b: u64 = a.get(7).map_or(2, |s| s.parse().unwrap());
                romanoff::r0up::run_wb(
                    &ell,
                    a[3].parse().unwrap(),
                    a[4].parse().unwrap(),
                    a[5].parse().unwrap(),
                    0,
                    b,
                )
                .0
            });
            println!("{}", serde_json::to_string(&r).unwrap());
            eprintln!("r0up done in {:.1} s", t0.elapsed().as_secs_f64());
        }
        Some("l4s-groups") => {
            // romlow l4s-groups [I...]: per slice group, the number of exact states and the known-answer checks
            // (counts sum to the product of the primes; E[|S_r|/n] = prod (1 - 1/q))
            let idx: Vec<usize> = if a.len() > 2 {
                a[2..].iter().map(|s| s.parse().unwrap()).collect()
            } else {
                (0..10).collect()
            };
            for i in idx {
                let (n, m, ps, _) = romanoff::l4s::GROUPS[i];
                let st = romanoff::l4s::group_states(&romanoff::l4s::Spec::l4s(), i);
                let tot: u128 = st.iter().map(|s| s.cnt).sum();
                let prod: u128 = ps.iter().map(|&q| q as u128).product();
                let es: f64 = st
                    .iter()
                    .map(|s| s.cnt as f64 * s.s.iter().sum::<u32>() as f64)
                    .sum::<f64>()
                    / prod as f64
                    / (4 * n) as f64;
                let want: f64 = ps.iter().map(|&q| 1.0 - 1.0 / q as f64).product();
                println!(
                    "H{n} m={m} states={} sum_ok={} E[s]={es:.15} want={want:.15} ({:.1} s)",
                    st.len(),
                    tot == prod,
                    t0.elapsed().as_secs_f64()
                );
            }
        }
        Some("l4s-bg") => {
            // romlow l4s-bg X H LMAX [THREADS [Y]]: r0up over m coprime to L_4S plus the class-alpha weights B_g, B_g^eff;
            // with Y > 0 class beta for q < Y goes into B_g exactly (b_eff includes it, field bb) and r0up's beta
            // keeps only q >= Y
            let ell = romanoff::l4s::all_primes();
            let th: usize = a.get(5).map_or(0, |s| s.parse().unwrap());
            let y: u64 = a.get(6).map_or(0, |s| s.parse().unwrap());
            let (h, lmax): (u64, u64) = (a[3].parse().unwrap(), a[4].parse().unwrap());
            let pool = rayon::ThreadPoolBuilder::new()
                .num_threads(th)
                .build()
                .unwrap();
            let (r, w) =
                pool.install(|| romanoff::r0up::run_w(&ell, a[2].parse().unwrap(), h, lmax, y));
            let mut bg = romanoff::l4s::class_a_bg(&w);
            let bb = if y > 0 {
                pool.install(|| romanoff::l4s::class_b_bg(&w, y, h, lmax))
            } else {
                vec![0.0; bg.len()]
            };
            for (b, x) in bg.iter_mut().zip(&bb) {
                b.b_eff = (b.b_eff + x).next_up();
            }
            let beta_exact: f64 = bg.iter().zip(&bb).map(|(b, x)| x / b.g as f64).sum();
            let r0a: f64 = bg.iter().map(|b| b.b / b.g as f64).sum();
            let r0a_eff: f64 = bg.iter().map(|b| b.b_eff / b.g as f64).sum();
            let out = serde_json::json!({"r0up": r, "r0a_cop": r0a, "r0a_eff": r0a_eff, "y": y, "beta_exact": beta_exact, "bg": bg});
            println!("{out}");
            eprintln!("l4s-bg done in {:.1} s", t0.elapsed().as_secs_f64());
        }
        Some("l4s-run") => {
            // romlow l4s-run IN.json: the Jensen-cell bound on L_4S (l4s::RunIn), JSON to stdout
            let inp: romanoff::l4s::RunIn = serde_json::from_reader(rd(2)).expect("json");
            println!(
                "{}",
                serde_json::to_string(&romanoff::l4s::run(&inp)).unwrap()
            );
        }
        Some("l4s-check") => {
            // romlow l4s-check IN.json: brute force vs the cell engine (merges off) on a small spec
            let inp: romanoff::l4s::RunIn = serde_json::from_reader(rd(2)).expect("json");
            let e = romanoff::l4s::run(&inp);
            let (b, fold) = romanoff::l4s::brute_fold(&inp);
            println!(
                "{}",
                serde_json::json!({"engine": e.d, "brute": b, "diff": e.d - b, "e_a": e.e_a, "fold_worst": fold})
            );
        }
        Some("norb") => {
            let inp: enumerate::EnumIn = serde_json::from_reader(rd(2)).expect("json");
            println!("{}", enumerate::base_orbits(&inp).len());
        }
        Some("orbits") => {
            let inp: enumerate::EnumIn = serde_json::from_reader(rd(2)).expect("json");
            std::fs::write(
                &a[3],
                enumerate::orbits_to_bytes(&enumerate::base_orbits(&inp)),
            )
            .expect("write");
        }
        Some(cmd @ ("tails" | "enum")) => {
            let out = if cmd == "tails" {
                serde_json::to_string(&tails::run(&serde_json::from_reader(rd(2)).expect("json")))
            } else {
                serde_json::to_string(&enumerate::run(
                    &serde_json::from_reader(rd(2)).expect("json"),
                ))
            }
            .expect("serialize");
            std::fs::write(&a[3], out).expect("write");
            eprintln!("{cmd} done in {:.1} s", t0.elapsed().as_secs_f64());
        }
        _ => {
            eprintln!("usage: romlow (tails|enum) IN OUT | job IN I0 I1 [ORB] | orbits IN OUT | norb IN | check");
            std::process::exit(2)
        }
    }
}

//! sunflower CLI.
//!   sfsearch check [--masks FILE] [--period P] [--q DECIMAL]   (default: Fultz's 26-point block)
//!   sfsearch addable [--masks FILE]                             (all single sets that keep F strongly SF)
//! FILE: one mask per line (decimal), nbits = 26 unless --nbits.
#[cfg(target_env = "musl")]
#[global_allocator]
static GLOBAL: mimalloc::MiMalloc = mimalloc::MiMalloc;

use num_bigint::BigInt;
use std::time::Instant;
use sunflower::{check_block, data, rate, Family};
use sunflower_search::all_addable;

fn arg(args: &[String], k: &str) -> Option<String> {
    args.iter()
        .position(|a| a == k)
        .map(|i| args[i + 1].clone())
}

fn load(args: &[String]) -> (Vec<u32>, u32) {
    let nbits = arg(args, "--nbits")
        .map(|s| s.parse().unwrap())
        .unwrap_or(data::NBITS);
    let masks = match arg(args, "--masks") {
        Some(p) => std::fs::read_to_string(p)
            .unwrap()
            .lines()
            .filter(|l| !l.trim().is_empty())
            .map(|l| l.trim().parse().unwrap())
            .collect(),
        None => data::fultz_block(),
    };
    (masks, nbits)
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let cmd = args.get(1).map(|s| s.as_str()).unwrap_or("check");
    let (masks, nbits) = load(&args);
    let f = Family::new(masks, nbits);
    let t0 = Instant::now();
    match cmd {
        "check" => {
            let period: u32 = arg(&args, "--period")
                .map(|s| s.parse().unwrap())
                .unwrap_or(nbits - 2);
            let r = check_block(&f);
            println!("sets {}", r.size);
            println!(
                "ports N00 N01 N10 N11 = {} {} {} {}",
                r.ports[0][0], r.ports[0][1], r.ports[1][0], r.ports[1][1]
            );
            println!(
                "nonconstant equal-intersection triples (block) {}",
                r.nonconstant
            );
            println!("glued two-block compatible pairs {}", r.glued_pairs);
            println!(
                "nonconstant equal-intersection triples (two-block join) {}",
                r.glued_nonconstant
            );
            let (tr, disc) = rate::trace_disc(r.ports);
            println!("rho = ({tr} + sqrt({disc}))/2, rate = rho^(1/{period})");
            let fl = rate::rate_floor(r.ports, period, 30).to_string();
            println!(
                "rate floor 30 digits {}.{}",
                &fl[..fl.len() - 30],
                &fl[fl.len() - 30..]
            );
            let mut ok = r.nonconstant == 0 && r.glued_nonconstant == 0;
            if let Some(q) = arg(&args, "--q") {
                let (ip, fp) = q.split_once('.').unwrap_or((q.as_str(), ""));
                let den = BigInt::from(10).pow(fp.len() as u32);
                let p: BigInt = format!("{ip}{fp}").parse().unwrap();
                let gt = rate::rate_exceeds(r.ports, period, &p, &den);
                println!("rate > {q}: {gt}");
                ok &= gt;
            }
            println!("verdict {}", if ok { "PASS" } else { "FAIL" });
            if !ok {
                std::process::exit(1);
            }
        }
        "addable" => {
            let a = all_addable(&f);
            eprintln!("{} addable sets", a.len());
            for x in a {
                println!("{x}");
            }
        }
        "k-out" => {
            // line: x port(x) | removed masks with their port types
            let k: usize = arg(&args, "--k").map(|s| s.parse().unwrap()).unwrap_or(1);
            let v = sunflower_search::k_out(&f, k);
            eprintln!("{} moves with at most {k} removals", v.len());
            for (r, x) in v {
                let rm: Vec<String> = r
                    .iter()
                    .map(|&i| format!("{}:{}", f.masks[i as usize], f.masks[i as usize] & 3))
                    .collect();
                println!("{x} {} | {}", x & 3, rm.join(" "));
            }
        }
        "job" => {
            // pool job: sunflower job K LO HI [--masks FILE]; one JSON line, moves as [x, [removed masks]]
            // one thread per job: the pool's slots are the parallelism
            rayon::ThreadPoolBuilder::new()
                .num_threads(1)
                .build_global()
                .unwrap();
            let k: usize = args[2].parse().unwrap();
            let lo: u64 = args[3].parse().unwrap();
            let hi: u64 = args[4].parse().unwrap();
            let v = sunflower_search::k_out_range(&f, k, lo, hi);
            let mv: Vec<String> = v
                .iter()
                .map(|(r, x)| {
                    let rm: Vec<String> =
                        r.iter().map(|&i| f.masks[i as usize].to_string()).collect();
                    format!("[{x},[{}]]", rm.join(","))
                })
                .collect();
            println!(
                "{{\"k\":{k},\"lo\":{lo},\"hi\":{hi},\"size\":{},\"moves\":[{}]}}",
                f.masks.len(),
                mv.join(",")
            );
        }
        "psearch" => {
            // profile annealing from Fultz's 49 profiles: psearch --seed S --iters N --t0 T0 --t1 T1
            let g = |k: &str, d: f64| {
                arg(&args, k)
                    .map(|s| s.parse::<f64>().unwrap())
                    .unwrap_or(d)
            };
            let p = sunflower_search::profile::h_pendant();
            for l in 0..4 {
                eprintln!("class {l}: {} traces", p.size(l));
            }
            let start = if arg(&args, "--empty").is_some() {
                vec![]
            } else {
                sunflower_search::profile::fultz_profiles()
            };
            let mut s =
                sunflower_search::profile::Search::new(&p, 6, start, g("--seed", 1.0) as u64);
            let (r, fam) = s.anneal(
                g("--iters", 2000.0) as u64,
                g("--t0", 50.0),
                g("--t1", 0.5),
                g("--log", 200.0) as u64,
            );
            let n = sunflower_search::profile::ports(&p, &fam);
            println!(
                "best rho {r:.6} rate {:.15} |profiles| {} ports {:?}",
                r.powf(1.0 / 24.0),
                fam.len(),
                n
            );
            let mut fam = fam;
            fam.sort();
            for q in &fam {
                println!("P {} {} {}", q.c, q.u, q.v);
            }
        }
        "wcnf" => {
            // weighted MaxSAT over all profiles: var x = profile x in, soft weight = round(scale * grad . size),
            // hard clauses forbid every bad triple. wcnf --scale S > file
            let scale = arg(&args, "--scale")
                .map(|s| s.parse::<f64>().unwrap())
                .unwrap_or(1000.0);
            let p = sunflower_search::profile::h_pendant();
            let fam0 = sunflower_search::profile::fultz_profiles();
            let n0 = sunflower_search::profile::ports(&p, &fam0);
            // gradient of rho at Fultz's counts: M = [[N01, N00], [N11, N10]]
            let (n00, n01, n10, n11) = (
                n0[0][0] as f64,
                n0[0][1] as f64,
                n0[1][0] as f64,
                n0[1][1] as f64,
            );
            let sd = ((n01 - n10).powi(2) + 4.0 * n00 * n11).sqrt();
            let g = [
                [n11 / sd, 0.5 + (n01 - n10) / (2.0 * sd)],
                [0.5 - (n01 - n10) / (2.0 * sd), n00 / sd],
            ];
            eprintln!("grad {g:?}");
            let mut all = Vec::new();
            for c in 0..64u32 {
                for u in 0..4u8 {
                    for v in 0..4u8 {
                        all.push(sunflower_search::profile::Profile { c, u, v });
                    }
                }
            }
            let w: Vec<u64> = all
                .iter()
                .map(|q| {
                    (scale
                        * g[(q.c & 1) as usize][((q.c >> 1) & 1) as usize]
                        * (p.size(q.u as usize) * p.size(q.v as usize)) as f64)
                        .round() as u64
                })
                .collect();
            let top: u64 = w.iter().sum::<u64>() + 1;
            let mut hard: Vec<String> = Vec::new();
            let bad = |a, b, c| sunflower_search::profile::bad(&p, 6, a, b, c);
            let n = all.len();
            for i in 0..n {
                if bad(all[i], all[i], all[i]) {
                    hard.push(format!("{top} -{} 0", i + 1));
                    continue;
                }
                for j in (i + 1)..n {
                    if bad(all[i], all[i], all[j]) || bad(all[i], all[j], all[j]) {
                        hard.push(format!("{top} -{} -{} 0", i + 1, j + 1));
                    }
                }
            }
            let mut n3 = 0u64;
            for i in 0..n {
                for j in (i + 1)..n {
                    for k in (j + 1)..n {
                        if bad(all[i], all[j], all[k]) {
                            hard.push(format!("{top} -{} -{} -{} 0", i + 1, j + 1, k + 1));
                            n3 += 1;
                        }
                    }
                }
            }
            eprintln!("vars {n} hard {} (triples {n3})", hard.len());
            let w0: u64 = fam0
                .iter()
                .map(|q| w[all.iter().position(|x| x == q).unwrap()])
                .sum();
            eprintln!("Fultz linear weight {w0}");
            println!("p wcnf {n} {} {top}", hard.len() + n);
            for h in &hard {
                println!("{h}");
            }
            for (i, &weight) in w.iter().enumerate() {
                if weight > 0 {
                    println!("{weight} {} 0", i + 1);
                }
            }
        }
        "lns" => {
            // lns --k K: every K-subset of cores refilled optimally around Fultz's profiles
            let k: usize = arg(&args, "--k").map(|s| s.parse().unwrap()).unwrap_or(2);
            let p = sunflower_search::profile::h_pendant();
            let fam = sunflower_search::profile::fultz_profiles();
            let mut imp = sunflower_search::profile::lns_cores(&p, 6, &fam, k);
            imp.sort_by(|a, b| b.0.partial_cmp(&a.0).unwrap());
            println!("k {k}: {} improving neighbourhoods", imp.len());
            for (r, f) in imp.iter().take(5) {
                println!(
                    "rho {r:.6} rate {:.15} ports {:?}",
                    r.powf(1.0 / 24.0),
                    sunflower_search::profile::ports(&p, f)
                );
            }
        }
        "drop-profile" => {
            // Fultz's block minus all sets of profile --i (index into fultz_profiles), one mask per line
            let i: usize = arg(&args, "--i").unwrap().parse().unwrap();
            let p = sunflower_search::profile::h_pendant();
            let mut fam = sunflower_search::profile::fultz_profiles();
            let q = fam.remove(i);
            eprintln!(
                "dropped profile {i}: {q:?}, {} sets",
                p.size(q.u as usize) * p.size(q.v as usize)
            );
            for m in sunflower_search::profile::expand(&p, &fam, 6, 10) {
                println!("{m}");
            }
        }
        "best-add" => {
            // best-add --masks F --cands FILE: exact best subset of addable candidates, rho vs Fultz's
            let cands: Vec<u32> = std::fs::read_to_string(arg(&args, "--cands").unwrap())
                .unwrap()
                .lines()
                .filter_map(|l| l.split_whitespace().next()?.parse().ok())
                .collect();
            let (r, s) = sunflower_search::best_addition(&f, &cands);
            let fultz = sunflower_search::rho_f64([[16010, 26421], [26421, 36634]]);
            println!(
                "cands {} best adds {} rho {r:.6} vs Fultz {fultz:.6} diff {:+.6}",
                cands.len(),
                s.len(),
                r - fultz
            );
        }
        "dump" => {
            for m in &f.masks {
                println!("{m}");
            }
        }
        _ => panic!("unknown command {cmd}"),
    }
    eprintln!("time {:.2?}", t0.elapsed());
}

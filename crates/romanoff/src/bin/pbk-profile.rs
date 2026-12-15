//! Replay the p + b^k exponent-profile upper bounds.
use romanoff::profile_v2::{build, controls, solve, Input};
use std::{env, error::Error, path::PathBuf};

const USAGE: &str = "usage: pbk-profile controls | base B LIMIT | solve B LIMIT ORDERS K [paired]
Set PBK_V1 to the v1.4.0 checkout. For controls also set PBK_CACHE to the scalar atom directory.";

fn directory(name: &str) -> Result<PathBuf, String> {
    env::var_os(name)
        .map(PathBuf::from)
        .filter(|p| p.is_dir())
        .ok_or_else(|| format!("{name} must point to an existing directory"))
}

fn parameters(base: &str, limit: &str) -> Result<(u64, usize), String> {
    let b = base
        .parse()
        .map_err(|e| format!("invalid B {base:?}: {e}"))?;
    if !matches!(b, 3 | 5 | 6 | 7 | 10) {
        return Err(format!("unsupported B {b}, expected 3, 5, 6, 7 or 10"));
    }
    let limit = limit
        .parse()
        .map_err(|e| format!("invalid LIMIT {limit:?}: {e}"))?;
    if limit == 0 {
        return Err("LIMIT must be positive".into());
    }
    Ok((b, limit))
}

fn main() {
    if let Err(e) = run() {
        eprintln!("pbk-profile: {e}");
        std::process::exit(2);
    }
}

fn run() -> Result<(), Box<dyn Error>> {
    rayon::ThreadPoolBuilder::new()
        .num_threads(2)
        .build_global()?;
    let args: Vec<_> = env::args_os()
        .skip(1)
        .map(|arg| arg.into_string().map_err(|_| "argument is not valid UTF-8"))
        .collect::<Result<_, _>>()?;
    match args.first().map(String::as_str) {
        Some("controls") if args.len() == 1 => {
            controls(&directory("PBK_V1")?, &directory("PBK_CACHE")?)?;
        }
        Some("base") if args.len() == 3 => {
            let (b, limit) = parameters(&args[1], &args[2])?;
            let input = Input::load(&directory("PBK_V1")?, b)?;
            build(&input, limit);
        }
        Some("solve") if args.len() == 5 || (args.len() == 6 && args[5] == "paired") => {
            let (b, limit) = parameters(&args[1], &args[2])?;
            let orders = args[3]
                .split(',')
                .map(|s| {
                    s.parse()
                        .map_err(|e| format!("invalid ORDERS entry {s:?}: {e}"))
                })
                .collect::<Result<Vec<_>, _>>()?;
            let k = args[4]
                .parse()
                .map_err(|e| format!("invalid K {:?}: {e}", args[4]))?;
            if !(1..=17).contains(&k) {
                return Err("K must be between 1 and 17".into());
            }
            let paired = args.len() == 6;
            let input = Input::load(&directory("PBK_V1")?, b)?;
            let result = solve(&input, limit, &orders, k, paired)?;
            println!("b={b} m=12 orders={orders:?} paired={paired} limit={limit} K={k} scalar_up=0.{:012} upper=0.{:012} ceil=0.{:08} pairs={}",
                result.scalar_up, result.upper, result.ceil, result.pairs);
        }
        Some("--help" | "-h") if args.len() == 1 => println!("{USAGE}"),
        _ => return Err(USAGE.into()),
    }
    Ok(())
}

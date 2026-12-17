use clap::Parser;
use pfib::{try_parse, Plan, DEFAULT};
#[derive(Parser)]
enum Cmd {
    Upper {
        #[arg(long,default_value=DEFAULT)]
        primes: String,
    },
    Count {
        #[arg(long, value_parser=parse_x)]
        x: usize,
    },
    Sweep,
    Check,
    Piece {
        primes: String,
        lo: usize,
        hi: usize,
    },
}
fn parse_x(x: &str) -> Result<usize, String> {
    let (n, e) = x.split_once('e').unwrap_or((x, "0"));
    let n = n.parse::<usize>().map_err(|_| {
        "expected a nonnegative integer fitting usize, optionally followed by e and an exponent"
    })?;
    let e = e
        .parse::<u32>()
        .map_err(|_| "expected a nonnegative exponent fitting u32")?;
    // Bound the two sieve bitsets to 1 GiB combined.
    10usize
        .checked_pow(e)
        .and_then(|scale| n.checked_mul(scale))
        .filter(|&x| x <= u32::MAX as usize)
        .ok_or_else(|| "sieve limit too large (maximum 4294967295)".into())
}
fn main() -> Result<(), String> {
    match Cmd::parse() {
        Cmd::Upper { primes } => println!("{}", Plan::try_new(try_parse(&primes)?)?.upper()),
        Cmd::Check => {
            pfib::check();
            println!("PASS");
        }
        Cmd::Count { x } => pfib::sieve(x),
        Cmd::Piece { primes, lo, hi } => {
            let plan = Plan::try_new(try_parse(&primes)?)?;
            if lo >= hi || hi > plan.size() {
                return Err(format!("expected 0 <= lo < hi <= {}", plan.size()));
            }
            println!("{}", serde_json::to_string(&plan.piece(lo, hi)).unwrap());
        }
        Cmd::Sweep => {
            for suffix in ["", ",13", ",47", ",107", ",13,47"] {
                let start = std::time::Instant::now();
                let s = Plan::try_new(try_parse(&format!("{DEFAULT}{suffix}"))?)?.upper();
                println!("{s} wall={:.3}s", start.elapsed().as_secs_f64());
            }
        }
    }
    Ok(())
}

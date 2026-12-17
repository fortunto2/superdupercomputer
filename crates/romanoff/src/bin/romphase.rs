use num_bigint::BigInt;
use num_rational::BigRational as Rat;
use romanoff::phase::{self, Control};
use std::{env, path::Path, process::ExitCode};

fn display(label: &str, r: &Rat, upper: bool) {
    let scaled = r * BigInt::from(10u64.pow(18));
    let n = if upper { scaled.ceil() } else { scaled.floor() }.to_integer();
    println!(
        "{label} = {r} ({} 0.{n:018})",
        if upper { "<=" } else { ">=" }
    );
}

fn run() -> Result<bool, String> {
    const USAGE: &str = "usage: romphase --data DIR [--grid 16..131072] [--no-joint] [--control drop331|inflate-joint]";
    let mut args = env::args().skip(1);
    let (mut dir, mut grid, mut control) = (None, None, None);
    let mut joint = true;
    while let Some(flag) = args.next() {
        if flag == "--no-joint" && joint {
            joint = false;
            continue;
        }
        let v = args.next().ok_or(USAGE)?;
        match flag.as_str() {
            "--data" if dir.is_none() && !v.is_empty() && !v.starts_with("--") => dir = Some(v),
            "--grid" if grid.is_none() && v.bytes().all(|c| c.is_ascii_digit()) => {
                grid = Some(
                    v.parse::<usize>()
                        .ok()
                        .filter(|g| (16..=131072).contains(g))
                        .ok_or(USAGE)?,
                );
            }
            "--control"
                if control.is_none() && matches!(v.as_str(), "drop331" | "inflate-joint") =>
            {
                control = Some(if v == "drop331" {
                    Control::Drop331
                } else {
                    Control::InflateJoint
                })
            }
            _ => return Err(USAGE.into()),
        }
    }
    let inflate = control == Some(Control::InflateJoint);
    if inflate && !joint {
        return Err(USAGE.into());
    }
    let dir = Path::new(dir.as_deref().ok_or(USAGE)?);
    phase::check(dir, grid.unwrap_or(32768), joint, control, display)
}

fn main() -> ExitCode {
    match run() {
        Ok(true) => {
            println!("PASS");
            ExitCode::SUCCESS
        }
        Ok(false) => {
            println!("FAIL");
            ExitCode::FAILURE
        }
        Err(e) => {
            eprintln!("{e}");
            ExitCode::from(2)
        }
    }
}

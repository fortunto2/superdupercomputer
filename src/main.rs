//! duper: a generic compute pool (DESIGN.md). `serve` on the coordinator, `work` on every machine.
use clap::{Parser, Subcommand};
use duper::policy;
use std::path::PathBuf;

#[cfg(unix)]
mod install;
mod serve;
mod top;
#[cfg(unix)]
mod work;

#[derive(Parser)]
#[command(
    version,
    about = "Generic compute pool: coordinator (serve) and worker (work)"
)]
struct Cli {
    #[command(subcommand)]
    cmd: Cmd,
}

#[derive(Subcommand)]
enum Cmd {
    /// Coordinator: blob store, job queue with leases, worker registry, GET /status
    Serve {
        /// address to listen on (0.0.0.0:8713 to accept workers from the LAN)
        #[arg(long, default_value = "127.0.0.1:8713")]
        listen: String,
        /// state directory (blobs, problems, queued jobs, unacked results)
        #[arg(long)]
        dir: PathBuf,
        /// token file (else DUPER_TOKEN)
        #[arg(long)]
        token_file: Option<PathBuf>,
        /// a leased job whose worker is silent this long goes back to the queue
        #[arg(long, default_value_t = 120)]
        lease_s: u64,
    },
    /// Worker: lease jobs from the coordinator and run them under the power policy
    Work {
        /// coordinator URL, e.g. http://192.0.2.10:8713
        #[arg(long)]
        server: String,
        /// shared pool token (else DUPER_TOKEN or --token-file)
        #[arg(long)]
        token: Option<String>,
        #[arg(long)]
        token_file: Option<PathBuf>,
        /// name on the dashboard (default: host name)
        #[arg(long)]
        name: Option<String>,
        /// jobs at once (default: all hardware threads)
        #[arg(long)]
        slots: Option<usize>,
        /// cache dir for binaries, inputs and the outbox (default ~/.cache/duper)
        #[arg(long)]
        cache: Option<PathBuf>,
        /// minutes without keyboard/mouse input before jobs run; 0 = ignore the user
        #[arg(long, default_value_t = 10)]
        idle: u64,
        /// while the user is active run at background priority instead of pausing
        #[arg(long)]
        busy_low: bool,
        /// home router MAC: elsewhere the jobs pause (laptops on a trip)
        #[arg(long)]
        home_gw: Option<String>,
        /// fixed mode: full|ac-low|busy|heat|battery|elsewhere (servers, tests)
        #[arg(long)]
        force: Option<String>,
        #[arg(long, default_value_t = 30)]
        poll: u64,
        /// paused longer than this (s): jobs are killed and released to other machines
        #[arg(long, default_value_t = 600)]
        release_after: u64,
        /// exit after this many idle seconds (tests); 0 = run forever
        #[arg(long, default_value_t = 0)]
        exit_idle: u64,
    },
    /// Make this machine a worker that starts at boot (sudo): LaunchDaemon on macOS, systemd unit on Linux.
    /// Copies this binary and the token into --dir, runs as the sudo user, restarts on exit.
    Install {
        #[arg(long)]
        server: String,
        #[arg(long)]
        token_file: PathBuf,
        /// worker directory (binary, token, cache, worker.log); default ~/duper of the sudo user
        #[arg(long)]
        dir: Option<PathBuf>,
        /// home router MAC, written to cache/config.json (changeable later without root)
        #[arg(long)]
        home_gw: Option<String>,
        /// remove the service instead
        #[arg(long)]
        uninstall: bool,
        /// further `duper work` flags, after --, e.g. -- --slots 6 --idle 10
        #[arg(last = true)]
        work: Vec<String>,
    },
    /// Print the coordinator's /status JSON
    Status {
        #[arg(long)]
        server: String,
        #[arg(long)]
        token_file: Option<PathBuf>,
    },
    /// Stop a problem now: drop its queued jobs and kill its running ones on every worker (within one beat, 30 s)
    Stop {
        #[arg(long)]
        server: String,
        #[arg(long)]
        token_file: Option<PathBuf>,
        /// the problem to stop, as `duper status` lists it
        problem: String,
        /// only the jobs with this label (e.g. one cell of the search)
        #[arg(long)]
        label: Option<String>,
    },
    /// Name a campaign for the dashboard: a problem, or one label of it (e.g. "C45 lower: R0 tail X=1e10")
    Title {
        #[arg(long)]
        server: String,
        #[arg(long)]
        token_file: Option<PathBuf>,
        problem: String,
        /// the label (as `duper status` lists it); omit to title the whole problem
        #[arg(long)]
        label: Option<String>,
        /// the title; "" clears it
        title: String,
    },
    /// The coordinator's /status as a live terminal dashboard (Ctrl-C to quit)
    Top {
        #[arg(long)]
        server: String,
        #[arg(long)]
        token_file: Option<PathBuf>,
        /// seconds between refreshes
        #[arg(long, default_value_t = 5)]
        every: u64,
        /// print once and exit (no screen clearing, no colours unless a terminal)
        #[arg(long)]
        once: bool,
    },
    /// Print this machine's power mode and why (the worker's policy, no coordinator needed)
    Mode {
        #[arg(long, default_value_t = 10)]
        idle: u64,
        #[arg(long)]
        busy_low: bool,
        #[arg(long)]
        home_gw: Option<String>,
    },
}

fn die(s: String) -> ! {
    eprintln!("duper: {s}");
    std::process::exit(2)
}

fn hostname() -> String {
    std::process::Command::new("hostname")
        .arg("-s")
        .output()
        .ok()
        .map(|o| String::from_utf8_lossy(&o.stdout).trim().to_string())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| "worker".into())
}

fn pcfg(idle: u64, busy_low: bool, home_gw: Option<String>, force: Option<String>) -> policy::Cfg {
    policy::Cfg {
        idle_min: idle,
        // Under WSL a lower priority inside the Linux VM does not yield to Windows programs (the VM's vCPUs run at
        // normal priority on the host): a user at the keyboard of a home Windows machine still had all its threads busy (13 Dec 2026). There,
        // an active user pauses the jobs instead.
        busy_low: busy_low && !policy::is_wsl(),
        home_gw: home_gw.map(|m| policy::norm_mac(&m)),
        force: force
            .map(|f| policy::Mode::parse(&f).unwrap_or_else(|| die(format!("unknown mode {f}")))),
    }
}

fn main() {
    match Cli::parse().cmd {
        Cmd::Serve {
            listen,
            dir,
            token_file,
            lease_s,
        } => {
            let t = duper::token(token_file.as_deref()).unwrap_or_else(|e| die(e));
            serve::run(&listen, &dir, t, lease_s)
        }
        #[cfg(unix)]
        Cmd::Work {
            server,
            token,
            token_file,
            name,
            slots,
            cache,
            idle,
            busy_low,
            home_gw,
            force,
            poll,
            release_after,
            exit_idle,
        } => {
            let token = token
                .map(Ok)
                .unwrap_or_else(|| duper::token(token_file.as_deref()))
                .unwrap_or_else(|e| die(e));
            let cache = cache.unwrap_or_else(|| {
                PathBuf::from(std::env::var("HOME").unwrap_or(".".into())).join(".cache/duper")
            });
            // absolute: jobs run with their scratch dir as cwd, so a relative cache would make `{bin}` unfindable
            // (seen 2026-12-13: `--cache ./cache` -> every job "spawn: No such file or directory", checks passing)
            let _ = std::fs::create_dir_all(&cache);
            let cache = std::path::absolute(&cache).unwrap_or(cache);
            work::run(work::Cfg {
                server,
                token,
                name: name.unwrap_or_else(hostname),
                slots: slots.unwrap_or_else(|| {
                    std::thread::available_parallelism()
                        .map(|x| x.get())
                        .unwrap_or(1)
                }),
                cache,
                policy: pcfg(idle, busy_low, home_gw, force),
                poll_s: poll,
                release_after_s: release_after,
                exit_idle_s: exit_idle,
            })
        }
        #[cfg(unix)]
        Cmd::Install {
            server,
            token_file,
            dir,
            home_gw,
            uninstall,
            work,
        } => install::run(install::Opts {
            dir,
            server,
            token_file,
            work_args: work,
            home_gw,
            uninstall,
        })
        .unwrap_or_else(|e| die(e)),
        #[cfg(not(unix))]
        Cmd::Install { .. } => die("install runs on macOS and Linux".into()),
        #[cfg(not(unix))]
        Cmd::Work { .. } => die("the worker runs on macOS and Linux (Windows: under WSL)".into()),
        Cmd::Status { server, token_file } => {
            let t = duper::token(token_file.as_deref()).unwrap_or_else(|e| die(e));
            match duper::Client::new(&server, &t).status() {
                Ok(v) => println!("{}", serde_json::to_string_pretty(&v).unwrap()),
                Err(e) => die(e),
            }
        }
        Cmd::Stop {
            server,
            token_file,
            problem,
            label,
        } => {
            let t = duper::token(token_file.as_deref()).unwrap_or_else(|e| die(e));
            match duper::Client::new(&server, &t).stop(&problem, label.as_deref()) {
                Ok((n, r)) => println!(
                    "{problem}: {n} jobs stopped ({r} running, killed on the workers' next beat)"
                ),
                Err(e) => die(e),
            }
        }
        Cmd::Title {
            server,
            token_file,
            problem,
            label,
            title,
        } => {
            let t = duper::token(token_file.as_deref()).unwrap_or_else(|e| die(e));
            match duper::Client::new(&server, &t).title(&problem, label.as_deref(), &title) {
                Ok(()) => println!(
                    "{problem}{}: \"{title}\"",
                    label.map(|l| format!(" / {l}")).unwrap_or_default()
                ),
                Err(e) => die(e),
            }
        }
        Cmd::Top {
            server,
            token_file,
            every,
            once,
        } => {
            use std::io::IsTerminal;
            let t = duper::token(token_file.as_deref()).unwrap_or_else(|e| die(e));
            let c = duper::Client::new(&server, &t);
            let tty = std::io::stdout().is_terminal();
            let mut rate = top::Rate::new();
            loop {
                let screen = match c.status() {
                    Ok(s) => {
                        let r = rate.push(duper::now_s(), top::total_done(&s));
                        top::render(&s, r, tty)
                    }
                    Err(e) if once => die(e),
                    Err(e) => format!("{server}: {e}\n"),
                };
                if once {
                    print!("{screen}");
                    break;
                }
                print!("\x1b[H\x1b[2J{screen}");
                let _ = std::io::Write::flush(&mut std::io::stdout());
                std::thread::sleep(std::time::Duration::from_secs(every.max(1)));
            }
        }
        Cmd::Mode {
            idle,
            busy_low,
            home_gw,
        } => {
            let mut p = policy::Policy::new(pcfg(idle, busy_low, home_gw, None));
            let pr = policy::probe();
            let (m, d) = p.decide(&pr);
            #[cfg(unix)]
            let (m, d) = {
                let mem = duper::res::mem();
                let disk = duper::res::disk_free_mb(std::path::Path::new("/"));
                let (g, gd) = policy::guard(m, mem.ram_mb, mem.avail_mb, 0, disk);
                (g, format!("{d} {gd}"))
            };
            println!(
                "mode={} {d}  gw_mac={}",
                m.name(),
                pr.gw_mac.unwrap_or("?".into())
            );
        }
    }
}

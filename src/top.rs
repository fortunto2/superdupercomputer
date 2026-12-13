//! `duper top`: the coordinator's /status as a terminal dashboard (three tiles, the machines, the queue).
//! Rendering is a pure function of the status JSON, so it is tested without a coordinator.
use serde_json::Value;
use std::collections::VecDeque;
use std::fmt::Write;

/// Jobs per hour, measured by `top` itself from the workers' done totals over the last `WINDOW_S`.
pub struct Rate {
    seen: VecDeque<(f64, u64)>,
}

const WINDOW_S: f64 = 600.0;

impl Rate {
    pub fn new() -> Self {
        Self {
            seen: VecDeque::new(),
        }
    }
    pub fn push(&mut self, now: f64, done: u64) -> Option<f64> {
        self.seen.push_back((now, done));
        while self.seen.len() > 2 && now - self.seen[0].0 > WINDOW_S {
            self.seen.pop_front();
        }
        let (t0, d0) = self.seen[0];
        (now - t0 >= 1.0).then(|| done.saturating_sub(d0) as f64 / (now - t0) * 3600.0)
    }
}

pub fn total_done(s: &Value) -> u64 {
    workers(s).iter().map(|w| u(w, "done")).sum()
}

fn workers(s: &Value) -> Vec<&Value> {
    s["workers"]
        .as_array()
        .map(|a| a.iter().collect())
        .unwrap_or_default()
}

fn u(v: &Value, k: &str) -> u64 {
    v[k].as_u64().unwrap_or(0)
}

struct Paint(bool);

impl Paint {
    fn c(&self, code: &str, s: &str) -> String {
        if self.0 {
            format!("\x1b[{code}m{s}\x1b[0m")
        } else {
            s.to_string()
        }
    }
}

fn ago(s: u64) -> String {
    match s {
        0..=119 => format!("{s} s"),
        120..=7199 => format!("{} min", s / 60),
        _ => format!("{} h", s / 3600),
    }
}

fn bar(frac: f64, width: usize) -> String {
    let n = ((frac.clamp(0.0, 1.0) * width as f64).round()) as usize;
    format!("{}{}", "█".repeat(n), "░".repeat(width - n))
}

/// `rate`: jobs/h, if measured. `color`: ANSI colours (a terminal).
pub fn render(s: &Value, rate: Option<f64>, color: bool) -> String {
    let p = Paint(color);
    let lease_s = s["lease_s"].as_u64().unwrap_or(120);
    let ws = workers(s);
    let live = |w: &Value| w["seen_s"].as_u64().is_some_and(|x| x <= 3 * lease_s);
    let probs: Vec<(&String, &Value)> = s["problems"]
        .as_object()
        .map(|m| m.iter().collect())
        .unwrap_or_default();
    let queued: u64 = probs.iter().map(|(_, v)| u(v, "queued")).sum();
    let leased: u64 = probs.iter().map(|(_, v)| u(v, "leased")).sum();
    let done = total_done(s);
    let left = queued + leased;
    let (slots, busy) = ws
        .iter()
        .filter(|w| live(w))
        .fold((0, 0), |(a, b), w| (a + u(w, "slots"), b + u(w, "leased")));
    let frac = if done + left == 0 {
        0.0
    } else {
        done as f64 / (done + left) as f64
    };

    let mut o = String::new();
    let _ = writeln!(
        o,
        "{}  {}  up {}",
        p.c("1", "SuperDuperComputer"),
        s["version"].as_str().unwrap_or("?"),
        ago(u(s, "up_s"))
    );
    let _ = writeln!(o);
    let speed = match rate {
        Some(r) if r > 0.0 => format!(
            "{} jobs/h · ~{} left",
            if r >= 10.0 {
                format!("{r:.0}")
            } else {
                format!("{r:.1}")
            },
            ago((left as f64 / r * 3600.0) as u64)
        ),
        Some(_) => "0 jobs/h".into(),
        None => "measuring…".into(),
    };
    let _ = writeln!(
        o,
        "{} {:>4.0}%  {}  {done} of {} jobs",
        p.c("1;32", "DONE     "),
        frac * 100.0,
        p.c("32", &bar(frac, 20)),
        done + left
    );
    let _ = writeln!(
        o,
        "{} {} of {}  ·  {busy} of {slots} slots busy",
        p.c("1;34", "COMPUTERS"),
        ws.iter().filter(|w| live(w)).count(),
        ws.len()
    );
    let _ = writeln!(o, "{} {speed}", p.c("1;35", "SPEED    "));
    let _ = writeln!(o);

    let _ = writeln!(
        o,
        "{}",
        p.c(
            "2",
            &format!(
                "{:<22} {:<16} {:<10} {:>7} {:>7} {:>7} {:>7}",
                "worker", "platform", "mode", "jobs", "done", "CPU-h", "seen"
            )
        )
    );
    let mut sorted = ws.clone();
    sorted.sort_by_key(|w| w["name"].as_str().unwrap_or("").to_string());
    for w in sorted {
        let mode = w["mode"].as_str().unwrap_or("?");
        let mode_c = match mode {
            "full" => "32",
            "ac-low" | "low-mem" | "low-disk" => "33",
            _ => "31",
        };
        let row_live = live(w);
        let line = format!(
            "{:<22} {:<16} {} {:>7} {:>7} {:>7.1} {:>7}",
            w["name"].as_str().unwrap_or("?"),
            w["platform"].as_str().unwrap_or("?"),
            if row_live {
                p.c(mode_c, &format!("{mode:<10}"))
            } else {
                format!("{mode:<10}")
            },
            format!("{}/{}", u(w, "leased"), u(w, "slots")),
            u(w, "done"),
            w["cpu_s"].as_f64().unwrap_or(0.0) / 3600.0,
            w["seen_s"].as_u64().map_or("-".into(), ago)
        );
        let _ = writeln!(o, "{}", if row_live { line } else { p.c("2", &line) });
    }
    let _ = writeln!(o);

    for (id, v) in probs {
        let _ = writeln!(
            o,
            "{} {}: {} queued, {} running, {} unacked",
            p.c("1", "queue"),
            id,
            u(v, "queued"),
            u(v, "leased"),
            u(v, "unacked")
        );
        if let Some(labels) = v["labels"].as_object() {
            for (l, c) in labels.iter().filter(|(l, _)| !l.is_empty()) {
                let held = u(c, "held");
                let _ = writeln!(
                    o,
                    "  {:<30} {:>6} queued {:>5} running{}",
                    l,
                    u(c, "queued"),
                    u(c, "leased"),
                    if held > 0 {
                        format!("  {held} waiting for a bigger machine")
                    } else {
                        String::new()
                    }
                );
            }
        }
    }
    o
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample() -> Value {
        serde_json::json!({
        "version": "0.1.0", "up_s": 3700, "lease_s": 120,
        "problems": {"primes": {"queued": 30, "leased": 4, "unacked": 1,
            "labels": {"n=1e8": {"queued": 30, "leased": 4, "held": 2}}}},
        "workers": [
            {"name": "w1", "platform": "macos-aarch64", "mode": "full", "slots": 2, "leased": 2,
             "done": 50, "cpu_s": 7200.0, "seen_s": 5},
            {"name": "w2", "platform": "linux-x86_64", "mode": "busy", "slots": 2, "leased": 2,
             "done": 16, "cpu_s": 1800.0, "seen_s": 9},
            {"name": "old", "platform": "linux-x86_64", "mode": "full", "slots": 8, "leased": 0,
             "done": 0, "cpu_s": 0.0, "seen_s": 4000}
        ]})
    }

    #[test]
    fn tiles_and_rows() {
        let t = render(&sample(), Some(33.0), false);
        assert!(t.contains("66%"), "{t}"); // 66 done of 66 + 34 left
        assert!(t.contains("66 of 100 jobs"), "{t}");
        assert!(t.contains("2 of 3  ·  4 of 4 slots busy"), "{t}"); // "old" is stale
        assert!(t.contains("33 jobs/h · ~61 min left"), "{t}");
        assert!(t.contains("2.0"), "{t}"); // w1 CPU-h
        assert!(t.contains("2 waiting for a bigger machine"), "{t}");
        assert!(!t.contains('\x1b'));
    }

    #[test]
    fn rate_over_window() {
        let mut r = Rate::new();
        assert_eq!(r.push(0.0, 10), None);
        assert_eq!(r.push(360.0, 16), Some(60.0));
    }
}

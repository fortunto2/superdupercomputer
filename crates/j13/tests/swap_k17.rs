//! The swap heat bath finds tight K17 graphs (n 17, m 13, tau 7), the same ones on 1 and 4 threads.
use j13nn::domain::hypergraph::{Hypergraph, Triple};
use serde_json::Value;
use std::{path::Path, process::Command};

fn run(extra: &[&str]) -> (Value, Vec<Value>) {
    let output = Command::new(env!("CARGO_BIN_EXE_j13nn-cli"))
        .current_dir(Path::new(env!("CARGO_MANIFEST_DIR")))
        .args(
            "--mode swap --n 17 --m 13 --steps 40 --temp 0.02 --seed 5 --chains 4 --budget 240"
                .split(' '),
        )
        .args(extra)
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let events = String::from_utf8(output.stderr)
        .unwrap()
        .lines()
        .map(|s| serde_json::from_str(s).unwrap())
        .collect();
    (serde_json::from_slice(&output.stdout).unwrap(), events)
}
fn hits(events: &[Value]) -> Vec<(u64, u64, Vec<Triple>)> {
    let mut rows: Vec<_> = events
        .iter()
        .filter(|r| r["event"] == "tight_hit")
        .map(|r| {
            let edges = serde_json::from_value(r["edges"].clone()).unwrap();
            (
                r["chain"].as_u64().unwrap(),
                r["restart"].as_u64().unwrap(),
                edges,
            )
        })
        .collect();
    rows.sort();
    rows
}
#[test]
fn tight_k17_found_and_thread_count_does_not_change_them() {
    let (serial, s) = run(&["--restarts", "25", "--threads", "1"]);
    let (parallel, p) = run(&["--restarts", "25", "--threads", "4"]);
    assert_eq!(serial["restarts"], 100);
    assert_eq!(hits(&s), hits(&p));
    assert_eq!(serial["hits"], parallel["hits"]);
    // Python --mode swap: 397 tight of 534 restarts at these settings
    assert!(hits(&s).len() >= 50, "{} tight of 100", hits(&s).len());
    for (_, _, edges) in hits(&s) {
        let mut g = Hypergraph::empty(17);
        for t in edges {
            assert!(g.try_add(t), "not linear, degree > 4 or F7");
        }
        let score = g.score();
        assert_eq!(
            (g.edges().len(), score.tau, score.components, score.used),
            (13, 7, 1, 17)
        );
    }
}
#[test]
fn stop_on_tight_ends_the_run_at_the_first_hit() {
    let (summary, events) = run(&["--threads", "1", "--stop-on-tight"]);
    assert_eq!(summary["hits"], 1);
    assert_eq!(hits(&events).len(), 1);
}

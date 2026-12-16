use j13nn::domain::hypergraph::{Hypergraph, Triple};
use serde_json::Value;
use std::{path::Path, process::Command};

fn run(extra: &[&str]) -> (Value, Vec<Value>) {
    let output = Command::new(env!("CARGO_BIN_EXE_j13nn-cli"))
        .current_dir(Path::new(env!("CARGO_MANIFEST_DIR")))
        .args([
            "--mode",
            "lns",
            "--n",
            "17",
            "--m",
            "13",
            "--seed",
            "3",
            "--cond",
            "0.43",
            "--model",
            "fixtures/cram_x17.json",
            "--beta",
            "4",
            "--steps",
            "800",
            "--cands",
            "4",
            "--chains",
            "4",
            "--restarts",
            "2",
            "--budget",
            "240",
        ])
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
#[test]
fn held_out_k17_and_independent_streams() {
    let extract = |events: &[Value]| {
        let mut rows: Vec<_> = events
            .iter()
            .filter(|r| r["event"] == "restart_finished")
            .map(|r| {
                (
                    r["chain"].as_u64().unwrap(),
                    r["restart"].as_u64().unwrap(),
                    r["edges"].clone(),
                )
            })
            .collect();
        rows.sort_by_key(|r| (r.0, r.1));
        rows
    };
    let (serial, s) = run(&["--threads", "1"]);
    let (parallel, p) = run(&["--threads", "4"]);
    assert_eq!(extract(&s), extract(&p));
    assert_eq!(serial["restarts"], 8);
    assert_eq!(serial["hits"], parallel["hits"]);
    assert!(serial["hits"].as_u64().unwrap() >= 4);
    for e in p.iter().filter(|r| r["event"] == "tight_hit") {
        let mut g = Hypergraph::empty(17);
        for t in serde_json::from_value::<Vec<Triple>>(e["edges"].clone()).unwrap() {
            assert!(g.try_add(t));
        }
        assert_eq!(g.edges().len(), 13);
        assert!(g
            .score()
            .tight(j13nn::domain::hypergraph::Cell { n: 17, m: 13 }));
    }
}
#[test]
fn stop_on_tight_returns_short_restart() {
    let (summary, events) = run(&["--threads", "1", "--stop-on-tight"]);
    let hit = events.iter().find(|r| r["event"] == "tight_hit").unwrap();
    assert_eq!(summary["hits"], 1);
    assert!(hit["steps"].as_u64().unwrap() < 800);
}

#[test]
fn rejects_f7_start_before_scoring() {
    use j13nn::{domain::hypergraph::Cell, search::ils::distinct_best};

    let start = vec![[0, 1, 2], [0, 3, 4], [0, 5, 6], [1, 3, 5], [2, 4, 6]];
    assert!(Hypergraph::from_edges(7, &start).is_ok());
    let (elite, seen) = distinct_best(Cell { n: 7, m: 5 }, &[start], 1);
    assert!(elite.is_empty() && seen.is_empty());
}

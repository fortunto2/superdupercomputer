//! PyO3: the star move, the double star, star polish, class key and ILS.
use super::{bad, graph, triples, tuple, Tuple};
use crate::domain::{
    hypergraph::{Cell, Triple},
    star::{star_move as best_star, StarLimits},
    star2::double_star as best_double,
};
use crate::search::{
    canon,
    ils::{self as search_ils, star_polish as polish, Found, IlsConfig, IlsSink},
    swap::SwapConfig,
};
use pyo3::{prelude::*, types::PyDict};
use std::sync::Mutex;

fn limits(covers: usize, nodes: u64, incumbent: bool, connected: bool) -> StarLimits {
    StarLimits {
        covers,
        nodes,
        incumbent,
        connected,
    }
}
fn edge_list(edges: &[Triple]) -> Vec<Tuple> {
    edges.iter().copied().map(tuple).collect()
}

/// The best F7-free star of v (exact branch and bound over d disjoint pairs, fewest surviving
/// minimum covers of G - v). Returns None when v has no edge or no admissible star; else a dict
/// with v, tau_h, covers, exact, survivors, pairs, edges (G'), nodes.
#[pyfunction]
#[pyo3(signature = (edges, n, v, covers=65536, nodes=20_000_000, incumbent=true, connected=true))]
#[allow(clippy::too_many_arguments)]
fn star_move<'py>(
    py: Python<'py>,
    edges: &Bound<'py, PyAny>,
    n: usize,
    v: usize,
    covers: usize,
    nodes: u64,
    incumbent: bool,
    connected: bool,
) -> PyResult<Option<Bound<'py, PyDict>>> {
    let g = graph(edges, n)?;
    if v >= n {
        return Err(bad("v outside 0..n"));
    }
    let lim = limits(covers, nodes, incumbent, connected);
    let Some(s) = py.detach(|| best_star(&g, v, lim)) else {
        return Ok(None);
    };
    let d = PyDict::new(py);
    d.set_item("v", s.v)?;
    d.set_item("tau_h", s.tau_h)?;
    d.set_item("covers", s.covers)?;
    d.set_item("exact", s.exact)?;
    d.set_item("survivors", s.survivors)?;
    d.set_item(
        "pairs",
        s.pairs.iter().map(|&[a, b]| (a, b)).collect::<Vec<_>>(),
    )?;
    d.set_item("edges", edge_list(&s.edges))?;
    d.set_item("nodes", s.nodes)?;
    Ok(Some(d))
}

/// The best F7-free re-attachment of both v and w (exact; fewest covers of G' of size goal - 1,
/// degrees and the shared edge kept). None when tau(G - v - w) < goal - 2, v or w has no edge, or
/// no admissible re-attachment exists; else a dict with v, w, tau_h, goal, items, exact,
/// survivors, shared, v_pairs, w_pairs, edges (G'), nodes.
#[pyfunction]
#[pyo3(signature = (edges, n, v, w, goal, covers=262144, nodes=20_000_000, incumbent=true, connected=true))]
#[allow(clippy::too_many_arguments)]
fn double_star<'py>(
    py: Python<'py>,
    edges: &Bound<'py, PyAny>,
    n: usize,
    v: usize,
    w: usize,
    goal: usize,
    covers: usize,
    nodes: u64,
    incumbent: bool,
    connected: bool,
) -> PyResult<Option<Bound<'py, PyDict>>> {
    let g = graph(edges, n)?;
    if v >= n || w >= n || v == w || goal < 2 {
        return Err(bad("need v != w in 0..n and goal >= 2"));
    }
    let lim = limits(covers, nodes, incumbent, connected);
    let Some(s) = py.detach(|| best_double(&g, v, w, goal, lim)) else {
        return Ok(None);
    };
    let pairs = |p: &[[usize; 2]]| p.iter().map(|&[a, b]| (a, b)).collect::<Vec<_>>();
    let d = PyDict::new(py);
    d.set_item("v", s.v)?;
    d.set_item("w", s.w)?;
    d.set_item("tau_h", s.tau_h)?;
    d.set_item("goal", s.goal)?;
    d.set_item("items", s.items)?;
    d.set_item("exact", s.exact)?;
    d.set_item("survivors", s.survivors)?;
    d.set_item("shared", s.shared)?;
    d.set_item("v_pairs", pairs(&s.v_pairs))?;
    d.set_item("w_pairs", pairs(&s.w_pairs))?;
    d.set_item("edges", edge_list(&s.edges))?;
    d.set_item("nodes", s.nodes)?;
    Ok(Some(d))
}

/// Best star move over all vertices while it raises the score. Returns a dict with score,
/// edges, deficiency (fewest survivors over v with tau(G - v) = target - 1, or None), moves, exact.
#[pyfunction]
#[pyo3(signature = (edges, n, covers=65536, nodes=20_000_000))]
fn star_polish<'py>(
    py: Python<'py>,
    edges: &Bound<'py, PyAny>,
    n: usize,
    covers: usize,
    nodes: u64,
) -> PyResult<Bound<'py, PyDict>> {
    let g = graph(edges, n)?;
    let cell = Cell {
        n,
        m: g.edges().len(),
    };
    let p = py.detach(|| {
        let score = g.score();
        polish(g, score, cell, limits(covers, nodes, true, true))
    });
    let d = PyDict::new(py);
    d.set_item("score", p.score.value)?;
    d.set_item("tau", p.score.tau)?;
    d.set_item("edges", edge_list(p.graph.edges()))?;
    d.set_item("deficiency", p.deficiency)?;
    d.set_item("moves", p.moves)?;
    d.set_item("exact", p.exact)?;
    Ok(d)
}

/// Class key (colour refinement + depth-1 individualisation hash, tau, minimum covers, degree
/// counts) as a string: equal for isomorphic graphs.
#[pyfunction]
fn class_key(edges: &Bound<'_, PyAny>, n: usize) -> PyResult<String> {
    Ok(canon::class_key(&graph(edges, n)?).to_string())
}

struct Collect(Vec<(f64, Vec<Triple>, Option<u32>)>);
impl IlsSink for Collect {
    fn found(&mut self, f: &Found) -> std::io::Result<()> {
        self.0.push((f.score.value, f.edges.clone(), f.deficiency));
        Ok(())
    }
}

/// Iterated local search on the Rust kernel from the given start graphs. Returns (summary dict, new
/// classes as (score, edges, deficiency)).
#[pyfunction]
#[pyo3(signature = (starts, n, m, budget, seed=0, elite=20, kick=3, steps=300, temp=0.02, ecap=1024, star=false, threads=1, runs=None))]
#[allow(clippy::too_many_arguments, clippy::type_complexity)]
fn ils<'py>(
    py: Python<'py>,
    starts: &Bound<'py, PyAny>,
    n: usize,
    m: usize,
    budget: f64,
    seed: u64,
    elite: usize,
    kick: usize,
    steps: usize,
    temp: f64,
    ecap: u32,
    star: bool,
    threads: usize,
    runs: Option<usize>,
) -> PyResult<(Bound<'py, PyDict>, Vec<(f64, Vec<Tuple>, Option<u32>)>)> {
    let graphs = starts
        .try_iter()?
        .map(|e| triples(&e?))
        .collect::<PyResult<Vec<_>>>()?;
    let cell = Cell { n, m };
    let cfg = IlsConfig {
        swap: SwapConfig {
            cell,
            steps,
            temp,
            ecap: ecap.max(1),
        },
        elite,
        kick,
        star,
        limits: StarLimits::default(),
        budget,
        threads,
        seed,
        stop_on_tight: true,
        runs,
    };
    let sink = Mutex::new(Collect(Vec::new()));
    let r = py
        .detach(|| search_ils::ils(&cfg, &graphs, &sink))
        .map_err(bad)?;
    let d = PyDict::new(py);
    d.set_item("runs", r.runs)?;
    d.set_item("new_classes", r.new_classes)?;
    d.set_item("new_best", r.new_best)?;
    d.set_item("hits", r.hits)?;
    d.set_item("start_best", r.start_best)?;
    d.set_item("best", r.best)?;
    d.set_item("best_edges", edge_list(&r.best_edges))?;
    d.set_item("elite", r.elite)?;
    d.set_item("min_deficiency", r.min_deficiency)?;
    d.set_item("star_gains", r.star_gains)?;
    d.set_item("secs", r.secs)?;
    let found = sink.into_inner().unwrap().0;
    Ok((
        d,
        found
            .into_iter()
            .map(|(s, e, def)| (s, edge_list(&e), def))
            .collect(),
    ))
}

pub(super) fn register(m: &Bound<'_, PyModule>) -> PyResult<()> {
    m.add_function(wrap_pyfunction!(star_move, m)?)?;
    m.add_function(wrap_pyfunction!(double_star, m)?)?;
    m.add_function(wrap_pyfunction!(star_polish, m)?)?;
    m.add_function(wrap_pyfunction!(class_key, m)?)?;
    m.add_function(wrap_pyfunction!(ils, m)?)?;
    Ok(())
}

//! PyO3 module `j13nn` (feature `python`): Rust equivalents of the original C functions.
//! Edges are sequences of
//! three vertices; masks (where a C function took them) are ints with bit v for vertex v.
use crate::domain::{
    cover::{CoverStats, Covers, CAP},
    hypergraph::{components_of, f7_with as f7_through, Cell, Hypergraph, Triple, DMAX, N},
    score::value,
};
use crate::search::swap::{anneal_swap as anneal, SwapConfig, SwapTable};
use numpy::PyArray1;
use pyo3::{exceptions::PyValueError, prelude::*};
use rand::SeedableRng;
use rand_xoshiro::Xoshiro256PlusPlus;

mod nf;
mod star;

fn bad(msg: impl Into<String>) -> PyErr {
    PyValueError::new_err(msg.into())
}
/// Edges as triples from any sequence of 3-sequences (tuples, lists, numpy rows).
fn triples(edges: &Bound<'_, PyAny>) -> PyResult<Vec<Triple>> {
    let mut out = Vec::new();
    for e in edges.try_iter()? {
        let v: Vec<usize> = e?.extract()?;
        let t: Triple = v
            .try_into()
            .map_err(|_| bad("an edge is not three vertices"))?;
        out.push(t);
    }
    Ok(out)
}
/// Vertex masks of edges in the given order. The cover searches assume what every J13 graph has:
/// vertices below 26, three distinct per edge, at most 64 edges, max degree 4.
fn masks(edges: &[Triple]) -> PyResult<Vec<u32>> {
    if edges.len() > 64 {
        return Err(bad("more than 64 edges"));
    }
    let mut degree = [0u8; N];
    let mut out = Vec::with_capacity(edges.len());
    for &[a, b, c] in edges {
        if a.max(b).max(c) >= N || a == b || b == c || a == c {
            return Err(bad(format!(
                "edge {:?} is not a triple of 0..{N}",
                [a, b, c]
            )));
        }
        for v in [a, b, c] {
            degree[v] += 1;
            if degree[v] > DMAX {
                return Err(bad(format!("vertex {v} has degree above {DMAX}")));
            }
        }
        out.push((1 << a) | (1 << b) | (1 << c));
    }
    Ok(out)
}
/// A triple as a Python tuple.
type Tuple = (usize, usize, usize);
fn tuple([a, b, c]: Triple) -> Tuple {
    (a, b, c)
}
fn graph(edges: &Bound<'_, PyAny>, n: usize) -> PyResult<Hypergraph> {
    Hypergraph::from_edges(n, &triples(edges)?).map_err(bad)
}
fn cap32(cap: u64) -> u32 {
    cap.min(u64::from(u32::MAX)) as u32
}

/// tau: the minimum size of a vertex set meeting every edge.
#[pyfunction]
fn tau(edges: &Bound<'_, PyAny>) -> PyResult<usize> {
    Ok(Covers::new(&masks(&triples(edges)?)?).tau())
}
/// Hitting sets of size <= k, at most `cap`.
#[pyfunction]
fn count_covers(edges: &Bound<'_, PyAny>, k: usize, cap: u64) -> PyResult<u32> {
    Ok(Covers::new(&masks(&triples(edges)?)?).count_capped(k, cap32(cap)))
}
/// Vertex mask of one hitting set of size <= k, 0 if none; the edge order rotated by `rot`.
#[pyfunction]
fn find_cover(edges: &Bound<'_, PyAny>, k: usize, rot: usize) -> PyResult<u64> {
    let m = masks(&triples(edges)?)?;
    if m.is_empty() {
        return Ok(0);
    }
    Ok(Covers::new(&m).find(k, rot % m.len()).map_or(0, u64::from))
}
/// Is there an F7 through edge k? The graph is assumed linear.
#[pyfunction]
fn f7_with(edges: &Bound<'_, PyAny>, k: usize) -> PyResult<bool> {
    let mut m = masks(&triples(edges)?)?;
    if k >= m.len() {
        return Err(bad("k is not an edge"));
    }
    let added = m.remove(k);
    Ok(f7_through(&m, added))
}
/// score: tau - log1p(minimum covers, capped at 1e6) / log1p(1e6) - (components - 1).
#[pyfunction]
fn score(edges: &Bound<'_, PyAny>) -> PyResult<f64> {
    let m = masks(&triples(edges)?)?;
    let covers = Covers::new(&m);
    let tau = covers.tau();
    Ok(value(tau, covers.count(tau), components_of(&m)))
}
/// The hitting sets of size <= k, at most `cap`, enumerated in the C order.
/// Returns (count, vcnt[n] int64, pcnt[n*n] int64, miss[n^3] int32): how many contain v, contain
/// both a and b, and miss all of a < b < c (other entries 0).
#[pyfunction]
#[allow(clippy::type_complexity)]
fn cover_stats<'py>(
    py: Python<'py>,
    edges: &Bound<'py, PyAny>,
    k: usize,
    cap: u64,
    n: usize,
) -> PyResult<(
    u32,
    Bound<'py, PyArray1<i64>>,
    Bound<'py, PyArray1<i64>>,
    Bound<'py, PyArray1<i32>>,
)> {
    let m = masks(&triples(edges)?)?;
    if !(1..=N).contains(&n) || m.iter().any(|&x| x >> n != 0) {
        return Err(bad("n must cover every vertex and be at most 26"));
    }
    let (mut vcnt, mut pcnt, mut miss) = (vec![0i64; n], vec![0i64; n * n], vec![0i32; n * n * n]);
    let mut stats = CoverStats::default();
    if !m.is_empty() {
        stats.collect(&Covers::new(&m), k, cap32(cap).max(1));
        for a in 0..n {
            vcnt[a] = stats.with_vertex(a).into();
            for b in a + 1..n {
                let both = stats.with_pair(a, b).into();
                pcnt[a * n + b] = both;
                pcnt[b * n + a] = both;
                for c in b + 1..n {
                    miss[(a * n + b) * n + c] = stats.miss([a, b, c]) as i32;
                }
            }
        }
    }
    Ok((
        stats.count,
        PyArray1::from_vec(py, vcnt),
        PyArray1::from_vec(py, pcnt),
        PyArray1::from_vec(py, miss),
    ))
}
/// The C swap scores table, flat: out[i*n^3 + (a*n + b)*n + c] = tau(E - e_i) -
/// log1p(covers left) / log1p(1e6) for every swap legal by degree and linearity, else -1e9.
fn table(g: &mut Hypergraph, ecap: u32) -> Vec<f64> {
    let (n, m) = (g.n(), g.edges().len());
    let n3 = n * n * n;
    let mut out = vec![-1e9; m * n3];
    let mut t = SwapTable::default();
    let tau = g.cover_search().tau();
    t.fill(g, tau, ecap);
    for s in &t.swaps {
        let [a, b, c] = s.inn();
        out[s.out as usize * n3 + (a * n + b) * n + c] = t.score(s);
    }
    out
}
#[pyfunction]
#[pyo3(signature = (edges, n, ecap=1024))]
fn swap_scores<'py>(
    py: Python<'py>,
    edges: &Bound<'py, PyAny>,
    n: usize,
    ecap: u64,
) -> PyResult<Bound<'py, PyArray1<f64>>> {
    let mut g = graph(edges, n)?;
    let out = py.detach(|| table(&mut g, cap32(ecap).max(1)));
    Ok(PyArray1::from_vec(py, out))
}
/// Swap sampling, draw for draw: k distinct swaps from exp(score / T) over the swap_scores
/// table with the C's xorshift on `seed`. Returns (idx, sc): idx = i * n^3 + triple index.
#[pyfunction]
#[pyo3(signature = (edges, n, ecap, temp, seed, k=8))]
fn swap_sample(
    py: Python<'_>,
    edges: &Bound<'_, PyAny>,
    n: usize,
    ecap: u64,
    temp: f64,
    seed: u64,
    k: usize,
) -> PyResult<(Vec<usize>, Vec<f64>)> {
    let mut g = graph(edges, n)?;
    Ok(py.detach(|| nf::sample(&table(&mut g, cap32(ecap).max(1)), temp, seed, k)))
}
/// Every legal swap (linear, degree <= 4, F7-free, not the null move) with
/// its score, as (score, i, (a, b, c)) in the C order (i, then triples ascending).
#[pyfunction]
fn all_swaps(edges: &Bound<'_, PyAny>, n: usize) -> PyResult<Vec<(f64, usize, Tuple)>> {
    let mut g = graph(edges, n)?;
    let mut out = Vec::new();
    for i in 0..g.edges().len() {
        let old = g.remove(i);
        let mut legal = Vec::new();
        g.legal_triples(|t| legal.push(t));
        for t in legal {
            if t != old && g.can_add(t) {
                g.insert(g.edges().len(), t);
                out.push((g.score().value, i, tuple(t)));
                g.remove(g.edges().len() - 1);
            }
        }
        g.insert(i, old);
    }
    Ok(out)
}
/// The original swap annealer on the Rust heat bath: `steps` steps from temperature t0 down to 1e-4,
/// Xoshiro256++ seeded with `seed`. Returns (best score, best edges).
#[pyfunction]
#[pyo3(signature = (edges, n, steps, seed, t0=0.02, ecap=1024))]
fn anneal_swap(
    py: Python<'_>,
    edges: &Bound<'_, PyAny>,
    n: usize,
    steps: usize,
    seed: u64,
    t0: f64,
    ecap: u64,
) -> PyResult<(f64, Vec<Tuple>)> {
    let g = graph(edges, n)?;
    if !(t0.is_finite() && t0 > 0.) || ecap == 0 {
        return Err(bad("t0 must be positive and ecap at least 1"));
    }
    let cfg = SwapConfig {
        cell: Cell {
            n,
            m: g.edges().len(),
        },
        steps,
        temp: t0,
        ecap: cap32(ecap),
    };
    let out = py.detach(|| {
        let mut rng = Xoshiro256PlusPlus::seed_from_u64(seed);
        anneal(g, &cfg, &mut SwapTable::default(), &mut rng, false, || {
            false
        })
    });
    let best = out.expect("never cancelled").best;
    Ok((
        best.score.value,
        best.edges.into_iter().map(tuple).collect(),
    ))
}

/// One level of the exhaustive class-C census (domain::census):
/// parents as (edges, n); returns ([(edges, n, tau, free, maxwit)], children generated).
#[pyfunction]
#[allow(clippy::type_complexity)]
fn census_grow(
    parents: Vec<(Vec<[u8; 3]>, usize)>,
    nmax: usize,
) -> (Vec<(Vec<[u8; 3]>, usize, usize, usize, usize)>, usize) {
    let (gs, gen) = crate::domain::census::grow(&parents, nmax);
    (
        gs.into_iter()
            .map(|g| (g.edges, g.n, g.tau, g.free, g.maxwit))
            .collect(),
        gen,
    )
}

#[pymodule]
fn j13nn(m: &Bound<'_, PyModule>) -> PyResult<()> {
    m.add("CAP", CAP)?;
    m.add("N", N)?;
    m.add("DMAX", DMAX)?;
    m.add_function(wrap_pyfunction!(tau, m)?)?;
    m.add_function(wrap_pyfunction!(count_covers, m)?)?;
    m.add_function(wrap_pyfunction!(find_cover, m)?)?;
    m.add_function(wrap_pyfunction!(f7_with, m)?)?;
    m.add_function(wrap_pyfunction!(score, m)?)?;
    m.add_function(wrap_pyfunction!(cover_stats, m)?)?;
    m.add_function(wrap_pyfunction!(swap_scores, m)?)?;
    m.add_function(wrap_pyfunction!(swap_sample, m)?)?;
    m.add_function(wrap_pyfunction!(all_swaps, m)?)?;
    m.add_function(wrap_pyfunction!(anneal_swap, m)?)?;
    m.add_function(wrap_pyfunction!(census_grow, m)?)?;
    nf::register(m)?;
    star::register(m)
}

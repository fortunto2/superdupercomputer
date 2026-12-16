//! Incremental degree / adjacency / legal-triple state
//! of a batch of lns chains, the exponential-race selection, and exact candidate scoring. Same
//! arguments as the C, numpy arrays in place of pointers; arrays are written in place.
use crate::domain::{
    cover::Covers,
    hypergraph::{components_of, f7_with},
};
use numpy::{PyReadonlyArrayDyn, PyReadwriteArrayDyn};
use pyo3::prelude::*;

type Ro<'py, T> = PyReadonlyArrayDyn<'py, T>;
type Rw<'py, T> = PyReadwriteArrayDyn<'py, T>;

fn ro<'a, T: numpy::Element>(a: &'a Ro<'_, T>) -> &'a [T] {
    a.as_slice().expect("contiguous array")
}
fn rw<'a, T: numpy::Element>(a: &'a mut Rw<'_, T>) -> &'a mut [T] {
    a.as_slice_mut().expect("contiguous array")
}

fn change(deg: &mut [f32], adj: &mut [f32], edge: u64, delta: f32, n: usize) {
    let mut vs = edge;
    while vs != 0 {
        let a = vs.trailing_zeros() as usize;
        vs &= vs - 1;
        deg[a] += delta;
        let mut ws = edge & !(1u64 << a);
        while ws != 0 {
            let b = ws.trailing_zeros() as usize;
            ws &= ws - 1;
            adj[a * n + b] += delta;
        }
    }
}
/// The triples' geometry: (a, b, c) rows and vertex masks, nt of them.
struct Shape<'a> {
    triples: &'a [i32],
    tm: &'a [u64],
    nmax: usize,
    n: usize,
    dmax: f32,
}
impl Shape<'_> {
    fn refresh(&self, deg: &[f32], adj: &[f32], legal: &mut [bool], touched: u64) {
        let nmax = self.nmax;
        for (j, ok) in legal.iter_mut().enumerate().take(self.tm.len()) {
            if self.tm[j] & touched != 0 {
                let t = &self.triples[3 * j..3 * j + 3];
                let (a, b, c) = (t[0] as usize, t[1] as usize, t[2] as usize);
                *ok = c < self.n
                    && deg[a] < self.dmax
                    && deg[b] < self.dmax
                    && deg[c] < self.dmax
                    && adj[a * nmax + b] == 0.
                    && adj[a * nmax + c] == 0.
                    && adj[b * nmax + c] == 0.;
            }
        }
    }
}

#[pyfunction]
#[allow(clippy::too_many_arguments)]
fn nf_init(
    edges: Ro<'_, u64>,
    batch: usize,
    m: usize,
    mut deg: Rw<'_, f32>,
    mut adj: Rw<'_, f32>,
    mut legal: Rw<'_, bool>,
    triples: Ro<'_, i32>,
    tm: Ro<'_, u64>,
    nt: usize,
    nmax: usize,
    n: usize,
    dmax: i32,
) {
    let s = Shape {
        triples: ro(&triples),
        tm: &ro(&tm)[..nt],
        nmax,
        n,
        dmax: dmax as f32,
    };
    let (edges, deg, adj, legal) = (ro(&edges), rw(&mut deg), rw(&mut adj), rw(&mut legal));
    for b in 0..batch {
        let (d, a) = (
            &mut deg[b * nmax..][..nmax],
            &mut adj[b * nmax * nmax..][..nmax * nmax],
        );
        for &e in &edges[b * m..][..m] {
            change(d, a, e, 1., nmax);
        }
        s.refresh(d, a, &mut legal[b * nt..][..nt], !0);
    }
}

#[pyfunction]
#[allow(clippy::too_many_arguments)]
fn nf_remove(
    edges: Ro<'_, u64>,
    mut partial: Rw<'_, u64>,
    removed: Ro<'_, i32>,
    batch: usize,
    m: usize,
    mut deg: Rw<'_, f32>,
    mut adj: Rw<'_, f32>,
    mut legal: Rw<'_, bool>,
    triples: Ro<'_, i32>,
    tm: Ro<'_, u64>,
    nt: usize,
    nmax: usize,
    n: usize,
    dmax: i32,
) {
    let s = Shape {
        triples: ro(&triples),
        tm: &ro(&tm)[..nt],
        nmax,
        n,
        dmax: dmax as f32,
    };
    let (edges, partial, removed) = (ro(&edges), rw(&mut partial), ro(&removed));
    let (deg, adj, legal) = (rw(&mut deg), rw(&mut adj), rw(&mut legal));
    for b in 0..batch {
        let r = removed[b] as usize;
        let row = &edges[b * m..][..m];
        let out = &mut partial[b * m..][..m];
        let mut k = 0;
        for (i, &e) in row.iter().enumerate() {
            if i != r {
                out[k] = e;
                k += 1;
            }
        }
        out[m - 1] = 0;
        let (d, a) = (
            &mut deg[b * nmax..][..nmax],
            &mut adj[b * nmax * nmax..][..nmax * nmax],
        );
        change(d, a, row[r], -1., nmax);
        s.refresh(d, a, &mut legal[b * nt..][..nt], row[r]);
    }
}

#[pyfunction]
#[allow(clippy::too_many_arguments)]
fn nf_finish(
    mut edges: Rw<'_, u64>,
    partial: Ro<'_, u64>,
    removed: Ro<'_, i32>,
    added: Ro<'_, u64>,
    accepted: Ro<'_, u8>,
    batch: usize,
    m: usize,
    mut deg: Rw<'_, f32>,
    mut adj: Rw<'_, f32>,
    mut legal: Rw<'_, bool>,
    triples: Ro<'_, i32>,
    tm: Ro<'_, u64>,
    nt: usize,
    nmax: usize,
    n: usize,
    dmax: i32,
) {
    let s = Shape {
        triples: ro(&triples),
        tm: &ro(&tm)[..nt],
        nmax,
        n,
        dmax: dmax as f32,
    };
    let (edges, partial) = (rw(&mut edges), ro(&partial));
    let (removed, added, accepted) = (ro(&removed), ro(&added), ro(&accepted));
    let (deg, adj, legal) = (rw(&mut deg), rw(&mut adj), rw(&mut legal));
    for b in 0..batch {
        let row = &mut edges[b * m..][..m];
        let edge = if accepted[b] != 0 {
            added[b]
        } else {
            row[removed[b] as usize]
        };
        if accepted[b] != 0 {
            row[..m - 1].copy_from_slice(&partial[b * m..][..m - 1]);
            row[m - 1] = edge;
        }
        let (d, a) = (
            &mut deg[b * nmax..][..nmax],
            &mut adj[b * nmax * nmax..][..nmax * nmax],
        );
        change(d, a, edge, 1., nmax);
        s.refresh(d, a, &mut legal[b * nt..][..nt], edge);
    }
}

fn masks32(edges: &[u64]) -> Vec<u32> {
    edges.iter().map(|&e| e as u32).collect()
}

/// (cover, tau): tau of the first m edges and one minimum cover with the edge order rotated.
#[pyfunction]
fn nf_cover(edges: Ro<'_, u64>, m: usize, rot: usize) -> (u64, usize) {
    let masks = masks32(&ro(&edges)[..m]);
    let covers = Covers::new(&masks);
    let tau = covers.tau();
    let cover = if m == 0 {
        0
    } else {
        covers.find(tau, rot % m).map_or(0, u64::from)
    };
    (cover, tau)
}

/// Selection from the exponential race after the optional cover restriction; the same number
/// of draws as multinomial, before F7 rejection. Writes `out`; returns (count, cover), count
/// -(k + 1) on a tie (Python then uses torch.topk's tie order), cover 0 when the restriction
/// left nothing.
#[pyfunction]
fn nf_select(
    p: Ro<'_, f32>,
    race: Ro<'_, f32>,
    tm: Ro<'_, u64>,
    nt: usize,
    mut cover: u64,
    limit: usize,
    mut out: Rw<'_, i64>,
) -> (i64, u64) {
    let (p, race, tm, out) = (
        &ro(&p)[..nt],
        &ro(&race)[..nt],
        &ro(&tm)[..nt],
        rw(&mut out),
    );
    let open = |j: usize, cover: u64| p[j] > 0. && tm[j] & cover == 0;
    let mut count = (0..nt).filter(|&j| open(j, cover)).count();
    if count == 0 && cover != 0 {
        cover = 0;
        count = (0..nt).filter(|&j| p[j] > 0.).count();
    }
    let k = count.min(limit);
    if k == 0 {
        return (0, cover);
    }
    let (mut used, mut tied) = (0usize, false);
    for j in (0..nt).filter(|&j| open(j, cover)) {
        let v = race[j];
        let mut pos = used;
        while pos > 0 && v > race[out[pos - 1] as usize] {
            pos -= 1;
        }
        if pos > 0 && v == race[out[pos - 1] as usize] {
            tied = true;
        }
        if pos >= k {
            continue;
        }
        let end = if used < k {
            used += 1;
            used - 1
        } else {
            k - 1
        };
        for i in (pos + 1..=end).rev() {
            out[i] = out[i - 1];
        }
        out[pos] = j as i64;
    }
    if race[out[k - 1] as usize] == 0. {
        tied = true;
    }
    (if tied { -(k as i64 + 1) } else { k as i64 }, cover)
}

/// Score when tau is t or t + 1, from one exact count at t.
fn bounded_score(masks: &[u32], t: usize, cap: u32) -> f64 {
    let covers = Covers::new(masks);
    let (mut t, mut count) = (t, covers.count_capped(t, cap));
    if count == 0 {
        t += 1;
        count = covers.count_capped(t, cap);
    }
    t as f64 - (count as f64).ln_1p() / (cap as f64).ln_1p() - (components_of(masks) as f64 - 1.)
}

/// Test the sampled prefix ids[..count] in order (degree, linearity, F7), stop after `cands`
/// legal ones, keep max((score, triple id)). Returns (best id or -1, its score).
#[pyfunction]
#[allow(clippy::too_many_arguments)]
fn nf_candidates(
    partial: Ro<'_, u64>,
    m: usize,
    ids: Ro<'_, i64>,
    count: usize,
    tm: Ro<'_, u64>,
    triples: Ro<'_, i32>,
    deg: Ro<'_, f32>,
    dmax: i32,
    cands: usize,
    cap: u64,
    minimum: i64,
) -> (i64, f64) {
    let (ids, tm, triples, deg) = (ro(&ids), ro(&tm), ro(&triples), ro(&deg));
    let mut buf = masks32(&ro(&partial)[..m]);
    let cap = cap.min(u64::from(u32::MAX)) as u32;
    let dmax = dmax as f32;
    let (mut best, mut score, mut valid) = (-1i64, f64::NEG_INFINITY, 0);
    let mut minimum = minimum;
    for &j in &ids[..count] {
        let ju = j as usize;
        let t = &triples[3 * ju..3 * ju + 3];
        if t.iter().any(|&v| deg[v as usize] >= dmax) {
            continue;
        }
        let tj = tm[ju] as u32;
        if buf[..m - 1].iter().any(|&e| (e & tj).count_ones() > 1) {
            continue;
        }
        buf[m - 1] = tj;
        if f7_with(&buf[..m - 1], tj) {
            continue;
        }
        if minimum < 0 {
            minimum = Covers::new(&buf[..m - 1]).tau() as i64;
        }
        let s = bounded_score(&buf, minimum as usize, cap);
        if s > score || (s == score && j > best) {
            (score, best) = (s, j);
        }
        valid += 1;
        if valid == cands {
            break;
        }
    }
    (best, score)
}

/// Swap sampling after the table: k distinct draws from exp((score - max) / temp) with the
/// C's xorshift64 on `seed`, cumulative sums in the C order.
pub(super) fn sample(tab: &[f64], temp: f64, mut seed: u64, k: usize) -> (Vec<usize>, Vec<f64>) {
    let (mut idx, mut sc) = (Vec::new(), Vec::new());
    let mx = tab.iter().copied().fold(-1e9, f64::max);
    if mx < -1e8 {
        return (idx, sc);
    }
    let mut sum = 0.;
    let mut w: Vec<f64> = tab
        .iter()
        .map(|&s| {
            let x = if s < -1e8 {
                0.
            } else {
                ((s - mx) / temp).exp()
            };
            sum += x;
            x
        })
        .collect();
    let tot = tab.len();
    for _ in 0..k {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        let u = (seed >> 11) as f64 * (1.0 / 9007199254740992.0) * sum;
        let (mut acc, mut j) = (0., 0);
        while j < tot - 1 {
            acc += w[j];
            if acc > u {
                break;
            }
            j += 1;
        }
        while w[j] == 0. && j > 0 {
            j -= 1;
        }
        if w[j] == 0. {
            return (idx, sc);
        }
        idx.push(j);
        sc.push(tab[j]);
        sum -= w[j];
        w[j] = 0.;
        if sum <= 0. {
            break;
        }
    }
    (idx, sc)
}

pub(super) fn register(m: &Bound<'_, PyModule>) -> PyResult<()> {
    m.add_function(wrap_pyfunction!(nf_init, m)?)?;
    m.add_function(wrap_pyfunction!(nf_remove, m)?)?;
    m.add_function(wrap_pyfunction!(nf_finish, m)?)?;
    m.add_function(wrap_pyfunction!(nf_cover, m)?)?;
    m.add_function(wrap_pyfunction!(nf_select, m)?)?;
    m.add_function(wrap_pyfunction!(nf_candidates, m)?)?;
    Ok(())
}

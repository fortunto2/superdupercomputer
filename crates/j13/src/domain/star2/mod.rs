//! Double star re-attachment:
//! delete two vertices v, w, keep H = G - v - w, and give both their edges back at once so that
//! G' has as few covers of size k = goal - 1 as possible (goal = the tau wanted, the tight tau).
//! Degrees and the edge count are kept: when v, w share an edge {v, w, x} (one at most, the graph
//! is linear) G' gets one edge {v, w, x'} too, x' re-chosen, plus d_v - 1 and d_w - 1 pairs.
//!
//! Which k-sets C cover G'? With t = tau(H) >= goal - 2 = k - 1 (else C - {v, w} could be a
//! cover of H of size k - 2 whatever the stars are: the move cannot reach the goal, and it
//! returns None), split C by C & {v, w}:
//! - both: C - {v, w} covers H with k - 2 < t vertices: none;
//! - v only: S = C - v is a (k-1)-set covering H; v meets its own edges and {v, w, x'}, so C
//!   survives iff S meets every w-pair (kind "v in", killed by a w-pair inside V(H) - S);
//! - w only: the same with v and w swapped;
//! - neither: C is a k-set of V(H) covering H; it survives iff it meets every pair of both
//!   stars and contains x'.
//!
//! The items are these sets (minimal or not, `Covers::visit_exact`). Survivors = covers of G'
//! of size k: 0 iff tau(G') >= goal, else they are its minimum covers when tau(G') = k. Branch and
//! bound as in `star.rs` (a pair inside a surviving item's complement, or the item accepted),
//! with two pair kinds, per-vertex capacity 4 - deg_H (a vertex may take a v-pair and a w-pair),
//! and an outer loop over x'. F7 is cut where a pair closes one; connectivity at the leaves.
//!
//! When tau(H) = goal - 2 the (k-1)-sets split the work: `join.rs`. Else only k-sets are items and
//! one branch and bound chooses both stars (`bb.rs`).
mod bb;
mod join;
use super::{
    cover::Covers,
    hypergraph::{f7_with, mask, Hypergraph, Triple, Vertex, DMAX, N},
    star::StarLimits,
};
use bb::{popcount, Cand, Items, Search, PAIR_WORDS};
use join::{join, Found, Outcome, Shared};

/// The best re-attachment of v and w.
#[derive(Clone, Debug)]
pub struct DoubleStar {
    pub v: Vertex,
    pub w: Vertex,
    pub tau_h: usize,
    pub goal: usize,
    /// items (k-sets and twice the (k-1)-sets covering H), all of them when `exact`
    pub items: usize,
    pub exact: bool,
    /// covers of G' of size goal - 1; 0: tau(G') >= goal
    pub survivors: u32,
    /// x' of the shared edge {v, w, x'}, when v and w are adjacent
    pub shared: Option<Vertex>,
    pub v_pairs: Vec<[Vertex; 2]>,
    pub w_pairs: Vec<[Vertex; 2]>,
    /// G': the edges of H in their order, then {v, w, x'}, the v-edges, the w-edges
    pub edges: Vec<Triple>,
    pub nodes: u64,
}

/// G split around v and w.
struct Split {
    rest: Vec<Triple>,
    shared: Option<Vertex>,
    v_pairs: Vec<[Vertex; 2]>,
    w_pairs: Vec<[Vertex; 2]>,
}
fn split(g: &Hypergraph, v: Vertex, w: Vertex) -> Split {
    let mut out = Split {
        rest: Vec::new(),
        shared: None,
        v_pairs: Vec::new(),
        w_pairs: Vec::new(),
    };
    let other = |e: &Triple, o: Vertex| -> [Vertex; 2] {
        let mut it = e.iter().copied().filter(|&u| u != o);
        [it.next().unwrap(), it.next().unwrap()]
    };
    for e in g.edges() {
        match (e.contains(&v), e.contains(&w)) {
            (true, true) => out.shared = e.iter().copied().find(|&u| u != v && u != w),
            (true, false) => out.v_pairs.push(other(e, v)),
            (false, true) => out.w_pairs.push(other(e, w)),
            _ => out.rest.push(*e),
        }
    }
    out
}

/// The best F7-free re-attachment of v and w in g (fewest covers of G' of size goal - 1), or None
/// when v or w has no edge, tau(G - v - w) < goal - 2, or no admissible re-attachment exists.
pub fn double_star(
    g: &Hypergraph,
    v: Vertex,
    w: Vertex,
    goal: usize,
    lim: StarLimits,
) -> Option<DoubleStar> {
    assert!(v != w && goal >= 2);
    let n = g.n();
    let sp = split(g, v, w);
    let need = [sp.v_pairs.len(), sp.w_pairs.len()];
    let adjacent = usize::from(sp.shared.is_some());
    if need[0] + adjacent == 0 || need[1] + adjacent == 0 {
        return None;
    }
    let h = Hypergraph::from_edges(n, &sp.rest).expect("a subgraph of a valid graph");
    let covers = Covers::new(h.masks());
    let tau_h = covers.tau();
    if tau_h + 2 < goal {
        return None;
    }
    let k = goal - 1;
    let universe = ((1u64 << n) - 1) as u32 & !(1 << v) & !(1 << w);
    let cap = lim.covers.min(u32::MAX as usize - 1) as u32;
    let mut full = Vec::new();
    let mut part = Vec::new();
    covers.visit_exact(k, universe, cap + 1, &mut |s| full.push(s));
    covers.visit_exact(k - 1, universe, cap + 1, &mut |s| part.push(s));
    let complete = full.len() + 2 * part.len() <= cap as usize;
    full.truncate(cap as usize);
    part.truncate((cap as usize - full.len()) / 2);
    let items = Items::new(n, &full, &part);
    let mut all = vec![0u64; items.words];
    for i in 0..items.sets.len() {
        all[i / 64] |= 1 << (i % 64);
    }
    // x' candidates: the old one first (it carries the incumbent)
    let xs: Vec<Option<Vertex>> = match sp.shared {
        None => vec![None],
        Some(x0) => std::iter::once(x0)
            .chain((0..n).filter(|&x| x != x0))
            .filter(|&x| universe >> x & 1 == 1 && h.degree[x] < DMAX)
            .filter(|&x| !f7_with(h.masks(), mask([v, w, x])))
            .map(Some)
            .collect(),
    };
    let mut best: Option<Found> = None;
    let mut alives: Vec<(Option<Vertex>, Vec<u64>)> = Vec::new();
    for x in xs {
        let mut alive = all.clone();
        if let Some(x) = x {
            for (wd, a) in alive.iter_mut().enumerate() {
                *a &= !(items.neither[wd] & !items.has[x * items.words + wd]);
            }
        }
        if lim.incumbent && x == sp.shared {
            let mut s = setup(&h, v, w, x, need, &items, &lim);
            incumbent(&mut s, &sp, &alive);
            if let Some(ids) = &s.best_pairs {
                best = Some((s.best, x, pairs_of(&s, ids, 0), pairs_of(&s, ids, 1)));
            }
        }
        alives.push((x, alive));
    }
    let (mut nodes, mut aborted) = (0u64, false);
    if part.is_empty() {
        for (x, alive) in &alives {
            let bound = best.as_ref().map_or(u32::MAX, |b| b.0);
            let s = setup(&h, v, w, *x, need, &items, &lim);
            let r = joint(s, alive, bound, lim.nodes.saturating_sub(nodes));
            nodes += r.nodes;
            aborted |= r.aborted;
            if let Some((value, _, vp, wp)) = r.found {
                best = Some((value, *x, vp, wp));
            }
            if aborted || best.as_ref().is_some_and(|b| b.0 == 0) {
                break;
            }
        }
    } else if !alives.is_empty() {
        let bound = best.as_ref().map_or(u32::MAX, |b| b.0);
        let own = Items::new(n, &part, &[]);
        let make = || setup(&h, v, w, None, need, &own, &lim);
        let shared = Shared {
            xs: &alives,
            vw: (1 << v) | (1 << w),
        };
        let r = join(
            &make,
            &own,
            &items,
            &shared,
            bound,
            lim.nodes,
            lim.connected,
        );
        (nodes, aborted) = (r.nodes, r.aborted);
        best = r.found.or(best);
    }
    let (survivors, shared, v_pairs, w_pairs) = best?;
    let sorted = |mut t: Triple| {
        t.sort_unstable();
        t
    };
    let mut edges = sp.rest;
    edges.extend(shared.map(|x| sorted([v, w, x])));
    edges.extend(v_pairs.iter().map(|&[a, b]| sorted([v, a, b])));
    edges.extend(w_pairs.iter().map(|&[a, b]| sorted([w, a, b])));
    Some(DoubleStar {
        v,
        w,
        tau_h,
        goal,
        items: items.sets.len(),
        exact: complete && !aborted,
        survivors,
        shared,
        v_pairs,
        w_pairs,
        edges,
        nodes,
    })
}

fn pairs_of(s: &Search, ids: &[usize], kind: usize) -> Vec<[Vertex; 2]> {
    let it = ids.iter().map(|&p| &s.cands[p]);
    it.filter(|c| c.kind == kind).map(|c| c.pair).collect()
}

/// Both stars in one branch and bound (no (k-1)-set items), below `bound`.
fn joint(mut s: Search, alive: &[u64], bound: u32, cap: u64) -> Outcome {
    s.best = bound;
    s.node_cap = cap;
    s.dfs(alive, 0, [0; PAIR_WORDS]);
    let found = (s.best_pairs.as_ref())
        .map(|ids| (s.best, None, pairs_of(&s, ids, 0), pairs_of(&s, ids, 1)));
    Outcome {
        found,
        nodes: s.nodes,
        aborted: s.aborted,
    }
}

/// The search for one x' (or none): capacities, the F7 base and the candidate pairs.
fn setup<'a>(
    h: &Hypergraph,
    v: Vertex,
    w: Vertex,
    x: Option<Vertex>,
    need: [usize; 2],
    items: &'a Items,
    lim: &StarLimits,
) -> Search<'a> {
    let n = h.n();
    let mut cap = [0u8; N];
    for u in (0..n).filter(|&u| u != v && u != w) {
        cap[u] = DMAX - h.degree[u];
    }
    let mut others = h.masks().to_vec();
    if let Some(x) = x {
        cap[x] -= 1;
        others.push(mask([v, w, x]));
    }
    let mut cands = Vec::new();
    for (kind, owner) in [(0, v), (1, w)] {
        for a in (0..n).filter(|&a| cap[a] > 0 && Some(a) != x) {
            for b in (a + 1..n).filter(|&b| cap[b] > 0 && Some(b) != x && h.adj[a] >> b & 1 == 0) {
                let edge = mask([owner, a, b]);
                if !f7_with(&others, edge) {
                    let pm = (1 << a) | (1 << b);
                    cands.push(Cand {
                        kind,
                        pair: [a, b],
                        pm,
                        edge,
                    });
                }
            }
        }
    }
    assert!(cands.len() <= 64 * PAIR_WORDS, "too many pairs");
    Search {
        items,
        cands,
        need,
        count: [0; 2],
        used: [0; 2],
        cap,
        others,
        chosen: Vec::new(),
        best: u32::MAX,
        best_pairs: None,
        collect: None,
        nodes: 0,
        node_cap: lim.nodes,
        aborted: false,
        connected: lim.connected,
    }
}

/// v's and w's own pairs as the first incumbent, when they are F7-free.
fn incumbent(search: &mut Search, sp: &Split, alive: &[u64]) {
    let mut alive = alive.to_vec();
    let mut next = Vec::new();
    let own = (sp.v_pairs.iter().map(|&p| (0, p))).chain(sp.w_pairs.iter().map(|&p| (1, p)));
    for (kind, pair) in own {
        let Some(p) = (0..search.cands.len())
            .find(|&p| search.cands[p].kind == kind && search.cands[p].pair == pair)
        else {
            break;
        };
        if !search.fits(p) || !search.f7_free(p) {
            break;
        }
        search.keep(&alive, p, &mut next);
        std::mem::swap(&mut alive, &mut next);
        search.push(p);
    }
    if search.left() == [0, 0] {
        search.record(popcount(&alive));
    }
    while !search.chosen.is_empty() {
        search.pop();
    }
}

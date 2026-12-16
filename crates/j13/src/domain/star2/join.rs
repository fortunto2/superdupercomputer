//! The double star when tau(H) = goal - 2, as a join. An item "S + w" is killed by v-pairs only and
//! "S + v" by w-pairs only, so a re-attachment of value < bound needs a v-star leaving < bound of
//! the first and a w-star leaving < bound of the second. Each list is the single-kind branch and
//! bound in collect mode; the join adds the k-sets inside V(H) both stars leave alive, and checks
//! capacity, distinct pairs, F7 across the stars and connectivity. Without a bound (no incumbent)
//! the bound doubles from 1 until the best found lies below it: then no better pair of stars was
//! left out of the lists. The lists do not depend on x' of a shared edge {v, w, x'}: they are built
//! once without it, and the join drops stars with a pair on x' and tests F7 with that edge.
use super::bb::{Items, Search, PAIR_WORDS};
use crate::domain::hypergraph::{components_of, f7_with, Vertex};

/// (value, x', v-pairs, w-pairs)
pub(super) type Found = (u32, Option<Vertex>, Vec<[Vertex; 2]>, Vec<[Vertex; 2]>);
/// (value, v-pairs, w-pairs) of one x'
type Pairs = (u32, Vec<[Vertex; 2]>, Vec<[Vertex; 2]>);
/// Best found below the bound, search nodes, whether a cap was hit.
pub(super) struct Outcome {
    pub found: Option<Found>,
    pub nodes: u64,
    pub aborted: bool,
}

/// One star of one kind from the collect pass.
struct Star {
    value: u32,
    pairs: Vec<usize>,
    used: u32,
    /// items inside V(H) (k-sets) this star kills
    kill: Vec<u64>,
}

/// The x' choices with their alive items (`[None]` when v and w are not adjacent), and the shared
/// edge's mask without x'.
pub(super) struct Shared<'s> {
    pub xs: &'s [(Option<Vertex>, Vec<u64>)],
    pub vw: u32,
}

/// `make` builds a search over `own`: the (k-1)-sets once each, as items both kinds kill (each
/// list is built by one kind alone); `items` are the double star's, for the k-sets.
pub(super) fn join<'a>(
    make: &dyn Fn() -> Search<'a>,
    own: &Items,
    items: &Items,
    shared: &Shared,
    bound: u32,
    node_cap: u64,
    connected: bool,
) -> Outcome {
    let mut all = vec![0u64; own.words];
    for i in 0..own.sets.len() {
        all[i / 64] |= 1 << (i % 64);
    }
    let mut limit = if bound == u32::MAX { 1 } else { bound };
    let mut out = Outcome {
        found: None,
        nodes: 0,
        aborted: false,
    };
    loop {
        let mut lists = [Vec::new(), Vec::new()];
        let mut base = None;
        // the star with fewer pairs first; the other list then only needs values below
        // limit - (the first list's minimum)
        let need = make().need;
        let first = usize::from(need[1] < need[0]);
        let mut floor = 0;
        for kind in [first, 1 - first] {
            let mut s = make();
            s.need[1 - kind] = 0;
            s.connected = false;
            s.collect = Some(Vec::new());
            s.best = limit - floor;
            s.node_cap = node_cap.saturating_sub(out.nodes);
            s.dfs(&all, 0, [0; PAIR_WORDS]);
            out.nodes += s.nodes;
            out.aborted |= s.aborted;
            lists[kind] = stars(&s, items);
            match lists[kind].first() {
                Some(st) => floor = st.value,
                None => break,
            }
            base = Some(s);
        }
        if out.aborted {
            return out;
        }
        let mut best = limit;
        let Some(s) = base.filter(|_| lists.iter().all(|l| !l.is_empty())) else {
            if bound != u32::MAX || limit as usize > items.sets.len() {
                return out;
            }
            limit = limit.saturating_mul(2);
            continue;
        };
        for (x, alive) in shared.xs {
            let ctx = Ctx {
                s: &s,
                items,
                alive,
                x: *x,
                vw: shared.vw,
                connected,
            };
            if let Some((t, vp, wp)) = combine(&ctx, &lists[0], &lists[1], best) {
                best = t;
                out.found = Some((t, *x, vp, wp));
            }
        }
        if bound != u32::MAX || out.found.is_some() || limit as usize > items.sets.len() {
            return out;
        }
        limit = limit.saturating_mul(2);
    }
}

fn stars(s: &Search, items: &Items) -> Vec<Star> {
    let mut list: Vec<Star> = (s.collect.as_ref().unwrap().iter())
        .map(|(value, pairs)| {
            let mut kill = vec![0u64; items.words];
            let mut used = 0;
            for &p in pairs {
                let c = &s.cands[p];
                used |= c.pm;
                let [a, b] = c.pair;
                for (w, k) in kill.iter_mut().enumerate() {
                    let hit = items.has[a * items.words + w] | items.has[b * items.words + w];
                    *k |= items.neither[w] & !hit;
                }
            }
            Star {
                value: *value,
                pairs: pairs.clone(),
                used,
                kill,
            }
        })
        .collect();
    list.sort_by_key(|x| x.value);
    list
}

struct Ctx<'c, 'a> {
    s: &'c Search<'a>,
    items: &'c Items,
    alive: &'c [u64],
    x: Option<Vertex>,
    vw: u32,
    connected: bool,
}

fn combine(c: &Ctx, a: &[Star], b: &[Star], limit: u32) -> Option<Pairs> {
    let (s, items, alive) = (c.s, c.items, c.alive);
    let xm = c.x.map_or(0, |x| 1u32 << x);
    let inside: Vec<u64> = (0..items.words)
        .map(|w| alive[w] & items.neither[w])
        .collect();
    let mut best = limit;
    let mut found = None;
    let mut edges = Vec::new();
    for sa in a.iter().filter(|st| st.used & xm == 0) {
        if b.first().is_none_or(|sb| sa.value + sb.value >= best) {
            break;
        }
        for sb in b {
            if sa.value + sb.value >= best {
                break;
            }
            if sb.used & xm != 0 {
                continue;
            }
            let mut both = sa.used & sb.used;
            let mut fits = true;
            while both != 0 && fits {
                fits = s.cap[both.trailing_zeros() as usize] >= 2;
                both &= both - 1;
            }
            let same = |p: &usize| sb.pairs.iter().any(|q| s.cands[*q].pm == s.cands[*p].pm);
            if !fits || sa.pairs.iter().any(same) {
                continue;
            }
            let left = (0..items.words).map(|w| inside[w] & !sa.kill[w] & !sb.kill[w]);
            let t = sa.value + sb.value + left.map(|x| x.count_ones()).sum::<u32>();
            if t >= best {
                continue;
            }
            edges.clear();
            edges.extend_from_slice(&s.others);
            let from = edges.len();
            edges.extend(c.x.map(|x| c.vw | 1 << x));
            edges.extend(sa.pairs.iter().map(|&p| s.cands[p].edge));
            edges.extend(sb.pairs.iter().map(|&p| s.cands[p].edge));
            let f7 = (from..edges.len()).any(|i| {
                let mut o = edges.clone();
                let e = o.remove(i);
                f7_with(&o, e)
            });
            if f7 || (c.connected && components_of(&edges) != 1) {
                continue;
            }
            best = t;
            let pairs = |st: &Star| st.pairs.iter().map(|&p| s.cands[p].pair).collect();
            found = Some((t, pairs(sa), pairs(sb)));
        }
    }
    found
}

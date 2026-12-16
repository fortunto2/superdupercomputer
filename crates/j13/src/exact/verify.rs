//! Independent re-check of every output class: linear,
//! connected, F7-free by brute-force isomorphism with F7, exact tau by a hitting-set search. Shares no code
//! with the search (no j13nn covers, no smsg propagators).
use super::Graph;

/// F7 = AG(2,3) minus the points (0,0), (0,1): its 5 lines on points 0..6.
fn f7() -> Vec<[usize; 3]> {
    let pts: Vec<(i32, i32)> = (0..3).flat_map(|x| (0..3).map(move |y| (x, y))).collect();
    let mut lines: Vec<[(i32, i32); 3]> = Vec::new();
    for i in 0..9 {
        for j in i + 1..9 {
            let (a, b) = (pts[i], pts[j]);
            let mut l = [
                a,
                b,
                ((-a.0 - b.0).rem_euclid(3), (-a.1 - b.1).rem_euclid(3)),
            ];
            l.sort();
            if !lines.contains(&l) && !l.iter().any(|p| *p == (0, 0) || *p == (0, 1)) {
                lines.push(l);
            }
        }
    }
    let mut rest: Vec<(i32, i32)> = lines.iter().flatten().copied().collect();
    rest.sort();
    rest.dedup();
    let id = |p: &(i32, i32)| rest.iter().position(|q| q == p).unwrap();
    lines
        .iter()
        .map(|l| [id(&l[0]), id(&l[1]), id(&l[2])])
        .collect()
}

/// Do these 5 edges on exactly 7 vertices form an F7? Every bijection onto F7's points is tried.
fn is_f7(es: &[[usize; 3]], f7: &[[usize; 3]]) -> bool {
    let mut vs: Vec<usize> = es.iter().flatten().copied().collect();
    vs.sort();
    vs.dedup();
    if vs.len() != 7 {
        return false;
    }
    let target: Vec<u8> = {
        let mut t: Vec<u8> = f7
            .iter()
            .map(|l| l.iter().fold(0u8, |s, &p| s | 1 << p))
            .collect();
        t.sort();
        t
    };
    let mut perm: Vec<usize> = (0..7).collect();
    loop {
        let mut img: Vec<u8> = es
            .iter()
            .map(|e| {
                e.iter().fold(0u8, |s, v| {
                    s | 1 << perm[vs.iter().position(|x| x == v).unwrap()]
                })
            })
            .collect();
        img.sort();
        if img == target {
            return true;
        }
        // next permutation
        let Some(i) = (0..6).rev().find(|&i| perm[i] < perm[i + 1]) else {
            return false;
        };
        let j = (i + 1..7).rev().find(|&j| perm[j] > perm[i]).unwrap();
        perm.swap(i, j);
        perm[i + 1..].reverse();
    }
}

/// F7 detection by DFS over edge sets whose union stays within 7 vertices.
fn has_f7(es: &[[usize; 3]]) -> bool {
    let f7 = f7();
    fn grow(
        es: &[[usize; 3]],
        f7: &[[usize; 3]],
        s: &mut Vec<usize>,
        u: u64,
        start: usize,
    ) -> bool {
        if s.len() == 5 {
            let sub: Vec<[usize; 3]> = s.iter().map(|&i| es[i]).collect();
            return u.count_ones() == 7 && is_f7(&sub, f7);
        }
        for j in start..es.len() {
            let u2 = es[j].iter().fold(u, |a, &v| a | 1 << v);
            if u2.count_ones() <= 7 {
                s.push(j);
                if grow(es, f7, s, u2, j + 1) {
                    return true;
                }
                s.pop();
            }
        }
        false
    }
    grow(es, &f7, &mut Vec::new(), 0, 0)
}

/// Is there a vertex set of size <= k meeting every edge? (branch on the 3 vertices of an uncovered edge)
fn hits(es: &[u64], chosen: u64, k: usize) -> bool {
    match es.iter().find(|&&e| e & chosen == 0) {
        None => true,
        Some(_) if k == 0 => false,
        Some(&e) => {
            let mut b = e;
            while b != 0 {
                let v = b.isolate_lowest_one();
                b &= b - 1;
                if hits(es, chosen | v, k - 1) {
                    return true;
                }
            }
            false
        }
    }
}

pub fn tau(es: &[[usize; 3]]) -> usize {
    let masks: Vec<u64> = es
        .iter()
        .map(|e| e.iter().fold(0u64, |a, &v| a | 1 << v))
        .collect();
    (0..).find(|&k| hits(&masks, 0, k)).unwrap()
}

/// hunt_ok: (linear, connected, F7-free, all n vertices used, and tau >= t; tau or the reason).
pub fn hunt_ok(n: usize, t: usize, g: &Graph) -> (bool, Result<usize, String>) {
    match check(n, g) {
        Err(e) => (false, Err(e)),
        Ok(es) => {
            let tt = tau(&es);
            (tt >= t, Ok(tt))
        }
    }
}

fn check(n: usize, g: &Graph) -> Result<Vec<[usize; 3]>, String> {
    if g.is_empty() || g.len() > 90 {
        return Err(format!("need 1..90 edges, got {}", g.len()));
    }
    if g.iter()
        .any(|e| e[0] == e[1] || e[1] == e[2] || e[0] == e[2])
    {
        return Err("every edge needs 3 distinct vertices".into());
    }
    let mut vs: Vec<usize> = g.iter().flatten().copied().collect();
    vs.sort();
    vs.dedup();
    if vs.len() > 60 {
        return Err("more than 60 vertices".into());
    }
    if vs.len() != n {
        return Err(format!("{} covered vertices", vs.len()));
    }
    let id = |v: usize| vs.binary_search(&v).unwrap();
    let es: Vec<[usize; 3]> = g
        .iter()
        .map(|e| {
            let mut t = [id(e[0]), id(e[1]), id(e[2])];
            t.sort();
            t
        })
        .collect();
    for i in 0..es.len() {
        for j in i + 1..es.len() {
            let shared = es[i].iter().filter(|v| es[j].contains(v)).count();
            if shared == 3 {
                return Err("repeated edge".into());
            }
            if shared > 1 {
                return Err(format!(
                    "not linear: {:?} and {:?} share two vertices",
                    es[i], es[j]
                ));
            }
        }
    }
    let mut seen: u64 = es[0].iter().fold(0, |a, &v| a | 1 << v);
    loop {
        let before = seen;
        for e in &es {
            let m = e.iter().fold(0u64, |a, &v| a | 1 << v);
            if m & seen != 0 {
                seen |= m;
            }
        }
        if seen == before {
            break;
        }
    }
    if seen.count_ones() as usize != vs.len() {
        return Err("not connected".into());
    }
    if has_f7(&es) {
        return Err("contains F7 (AG(2,3) minus two points)".into());
    }
    Ok(es)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn f7_is_found_and_k4_tau() {
        let f = f7();
        assert_eq!(f.len(), 5);
        assert!(has_f7(&f));
        assert!(!hunt_ok(7, 1, &f.to_vec()).0);
        // Fano plane: every two lines meet, so no two disjoint edges and no F7
        // (F7 needs two disjoint lines); tau 3.
        let fano = vec![
            [0, 1, 2],
            [0, 3, 4],
            [0, 5, 6],
            [1, 3, 5],
            [1, 4, 6],
            [2, 3, 6],
            [2, 4, 5],
        ];
        assert!(!has_f7(&fano));
        assert_eq!(tau(&fano), 3);
        // F7 plus a pendant edge on a new vertex pair is still caught
        let mut g = f.clone();
        g.push([0, 7, 8]);
        assert!(has_f7(&g));
    }
    #[test]
    fn k17_known_answer() {
        let text = include_str!("../../fixtures/exact/k17.txt");
        let gs: Vec<Graph> = text
            .lines()
            .filter(|l| l.starts_with('['))
            .map(super::super::util::parse_graph)
            .collect();
        assert_eq!(gs.len(), 10);
        for g in &gs {
            assert_eq!(hunt_ok(17, 7, g), (true, Ok(7)));
        }
    }
}

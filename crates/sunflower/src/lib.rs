//! Strongly 3-sunflower-free families of subsets of [n], n <= 32, as bitmasks.
//!
//! A family F is *strongly sunflower-free* if A∩B = A∩C = B∩C with A, B, C in F (repetitions allowed)
//! forces A = B = C. This is Sperner plus 3-sunflower-free (A = B ⊂ C is the Sperner case).
//! Per coordinate, the three bits (a, b, c) have equal pairwise intersections exactly for the
//! patterns 000, 001, 010, 100, 111, so the ordered "equal-intersection" triples are counted by a
//! simultaneous walk of three cursors down a binary trie, taking only those five branches.
//!
//! Ports: bits 0 and 1 are the two ports of a block (left, right) in the chain gluing of
//! Deuber–Erdős–Gunderson–Kostochka–Meyer 1997, Lemma 4.4. The walk stops above them and records
//! the port patterns of each surviving triple, so one pass also gives the two-block join check.

pub mod data;
pub mod rate;

use rayon::prelude::*;

/// Admissible three-bit patterns (bit 2 = first set, bit 0 = third set).
pub const VALID: [u8; 5] = [0b000, 0b001, 0b010, 0b100, 0b111];

pub fn valid(p: u8) -> bool {
    VALID.contains(&p)
}

/// Sorted, deduplicated family; a trie node is a range [lo, hi) of masks sharing the bits above `bit`.
pub struct Family {
    pub masks: Vec<u32>,
    pub nbits: u32,
}

/// A trie node: the masks `masks[lo..hi]`, which agree on every bit above the current one.
#[derive(Clone, Copy, Debug)]
pub struct Node {
    pub lo: u32,
    pub hi: u32,
}

impl Family {
    pub fn new(mut masks: Vec<u32>, nbits: u32) -> Self {
        assert!((2..=32).contains(&nbits));
        let before = masks.len();
        masks.sort_unstable();
        masks.dedup();
        assert_eq!(before, masks.len(), "duplicate masks");
        if nbits < 32 {
            assert!(
                masks.iter().all(|&m| m < (1u32 << nbits)),
                "mask out of range"
            );
        }
        Family { masks, nbits }
    }

    pub fn root(&self) -> Node {
        Node {
            lo: 0,
            hi: self.masks.len() as u32,
        }
    }

    /// Children of `n` on `bit`, all masks in n agreeing on higher bits (natural sort order).
    #[inline]
    pub fn split(&self, n: Node, bit: u32) -> (Option<Node>, Option<Node>) {
        let s = &self.masks[n.lo as usize..n.hi as usize];
        let mid = n.lo + s.partition_point(|&m| (m >> bit) & 1 == 0) as u32;
        let z = (mid > n.lo).then_some(Node { lo: n.lo, hi: mid });
        let o = (n.hi > mid).then_some(Node { lo: mid, hi: n.hi });
        (z, o)
    }

    /// Port matrix N[l][r] = #sets with bit0 = l, bit1 = r.
    pub fn port_counts(&self) -> [[u64; 2]; 2] {
        let mut n = [[0u64; 2]; 2];
        for &m in &self.masks {
            n[(m & 1) as usize][((m >> 1) & 1) as usize] += 1;
        }
        n
    }

    /// Ordered triples (x, y, z) in F^3 whose non-port bits are all admissible, counted by
    /// (left pattern, right pattern) of the port bits: counts[l][r], patterns as 3-bit numbers.
    pub fn triple_counts(&self) -> [[u64; 8]; 8] {
        // Expand the top levels sequentially into independent tasks, then walk them in parallel.
        let mut frontier = vec![(self.root(), self.root(), self.root())];
        let mut bit = self.nbits - 1;
        while frontier.len() < 4096 && bit >= 2 {
            let mut next = Vec::new();
            for &(a, b, c) in &frontier {
                self.branch(a, b, c, bit, &mut |a, b, c| next.push((a, b, c)));
            }
            frontier = next;
            if bit == 2 {
                bit = 1;
                break;
            }
            bit -= 1;
        }
        let start = bit;
        frontier
            .par_iter()
            .map(|&(a, b, c)| {
                let mut acc = [[0u64; 8]; 8];
                self.walk(a, b, c, start, &mut acc);
                acc
            })
            .reduce(
                || [[0u64; 8]; 8],
                |mut x, y| {
                    for l in 0..8 {
                        for r in 0..8 {
                            x[l][r] += y[l][r];
                        }
                    }
                    x
                },
            )
    }

    /// Five admissible children of a cursor triple on `bit`.
    #[inline]
    fn branch(&self, a: Node, b: Node, c: Node, bit: u32, f: &mut impl FnMut(Node, Node, Node)) {
        let (a0, a1) = self.split(a, bit);
        let (b0, b1) = self.split(b, bit);
        let (c0, c1) = self.split(c, bit);
        if let (Some(a0), Some(b0), Some(c0)) = (a0, b0, c0) {
            f(a0, b0, c0);
        }
        if let (Some(a0), Some(b0), Some(c1)) = (a0, b0, c1) {
            f(a0, b0, c1);
        }
        if let (Some(a0), Some(b1), Some(c0)) = (a0, b1, c0) {
            f(a0, b1, c0);
        }
        if let (Some(a1), Some(b0), Some(c0)) = (a1, b0, c0) {
            f(a1, b0, c0);
        }
        if let (Some(a1), Some(b1), Some(c1)) = (a1, b1, c1) {
            f(a1, b1, c1);
        }
    }

    fn walk(&self, a: Node, b: Node, c: Node, bit: u32, acc: &mut [[u64; 8]; 8]) {
        if bit == 1 {
            // Remaining bits are the two ports; masks in each node differ only there.
            for &x in &self.masks[a.lo as usize..a.hi as usize] {
                for &y in &self.masks[b.lo as usize..b.hi as usize] {
                    for &z in &self.masks[c.lo as usize..c.hi as usize] {
                        let l = ((x & 1) << 2) | ((y & 1) << 1) | (z & 1);
                        let r = (((x >> 1) & 1) << 2) | (((y >> 1) & 1) << 1) | ((z >> 1) & 1);
                        acc[l as usize][r as usize] += 1;
                    }
                }
            }
            return;
        }
        self.branch(a, b, c, bit, &mut |a, b, c| {
            self.walk(a, b, c, bit - 1, acc)
        });
    }
}

/// Result of the block check.
#[derive(Debug, Clone)]
pub struct BlockReport {
    pub size: u64,
    pub ports: [[u64; 2]; 2],
    /// Ordered equal-intersection triples on all bits, minus the |F| constant ones (0 = strongly SF).
    pub nonconstant: u64,
    /// Ordered compatible pairs of two glued copies (opposite ports joined, complementary bits).
    pub glued_pairs: u64,
    /// Nonconstant equal-intersection triples in the two-block join (0 = join strongly SF).
    /// u128: the contraction grows like |F|^6.
    pub glued_nonconstant: u128,
}

/// The join counts assume F is Sperner (then deleting a port is injective, so glued pairs are
/// distinct sets); `nonconstant == 0` certifies that. Counts are u64: |F| < 2^21 keeps |F|^3 in range.
pub fn check_block(f: &Family) -> BlockReport {
    assert!(
        f.masks.len() < (1 << 21),
        "family too large for u64 triple counts"
    );
    let t = f.triple_counts();
    let size = f.masks.len() as u64;
    let ports = f.port_counts();
    let mut all = 0u64;
    // ends[r]: triples admissible on the left port, by right pattern; starts[l] symmetric.
    let mut ends = [0u64; 8];
    let mut starts = [0u64; 8];
    for l in 0..8u8 {
        for r in 0..8u8 {
            let n = t[l as usize][r as usize];
            if valid(l) && valid(r) {
                all += n;
            }
            if valid(l) {
                ends[r as usize] += n;
            }
            if valid(r) {
                starts[l as usize] += n;
            }
        }
    }
    // Join: right port of copy 1 meets left port of copy 2 with complementary bits; both deleted.
    let glued_triples: u128 = (0..8)
        .map(|p| ends[p] as u128 * starts[7 ^ p] as u128)
        .sum();
    // Compatible pairs: (x in copy 1 with right bit r) x (y in copy 2 with left bit 1 - r).
    let col = |r: usize| ports[0][r] + ports[1][r];
    let row = |l: usize| ports[l][0] + ports[l][1];
    let glued_pairs = col(0) * row(1) + col(1) * row(0);
    BlockReport {
        size,
        ports,
        nonconstant: all - size,
        glued_pairs,
        glued_nonconstant: glued_triples - glued_pairs as u128,
    }
}

/// Brute-force reference (O(|F|^3)), for tests on small families.
pub fn brute_nonconstant(masks: &[u32]) -> u64 {
    let mut n = 0;
    for &a in masks {
        for &b in masks {
            for &c in masks {
                if (a & b) == (a & c) && (a & b) == (b & c) && !(a == b && b == c) {
                    n += 1;
                }
            }
        }
    }
    n
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn walk_matches_brute_force_on_random_families() {
        // xorshift, deterministic
        let mut s = 0x9E3779B97F4A7C15u64;
        let mut rnd = || {
            s ^= s << 13;
            s ^= s >> 7;
            s ^= s << 17;
            s
        };
        for _ in 0..200 {
            let nbits = 4 + (rnd() % 6) as u32;
            let k = 2 + (rnd() % 20) as usize;
            let mut m: Vec<u32> = (0..k)
                .map(|_| (rnd() as u32) & ((1 << nbits) - 1))
                .collect();
            m.sort_unstable();
            m.dedup();
            let f = Family::new(m.clone(), nbits);
            let rep = check_block(&f);
            assert_eq!(rep.nonconstant, brute_nonconstant(&m), "{m:?}");
        }
    }

    /// Two copies joined at opposite ports, built explicitly: x's right port (bit 1) and y's left port
    /// (bit 0) must differ and are deleted; the join's outer ports are x's bit 0 and y's bit 1.
    fn explicit_join(m: &[u32], nbits: u32) -> Vec<u32> {
        let mut out = Vec::new();
        for &x in m {
            for &y in m {
                if ((x >> 1) & 1) != (y & 1) {
                    let xl = (x & 1) | ((x >> 2) << 1); // x without bit 1: nbits - 1 bits
                    let yr = y >> 1; // y without bit 0: nbits - 1 bits, its bit 1 now at 0
                    out.push(xl | (yr << (nbits - 1)));
                }
            }
        }
        out
    }

    #[test]
    fn join_count_matches_explicit_join() {
        let mut s = 0xD1B54A32D192ED03u64;
        let mut rnd = || {
            s ^= s << 13;
            s ^= s >> 7;
            s ^= s << 17;
            s
        };
        let (mut clean, mut broken, mut compared, mut skipped) = (0, 0, 0, 0);
        for _ in 0..4000 {
            let nbits = 4 + (rnd() % 3) as u32;
            let k = 2 + (rnd() % 7) as usize;
            let mut m: Vec<u32> = (0..k)
                .map(|_| (rnd() as u32) & ((1 << nbits) - 1))
                .collect();
            m.sort_unstable();
            m.dedup();
            let r = check_block(&Family::new(m.clone(), nbits));
            let j = explicit_join(&m, nbits);
            assert_eq!(j.len() as u64, r.glued_pairs, "{m:?}");
            let mut d = j.clone();
            d.sort_unstable();
            d.dedup();
            if d.len() != j.len() {
                // only possible for non-Sperner F (deleting a port is injective on a Sperner family)
                assert!(
                    r.nonconstant > 0,
                    "join not injective on a clean family {m:?}"
                );
                skipped += 1;
                continue;
            }
            compared += 1;
            // counted on the join's own coordinates, for clean and for broken families alike
            assert_eq!(brute_nonconstant(&j) as u128, r.glued_nonconstant, "{m:?}");
            if r.nonconstant == 0 {
                assert_eq!(r.glued_nonconstant, 0, "gluing lemma fails? {m:?}");
            }
            if r.glued_nonconstant == 0 {
                clean += 1
            } else {
                broken += 1
            }
        }
        // both outcomes occur (broken joins come from families that are not strongly SF themselves; every
        // strongly SF family in the sample had a clean join, consistent with DEGKM97 Lemma 4.4, not a proof of it)
        assert!(clean > 10 && broken > 10, "clean {clean} broken {broken}");
        // pair counts were compared in all 4000 cases; triple counts only where the join is injective
        assert_eq!(
            (compared, skipped),
            (3386, 614),
            "compared {compared} skipped {skipped}"
        );
    }

    #[test]
    fn cla_h_family_is_strongly_sunflower_free() {
        let f = Family::new(data::H.to_vec(), 11);
        assert_eq!(f.masks.len(), 121);
        assert_eq!(check_block(&f).nonconstant, 0);
    }

    #[test]
    fn du_block_known_answer() {
        let f = Family::new(data::du_block(), data::NBITS);
        let r = check_block(&f);
        assert_eq!(r.size, 105_476);
        assert_eq!(r.ports, [[16008, 26417], [26417, 36634]]);
        assert_eq!(r.nonconstant, 0);
        assert_eq!(r.glued_nonconstant, 0);
    }

    #[test]
    fn fultz_block_known_answer() {
        let f = Family::new(data::fultz_block(), data::NBITS);
        let r = check_block(&f);
        assert_eq!(r.size, 105_486);
        assert_eq!(r.ports, [[16010, 26421], [26421, 36634]]);
        assert_eq!(r.nonconstant, 0);
        assert_eq!(r.glued_pairs, 5_350_973_410);
        // the chain formula at k = 2: 1^T M^2 1 with M = [[N01, N00], [N11, N10]] equals the join size
        let m = [[26421u64, 16010], [36634, 26421]];
        let m2 = [
            [
                m[0][0] * m[0][0] + m[0][1] * m[1][0],
                m[0][0] * m[0][1] + m[0][1] * m[1][1],
            ],
            [
                m[1][0] * m[0][0] + m[1][1] * m[1][0],
                m[1][0] * m[0][1] + m[1][1] * m[1][1],
            ],
        ];
        assert_eq!(m2[0][0] + m2[0][1] + m2[1][0] + m2[1][1], r.glued_pairs);
        assert_eq!(r.glued_nonconstant, 0);
    }

    #[test]
    fn negative_controls_are_rejected() {
        let base = data::fultz_block();
        let f = Family::new(base.clone(), data::NBITS);
        // a superset of a member (Sperner), and the full set
        let m = base[0];
        let sup = m | (1 << 25) | (1 << 24) | (1 << 2);
        for x in [sup, (1u32 << 26) - 1, 0] {
            assert!(
                f.masks.binary_search(&x).is_err(),
                "control {x} already in F"
            );
            let mut e = base.clone();
            e.push(x);
            assert!(check_block(&Family::new(e, data::NBITS)).nonconstant > 0);
        }
    }
}

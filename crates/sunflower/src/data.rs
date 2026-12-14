//! Du's 26-point block [DuC492026] and Fultz's ten additions [FultzC492026]. The lists X, E1, E2, H
//! are copied from Fultz's verifier (fitchmultz/c49a-sunflower-capacity@313ca12, verify_uncompressed.py),
//! and the expansion is a Rust port of its `expand()`.
//! Layout of a set: core c (6 bits, ports = bits 0 and 1) | u << 6 | v << 16 (two 10-bit pendants).

pub const X: [u32; 27] = [
    3, 30, 46, 53, 57, 77, 85, 90, 102, 105, 114, 124, 141, 150, 153, 165, 170, 178, 188, 198, 202,
    209, 220, 225, 236, 244, 248,
];
pub const E1: [u32; 6] = [94, 110, 214, 234, 242, 252];
pub const E2: [u32; 6] = [109, 117, 173, 185, 241, 252];
/// The 121-set family on 11 points of [Cla2026], bit 0 = root.
pub const H: [u32; 121] = [
    127, 223, 233, 254, 285, 375, 379, 431, 443, 446, 463, 466, 487, 501, 508, 570, 583, 637, 671,
    687, 701, 731, 750, 755, 757, 758, 815, 823, 859, 862, 875, 877, 886, 892, 919, 926, 932, 947,
    953, 973, 974, 981, 985, 995, 1002, 1016, 1087, 1135, 1140, 1166, 1211, 1213, 1239, 1245, 1255,
    1267, 1274, 1315, 1342, 1359, 1367, 1374, 1389, 1401, 1402, 1431, 1435, 1453, 1461, 1462, 1483,
    1497, 1500, 1510, 1514, 1516, 1521, 1567, 1591, 1629, 1630, 1643, 1646, 1651, 1657, 1681, 1703,
    1707, 1718, 1724, 1739, 1741, 1750, 1754, 1765, 1772, 1784, 1807, 1819, 1838, 1845, 1849, 1852,
    1864, 1875, 1877, 1893, 1894, 1906, 1927, 1933, 1946, 1948, 1961, 1962, 1970, 1987, 1990, 2004,
    2017, 2032,
];
pub const FULTZ_U_FULL: [u32; 5] = [5, 6, 18, 33, 48];
pub const FULTZ_V_FULL: [u32; 5] = [6, 9, 12, 33, 34];

pub const NBITS: u32 = 26;

pub fn pack(c: u32, u: u32, v: u32) -> u32 {
    c | (u << 6) | (v << 16)
}

/// P_b = { h >> 1 : h in H, root bit of h != b }.
pub fn pendant(b: u32) -> Vec<u32> {
    H.iter()
        .filter(|&&h| (h & 1) != b)
        .map(|&h| h >> 1)
        .collect()
}

/// Du's block (105,476 sets).
pub fn du_block() -> Vec<u32> {
    let p = [pendant(0), pendant(1)];
    let mut out = Vec::new();
    for &x in &X {
        let (i, j, c) = (x & 1, (x >> 1) & 1, x >> 2);
        for &u in &p[i as usize] {
            for &v in &p[j as usize] {
                out.push(pack(c, u, v));
            }
        }
    }
    for &x in &E1 {
        for &v in &p[((x >> 1) & 1) as usize] {
            out.push(pack(x >> 2, 0, v));
        }
    }
    for &x in &E2 {
        for &u in &p[(x & 1) as usize] {
            out.push(pack(x >> 2, u, 0));
        }
    }
    out
}

/// Fultz's block: Du's plus ten sets with one full and one empty pendant (105,486 sets).
pub fn fultz_block() -> Vec<u32> {
    let mut out = du_block();
    out.extend(FULTZ_U_FULL.iter().map(|&c| pack(c, 1023, 0)));
    out.extend(FULTZ_V_FULL.iter().map(|&c| pack(c, 0, 1023)));
    out
}

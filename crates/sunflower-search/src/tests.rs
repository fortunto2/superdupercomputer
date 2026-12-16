use super::*;
use sunflower::{brute_nonconstant, check_block, data};

#[test]
fn addable_matches_brute_force_on_random_families() {
    // xorshift, deterministic
    let mut s = 0x9E3779B97F4A7C15u64;
    let mut rnd = || {
        s ^= s << 13;
        s ^= s >> 7;
        s ^= s << 17;
        s
    };
    let mut tested = 0;
    for _ in 0..200 {
        let nbits = 4 + (rnd() % 6) as u32;
        let k = 2 + (rnd() % 20) as usize;
        let mut m: Vec<u32> = (0..k)
            .map(|_| (rnd() as u32) & ((1 << nbits) - 1))
            .collect();
        m.sort_unstable();
        m.dedup();
        let f = Family::new(m.clone(), nbits);
        if check_block(&f).nonconstant != 0 {
            continue;
        }
        for x in 0..(1u32 << nbits) {
            if m.contains(&x) {
                continue;
            }
            let mut e = m.clone();
            e.push(x);
            assert_eq!(addable(&f, x), brute_nonconstant(&e) == 0, "{m:?} + {x}");
            tested += 1;
        }
    }
    assert!(
        tested > 100,
        "too few sunflower-free random families: {tested}"
    );
}

#[test]
fn negative_controls_are_not_addable() {
    let base = data::fultz_block();
    let f = Family::new(base.clone(), data::NBITS);
    let sup = base[0] | (1 << 25) | (1 << 24) | (1 << 2);
    for x in [sup, (1u32 << 26) - 1, 0] {
        assert!(
            f.masks.binary_search(&x).is_err(),
            "control {x} already in F"
        );
        assert!(!addable(&f, x));
    }
    // Fultz's additions are each addable to Du's block
    let du = Family::new(data::du_block(), data::NBITS);
    for &c in &data::FULTZ_U_FULL {
        assert!(addable(&du, data::pack(c, 1023, 0)));
    }
}

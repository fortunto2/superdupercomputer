use super::*;
use serde::Deserialize;
#[derive(Deserialize)]
#[allow(non_snake_case)]
struct Cert {
    b: u64,
    W: u64,
    T0: u64,
    groups: Option<Vec<(Vec<u64>, u64)>>,
    base: Option<Vec<u64>>,
    clusters: Option<HashMap<u64, Vec<u64>>>,
    coupled: Option<HashMap<u64, Vec<(u64, u64)>>>,
    frac_units: Vec<(u64, u64)>,
    frac_mgroups: Vec<Vec<u64>>,
}
pub fn check(name: &str) {
    let b = name.split('_').next().unwrap().parse::<u64>().unwrap();
    assert_eq!(order(2, 23205), 24);
    let dir = std::env::args().nth(2).unwrap();
    let f = std::fs::read(format!("{dir}/cert_b{name}.json")).unwrap();
    let c: Cert = serde_json::from_slice(&f).unwrap();
    assert_eq!((c.b, c.W), (b, lcm(2, b)));
    let mut seen = HashSet::new();
    let mut max = 0;
    let mut visit = |q| {
        assert!(
            q < 1_000_000_000 && prime(q) && gcd(q, c.W) == 1 && seen.insert(q),
            "{q}"
        );
        let o = order(b, q);
        max = max.max(o);
        o
    };
    let mut t = 1;
    if name == "2_sota" {
        for q in c.base.unwrap() {
            t = lcm(t, visit(q))
        }
        for (l, qs) in c.clusters.unwrap() {
            assert!(prime(l) && gcd(l, t) == 1);
            for q in qs {
                assert_eq!(visit(q), l)
            }
        }
        for (l, qs) in c.coupled.unwrap() {
            assert!(prime(l) && gcd(l, t) == 1);
            for (q, d) in qs {
                assert!(d > 1 && gcd(d, l) == 1);
                assert_eq!(visit(q), l * d)
            }
        }
    } else {
        for (qs, l) in c.groups.unwrap() {
            assert!(!qs.is_empty());
            for q in qs {
                assert_eq!(l % visit(q), 0)
            }
            t = lcm(t, l)
        }
    }
    assert_eq!(t, c.T0);
    for (q, d) in c.frac_units {
        assert!(d > 1);
        assert_eq!(visit(q), d)
    }
    for qs in c.frac_mgroups {
        assert!(qs.len() >= 2);
        for q in qs {
            assert!(visit(q) > 1)
        }
    }
    println!("{name} primes={} T0={t} maximum order={max}", seen.len())
}

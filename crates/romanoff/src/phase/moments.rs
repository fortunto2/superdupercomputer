use super::laws::{Gap, Law};
use num_bigint::BigInt;
use num_rational::BigRational;
use num_traits::ToPrimitive;
use std::collections::BTreeMap;

const U: u128 = 1 << 60;
fn down(x: u128) -> u128 {
    x >> 60
}
fn up(x: u128) -> u128 {
    x.div_ceil(U)
}

// Enclose the unnormalized probability, first and second moments in each bin.
// Unshifted products are added before rounding, once per output bin.
#[derive(Clone, Copy, Default)]
struct Cell {
    p: u128,
    ph: u128,
    m: u128,
    mh: u128,
    sh: u128,
}
impl Cell {
    fn add(&mut self, a: Cell, b: Cell) {
        self.p += a.p * b.p;
        self.ph += a.ph * b.ph;
        self.m += a.m * b.m;
        self.mh += a.mh * b.mh;
        self.sh += a.sh * b.sh;
    }
    fn finish(&mut self) {
        self.p = down(self.p);
        self.ph = up(self.ph);
        self.m = down(self.m);
        self.mh = up(self.mh);
        self.sh = up(self.sh);
    }
    fn point(w: u128, total: u128, n: u128, d: u128) -> Self {
        let p = w * U / total;
        let ph = (w * U).div_ceil(total);
        let m = p * n / d;
        let mh = (ph * n).div_ceil(d);
        Self {
            p,
            ph,
            m,
            mh,
            sh: (mh * n).div_ceil(d),
        }
    }
}
pub struct Product {
    grid: Vec<u128>,
    bins: Vec<Cell>,
    prefix: Vec<Cell>,
}
impl Product {
    pub fn new(g: usize, atoms: &str) -> Self {
        // The geometric grid is only a partition heuristic. No log accuracy
        // is needed. Dropped tails have nonnegative gap for every base state.
        let mut grid = vec![U];
        for i in 0..2 * g {
            grid.push(grid[i] - grid[i] / g as u128);
        }
        let mut law = Self {
            bins: vec![Cell::default(); grid.len()],
            grid,
            prefix: vec![],
        };
        let mut mass = 0;
        for line in atoms.lines().skip(1) {
            let (h, w) = line.split_once(' ').unwrap();
            let h: u128 = h.parse().unwrap();
            let w: u128 = w.parse().unwrap();
            mass += w;
            let j = law.index(h, 4 * U);
            let a = Cell::point(w, 4 * U, h, 4 * U);
            if let Some(b) = law.bins.get_mut(j) {
                b.add(a, Cell::point(1, 1, 1, 1))
            }
        }
        assert!(mass <= 4 * U);
        for b in &mut law.bins {
            b.finish()
        }
        law
    }
    fn index(&self, n: u128, d: u128) -> usize {
        self.grid.partition_point(|&x| x * d > n * U)
    }
    pub fn multiply(&mut self, law: Law) {
        let mut next = vec![Cell::default(); self.bins.len()];
        for (n, w) in law.counts {
            let d = law.len as u128;
            let shift = self.index(n as u128, d);
            let c = Cell::point(w as u128, law.total as u128, n as u128, d);
            for (a, b) in next[shift..].iter_mut().zip(&self.bins) {
                if b.ph != 0 {
                    a.add(*b, c)
                }
            }
        }
        for b in &mut next {
            b.finish()
        }
        self.bins = next;
    }
    pub fn prepare(&mut self) {
        let mut sum = Cell::default();
        self.prefix.push(sum);
        for b in &self.bins {
            sum.p += b.p;
            sum.ph += b.ph;
            sum.m += b.m;
            sum.mh += b.mh;
            self.prefix.push(sum);
        }
        assert!(sum.ph <= U);
        eprintln!("retained mass >= {}/{}", sum.p, U);
    }
    // t in [lo,hi]/U. Either sign gives a lower bound on |1-tH|,
    // even if binning put a sample on the wrong side of the cusp.
    fn lower(&self, lo: u128, hi: u128) -> u128 {
        let i = self.grid.partition_point(|&h| h * lo > U * U);
        let a = self.prefix[i];
        let all = self.prefix.last().unwrap();
        (down(lo * a.m) + all.p - a.p).saturating_sub(a.ph + up(hi * (all.mh - a.mh)))
    }
    // On each bin, Cauchy gives integral |1-tH| <= sqrt(p integral (1-tH)^2).
    fn upper(&self, lo: u128, hi: u128) -> u128 {
        self.bins
            .iter()
            .filter(|b| b.ph != 0)
            .map(|b| {
                let square = b.ph + up(hi * up(hi * b.sh)) - 2 * down(lo * b.m);
                let z = b.ph * square;
                if z == 0 {
                    0
                } else {
                    (z - 1).isqrt() + 1
                }
            })
            .sum()
    }
    pub fn gain(
        &self,
        gap: Gap,
        k: &BigRational,
        den: u64,
        phases: u64,
        mass: u128,
    ) -> BigRational {
        // Check cancellation before using the absolute-value formula.
        let totals = |law: &BTreeMap<u64, u128>| {
            (
                law.values().sum::<u128>(),
                law.iter()
                    .map(|(&x, &w)| BigInt::from(x) * BigInt::from(w))
                    .sum::<BigInt>(),
            )
        };
        assert_eq!(totals(&gap.coarse), totals(&gap.fine));
        assert!(gap.coarse.values().sum::<u128>() <= mass * phases as u128);
        let factor = k * BigInt::from(2 * U) / BigInt::from(den);
        let sum = |terms: BTreeMap<u64, u128>, bound: fn(&Self, u128, u128) -> u128| -> BigInt {
            terms
                .into_iter()
                .map(|(x, w)| {
                    let t = &factor * BigInt::from(x);
                    let lo = t.to_integer().to_u128().unwrap();
                    BigInt::from(bound(self, lo, lo + 1)) * BigInt::from(w)
                })
                .sum()
        };
        // min(1/2,y)=(1+2y-|1-2y|)/4. The linear terms cancel.
        let diff = sum(gap.fine, Self::lower) - sum(gap.coarse, Self::upper);
        BigRational::new(
            diff.max(BigInt::from(0)), // Jensen even on very coarse grids
            BigInt::from(4 * U) * BigInt::from(mass) * BigInt::from(phases),
        )
    }
}

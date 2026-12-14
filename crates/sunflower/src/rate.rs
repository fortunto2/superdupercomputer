//! Chain growth rate of a block, exact.
//!
//! Opposite-port gluing of k copies gives L_k = 1^T M^k 1 sets on period*k + 2 points, with
//! M = [[N01, N00], [N11, N10]] (N = port matrix, rows = left bit, columns = right bit).
//! rho(M) = (T + sqrt(T^2 - 4D)) / 2, T = N01 + N10, D = N01*N10 - N00*N11, and the rate is
//! rho^(1/period). All comparisons below are in exact integers.

use num_bigint::BigInt;
use num_traits::{One, Signed, Zero};

/// Trace and discriminant (T, T^2 - 4D) of M.
pub fn trace_disc(n: [[u64; 2]; 2]) -> (BigInt, BigInt) {
    let (n00, n01, n10, n11) = (
        BigInt::from(n[0][0]),
        BigInt::from(n[0][1]),
        BigInt::from(n[1][0]),
        BigInt::from(n[1][1]),
    );
    let t = &n01 + &n10;
    let d = &n01 * &n10 - &n00 * &n11;
    let disc = &t * &t - BigInt::from(4) * d;
    (t, disc)
}

/// Exact test p/q_den < rho(M)^(1/period), i.e. 2 (p/q)^period - T < sqrt(disc).
pub fn rate_exceeds(n: [[u64; 2]; 2], period: u32, p: &BigInt, den: &BigInt) -> bool {
    let (t, disc) = trace_disc(n);
    let dp = den.pow(period);
    // lhs = 2 p^period - T den^period, compare lhs < sqrt(disc) * den^period
    let lhs = BigInt::from(2) * p.pow(period) - &t * &dp;
    if lhs.is_negative() {
        return true;
    }
    &lhs * &lhs < disc * &dp * &dp
}

/// Exact test p/den <= rho(M)^(1/period) (non-strict; used for the floor).
pub fn rate_at_least(n: [[u64; 2]; 2], period: u32, p: &BigInt, den: &BigInt) -> bool {
    let (t, disc) = trace_disc(n);
    let dp = den.pow(period);
    let lhs = BigInt::from(2) * p.pow(period) - &t * &dp;
    if lhs.is_negative() {
        return true;
    }
    &lhs * &lhs <= disc * &dp * &dp
}

/// floor(rate * 10^digits): the largest m with m/10^digits <= rate, by bisection on the exact test.
pub fn rate_floor(n: [[u64; 2]; 2], period: u32, digits: u32) -> BigInt {
    let den = BigInt::from(10).pow(digits);
    let mut lo = BigInt::zero();
    let mut hi = den.clone();
    while rate_at_least(n, period, &hi, &den) {
        hi *= 2;
    }
    // invariant: lo/den <= rate < hi/den
    while &hi - &lo > BigInt::one() {
        let mid: BigInt = (&lo + &hi) / 2;
        if rate_at_least(n, period, &mid, &den) {
            lo = mid;
        } else {
            hi = mid;
        }
    }
    lo
}

#[cfg(test)]
mod tests {
    use super::*;

    const FULTZ: [[u64; 2]; 2] = [[16010, 26421], [26421, 36634]];
    const DU: [[u64; 2]; 2] = [[16008, 26417], [26417, 36634]];

    #[test]
    fn fultz_rate_certified() {
        let den = BigInt::from(10u64.pow(15));
        assert!(rate_exceeds(
            FULTZ,
            24,
            &BigInt::from(1_570_435_863_839_853u64),
            &den
        ));
        // Du's decimal is beaten, Fultz's next decimal is not reached
        assert!(rate_exceeds(
            DU,
            24,
            &BigInt::from(1_570_428_740_017_865u64),
            &den
        ));
        assert!(!rate_exceeds(
            DU,
            24,
            &BigInt::from(1_570_435_863_839_853u64),
            &den
        ));
        let fl = rate_floor(FULTZ, 24, 15);
        assert_eq!(fl, BigInt::from(1_570_435_863_839_853u64));
    }

    #[test]
    fn floor_is_exact_at_a_representable_rate() {
        // N01 = N10 = 2, N00 * N11 = 4: T = 4, disc = 16, rho = 4 exactly
        let n = [[1, 2], [2, 4]];
        // period 2: rate = sqrt(4) = 2 exactly
        assert_eq!(rate_floor(n, 2, 6), BigInt::from(2_000_000u64));
        assert!(!rate_exceeds(n, 2, &BigInt::from(2u64), &BigInt::one()));
        assert!(rate_at_least(n, 2, &BigInt::from(2u64), &BigInt::one()));
    }

    #[test]
    fn radicand() {
        assert_eq!(16010u64 * 36634, 586_510_340);
    }
}

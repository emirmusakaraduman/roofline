//! Pure, side-effect-free oracle logic (unit-testable natively).
use crate::errors::OracleError;
use crate::state::MAX_PUBLISHERS;
use anchor_lang::prelude::*;

/// Sanity upper bound on a submitted value (1e9 index points at 1e6 scale).
pub const MAX_VALUE: u64 = 1_000_000_000_000_000;
/// Shortest timelock accepted at feed creation. The `production` feature enforces the 48 h default of the
/// spec; the devnet build keeps 60 s so the demo can show a timelock quickly.
#[cfg(feature = "production")]
pub const MIN_TIMELOCK_SECS: i64 = 48 * 3_600;
#[cfg(not(feature = "production"))]
pub const MIN_TIMELOCK_SECS: i64 = 60;

/// Median; even counts average the two middle values (floor).
pub fn median(values: &[u64]) -> Option<u64> {
    if values.is_empty() {
        return None;
    }
    let mut v = values.to_vec();
    v.sort_unstable();
    let n = v.len();
    if n % 2 == 1 {
        v.get(n / 2).copied()
    } else {
        let lo = *v.get(n / 2 - 1)? as u128;
        let hi = *v.get(n / 2)? as u128;
        u64::try_from((lo + hi) / 2).ok()
    }
}

/// True if |value - reference| <= reference * bps / 10_000 (exact, no division).
pub fn within_deviation(value: u64, reference: u64, bps: u16) -> bool {
    let diff = value.abs_diff(reference) as u128;
    diff * 10_000u128 <= (reference as u128) * (bps as u128)
}

/// Circuit breaker: true if the move from `prev` to `new` exceeds `bps`.
pub fn breaker_tripped(prev: u64, new: u64, bps: u16) -> bool {
    prev != 0 && !within_deviation(new, prev, bps)
}

/// YYYYMM with year 1900..=2200 and month 1..=12.
pub fn valid_period(p: u32) -> bool {
    let (year, month) = (p / 100, p % 100);
    (1900..=2200).contains(&year) && (1..=12).contains(&month)
}

/// Current YYYYMM from a unix timestamp (UTC, proleptic Gregorian); None for negative timestamps.
pub fn yyyymm_from_unix(ts: i64) -> Option<u32> {
    if ts < 0 {
        return None;
    }
    let z = ts / 86_400 + 719_468;
    let era = z / 146_097;
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1_460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = yoe + era * 400 + if month <= 2 { 1 } else { 0 };
    u32::try_from(year * 100 + month).ok()
}

/// A period may not be later than the current calendar month (review R-03): stops publishers from
/// racing through future periods to walk the value past the per-period circuit breaker.
/// The month right after `p` (YYYYMM), rolling the year over; None if `p` is not a valid period.
pub fn next_period(p: u32) -> Option<u32> {
    if !valid_period(p) {
        return None;
    }
    Some(if p % 100 == 12 { (p / 100 + 1) * 100 + 1 } else { p + 1 })
}

pub fn period_not_future(period: u32, now: i64) -> bool {
    matches!(yyyymm_from_unix(now), Some(cur) if period <= cur)
}

/// 1..=7 unique non-default publishers; threshold a strict majority.
pub fn validate_publisher_set(publishers: &[Pubkey], threshold: u8) -> Result<()> {
    let n = publishers.len();
    require!((1..=MAX_PUBLISHERS).contains(&n), OracleError::InvalidPublisherSet);
    for (i, p) in publishers.iter().enumerate() {
        require!(*p != Pubkey::default(), OracleError::InvalidPublisherSet);
        require!(
            !publishers.iter().skip(i + 1).any(|q| q == p),
            OracleError::InvalidPublisherSet
        );
    }
    let t = threshold as usize;
    require!((1..=n).contains(&t) && t * 2 > n, OracleError::InvalidThreshold);
    Ok(())
}

#[cfg(test)]
mod tests {
    #[test]
    fn next_period_rolls_over_and_rejects_invalid() {
        assert_eq!(super::next_period(202609), Some(202610));
        assert_eq!(super::next_period(202612), Some(202701));
        assert_eq!(super::next_period(202613), None);
        assert_eq!(super::next_period(0), None);
    }

    use super::*;

    #[test]
    fn median_odd_even_single_empty() {
        assert_eq!(median(&[]), None);
        assert_eq!(median(&[7]), Some(7));
        assert_eq!(median(&[3, 1, 2]), Some(2));
        assert_eq!(median(&[4, 1, 2, 3]), Some(2)); // (2+3)/2 floor
        assert_eq!(median(&[u64::MAX, u64::MAX]), Some(u64::MAX)); // no overflow
    }

    #[test]
    fn deviation_boundaries() {
        // 50 bps of 1_000_000 = 5_000
        assert!(within_deviation(1_005_000, 1_000_000, 50));
        assert!(!within_deviation(1_005_001, 1_000_000, 50));
        assert!(within_deviation(995_000, 1_000_000, 50));
        assert!(!within_deviation(994_999, 1_000_000, 50));
        assert!(within_deviation(0, 0, 0));
        assert!(!within_deviation(1, 0, 10_000));
        assert!(within_deviation(u64::MAX, u64::MAX, 0)); // no overflow
        assert!(!within_deviation(0, u64::MAX, 9_999));
    }

    #[test]
    fn breaker() {
        assert!(!breaker_tripped(0, 123, 500)); // no previous value
        assert!(!breaker_tripped(1_000_000, 1_050_000, 500)); // exactly 5%
        assert!(breaker_tripped(1_000_000, 1_050_001, 500));
        assert!(breaker_tripped(1_000_000, 949_999, 500));
    }

    #[test]
    fn periods() {
        assert!(valid_period(202401));
        assert!(valid_period(202412));
        assert!(!valid_period(202400));
        assert!(!valid_period(202413));
        assert!(!valid_period(0));
        assert!(!valid_period(189912));
        assert!(!valid_period(220101));
        assert!(!valid_period(u32::MAX));
    }

    #[test]
    fn calendar_month_from_unix() {
        assert_eq!(yyyymm_from_unix(0), Some(197001));
        assert_eq!(yyyymm_from_unix(1_700_000_000), Some(202311));
        assert_eq!(yyyymm_from_unix(1_709_251_199), Some(202402)); // 2024-02-29 23:59:59
        assert_eq!(yyyymm_from_unix(1_709_251_200), Some(202403));
        assert_eq!(yyyymm_from_unix(-1), None);
        assert!(period_not_future(202311, 1_700_000_000));
        assert!(!period_not_future(202312, 1_700_000_000));
    }

    fn keys(n: usize) -> Vec<Pubkey> {
        (1..=n).map(|i| Pubkey::new_from_array([i as u8; 32])).collect()
    }

    #[test]
    fn publisher_sets() {
        assert!(validate_publisher_set(&keys(3), 2).is_ok());
        assert!(validate_publisher_set(&keys(1), 1).is_ok());
        assert!(validate_publisher_set(&keys(7), 4).is_ok());
        assert!(validate_publisher_set(&keys(7), 3).is_err()); // not a majority
        assert!(validate_publisher_set(&keys(3), 1).is_err());
        assert!(validate_publisher_set(&keys(3), 4).is_err());
        assert!(validate_publisher_set(&keys(3), 0).is_err());
        assert!(validate_publisher_set(&[], 1).is_err());
        assert!(validate_publisher_set(&keys(8), 5).is_err());
        let mut dup = keys(3);
        dup[2] = dup[0];
        assert!(validate_publisher_set(&dup, 2).is_err());
        let mut zero = keys(3);
        zero[1] = Pubkey::default();
        assert!(validate_publisher_set(&zero, 2).is_err());
    }
}

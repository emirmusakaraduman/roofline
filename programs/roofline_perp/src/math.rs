//! Pure fixed-point math. No account access. Every function is `checked`; rounding always
//! favors the protocol (user pays rounded up, user receives rounded down).
//!
//! Units
//! - price: USDC atoms per 1.0 index unit (the index is 1e6 fixed point and collateral has
//!   6 decimals, so 351.779522 -> 351_779_522 atoms).
//! - size: index units, 1e6 fixed point (1_000_000 = exposure to 1.0 index unit).
//! - amount: USDC atoms = size * price / 1e6.
use crate::errors::PerpError;
use anchor_lang::prelude::*;

pub const SIZE_SCALE: i128 = 1_000_000;
pub const BPS: i128 = 10_000;
pub const SECS_PER_DAY: i128 = 86_400;
/// Funding rate is stored per second at 1e15.
pub const RATE_SCALE: i128 = 1_000_000_000_000_000;
/// Funding index scale: rate(1e15) * price * dt / 1000 -> 1e12.
pub const INDEX_DIV: i128 = 1_000;
pub const INDEX_SCALE: i128 = 1_000_000_000_000;
pub const RATIO_SCALE: i128 = 1_000_000_000;

/// a*b/c with explicit rounding (up = toward +inf, else toward -inf). c must be > 0.
pub fn mul_div(a: i128, b: i128, c: i128, up: bool) -> Result<i128> {
    require!(c > 0, PerpError::MathOverflow);
    let p = a.checked_mul(b).ok_or(PerpError::MathOverflow)?;
    let q = p / c;
    let r = p % c;
    let adj: i128 = if r == 0 {
        0
    } else if up {
        if p > 0 {
            1
        } else {
            0
        }
    } else if p < 0 {
        -1
    } else {
        0
    };
    Ok(q.checked_add(adj).ok_or(PerpError::MathOverflow)?)
}

pub fn to_u64(x: i128) -> Result<u64> {
    Ok(u64::try_from(x).map_err(|_| PerpError::MathOverflow)?)
}

/// Fill price for moving skew from `skew_before` to `skew_after`:
/// index * (1 + avg_skew / skew_scale). Buyers (increasing skew side) round up, sellers down.
pub fn fill_price(
    index: u64,
    skew_before: i128,
    skew_after: i128,
    skew_scale: u64,
    round_up: bool,
) -> Result<u64> {
    let s2 = (skew_scale as i128).checked_mul(2).ok_or(PerpError::MathOverflow)?;
    let num = s2
        .checked_add(skew_before)
        .and_then(|x| x.checked_add(skew_after))
        .ok_or(PerpError::MathOverflow)?;
    require!(num > 0, PerpError::MathOverflow);
    to_u64(mul_div(index as i128, num, s2, round_up)?)
}

/// Unrealized PnL of `size` (signed) entered at `entry`, valued at `price`. Rounds toward -inf.
pub fn position_pnl(size: i128, entry: u64, price: u64) -> Result<i128> {
    let diff = (price as i128)
        .checked_sub(entry as i128)
        .ok_or(PerpError::MathOverflow)?;
    mul_div(size, diff, SIZE_SCALE, false)
}

/// Notional in atoms, rounded up.
pub fn notional_up(size_abs: i128, price: u64) -> Result<i128> {
    mul_div(size_abs, price as i128, SIZE_SCALE, true)
}

/// Fraction of a notional (bps), rounded up.
pub fn bps_up(amount: i128, bps: u16) -> Result<i128> {
    mul_div(amount, bps as i128, BPS, true)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FundingState {
    pub rate: i128,
    pub index: i128,
    pub last_ts: i64,
}

/// Velocity-based funding. The rate drifts with skew; the index integrates rate * price.
/// rate' = clamp(rate + ratio * velocity * dt, +-cap); index += avg(rate, rate') * price * dt.
pub fn advance_funding(
    fs: FundingState,
    now: i64,
    skew: i128,
    skew_scale: u64,
    velocity_daily: u64,
    cap_daily: u64,
    price: u64,
) -> Result<FundingState> {
    let dt = (now as i128).checked_sub(fs.last_ts as i128).ok_or(PerpError::MathOverflow)?;
    if dt <= 0 {
        return Ok(fs);
    }
    require!(skew_scale > 0, PerpError::MathOverflow);
    let ratio9 = skew
        .checked_mul(RATIO_SCALE)
        .ok_or(PerpError::MathOverflow)?
        / (skew_scale as i128);
    let ratio9 = ratio9.clamp(-RATIO_SCALE, RATIO_SCALE);
    let cap = (cap_daily as i128)
        .checked_mul(RATE_SCALE / 1_000_000)
        .ok_or(PerpError::MathOverflow)?
        / SECS_PER_DAY;
    let drate = ratio9
        .checked_mul(velocity_daily as i128)
        .and_then(|x| x.checked_mul(dt))
        .ok_or(PerpError::MathOverflow)?
        / (SECS_PER_DAY * SECS_PER_DAY);
    let new_rate = fs.rate.checked_add(drate).ok_or(PerpError::MathOverflow)?.clamp(-cap, cap);
    let avg = fs.rate.checked_add(new_rate).ok_or(PerpError::MathOverflow)? / 2;
    let d_idx = avg
        .checked_mul(price as i128)
        .and_then(|x| x.checked_mul(dt))
        .ok_or(PerpError::MathOverflow)?
        / INDEX_DIV;
    Ok(FundingState {
        rate: new_rate,
        index: fs.index.checked_add(d_idx).ok_or(PerpError::MathOverflow)?,
        last_ts: now,
    })
}

/// Funding owed by a position since `last_index`. Positive = the user pays. Rounds toward +inf:
/// payments up, receipts toward zero.
pub fn funding_owed(size: i128, index_now: i128, index_last: i128) -> Result<i128> {
    let diff = index_now.checked_sub(index_last).ok_or(PerpError::MathOverflow)?;
    mul_div(size, diff, SIZE_SCALE * INDEX_SCALE, true)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mul_div_rounding() {
        assert_eq!(mul_div(7, 1, 2, false).unwrap(), 3);
        assert_eq!(mul_div(7, 1, 2, true).unwrap(), 4);
        assert_eq!(mul_div(-7, 1, 2, false).unwrap(), -4);
        assert_eq!(mul_div(-7, 1, 2, true).unwrap(), -3);
        assert_eq!(mul_div(6, 1, 2, true).unwrap(), 3);
        assert_eq!(mul_div(-6, 1, 2, false).unwrap(), -3);
        assert_eq!(mul_div(0, 5, 3, true).unwrap(), 0);
        assert!(mul_div(1, 1, 0, true).is_err());
        assert!(mul_div(i128::MAX, 2, 1, true).is_err());
    }

    #[test]
    fn fill_price_premium_and_bounds() {
        let idx = 350_000_000u64;
        // flat skew -> index
        assert_eq!(fill_price(idx, 0, 0, 1_000_000_000, true).unwrap(), idx);
        // buying into positive skew pays a premium: avg skew = 5% of scale -> +5%
        let up = fill_price(idx, 0, 100_000_000, 1_000_000_000, true).unwrap();
        assert_eq!(up, 350_000_000 + 350_000_000 / 20);
        // selling into negative skew gets a discount
        let dn = fill_price(idx, 0, -100_000_000, 1_000_000_000, false).unwrap();
        assert_eq!(dn, 350_000_000 - 350_000_000 / 20);
        // rounding: round_up >= round_down
        let a = fill_price(333_333_333, 0, 7, 1_000, true).unwrap();
        let b = fill_price(333_333_333, 0, 7, 1_000, false).unwrap();
        assert!(a >= b);
        // degenerate: factor <= 0 rejected
        assert!(fill_price(idx, -1_000, -1_000, 1_000, true).is_err());
    }

    #[test]
    fn pnl_rounds_against_user() {
        // long 1.5 units, +1 atom/unit move: 1.5 atoms -> profit floors to 1
        assert_eq!(position_pnl(1_500_000, 100, 101).unwrap(), 1);
        // short 1.5 units, same move: loss of 1.5 -> rounds to -2 (against user)
        assert_eq!(position_pnl(-1_500_000, 100, 101).unwrap(), -2);
        assert_eq!(position_pnl(1_000_000, 100, 100).unwrap(), 0);
        assert_eq!(position_pnl(2_000_000, 100, 90).unwrap(), -20);
    }

    #[test]
    fn notional_and_bps_round_up() {
        assert_eq!(notional_up(1_000_000, 350_000_000).unwrap(), 350_000_000);
        assert_eq!(notional_up(1, 1).unwrap(), 1); // dust notional rounds up
        assert_eq!(bps_up(1, 1).unwrap(), 1);
        assert_eq!(bps_up(10_000, 3300).unwrap(), 3300);
    }

    #[test]
    fn funding_sign_cap_and_noop() {
        let fs = FundingState { rate: 0, index: 0, last_ts: 1_000 };
        // no time passed -> unchanged
        assert_eq!(advance_funding(fs, 1_000, 5, 10, 50_000, 100_000, 1).unwrap(), fs);
        // long-heavy skew -> positive rate and index grows (longs pay)
        let a = advance_funding(fs, 1_000 + 3_600, 500_000_000, 1_000_000_000, 50_000, 100_000, 350_000_000).unwrap();
        assert!(a.rate > 0 && a.index > 0);
        // short-heavy -> negative
        let b = advance_funding(fs, 1_000 + 3_600, -500_000_000, 1_000_000_000, 50_000, 100_000, 350_000_000).unwrap();
        assert_eq!(b.rate, -a.rate);
        assert_eq!(b.index, -a.index);
        // flat skew keeps rate and index
        let c = advance_funding(fs, 10_000, 0, 1_000_000_000, 50_000, 100_000, 350_000_000).unwrap();
        assert_eq!((c.rate, c.index), (0, 0));
        // cap: huge velocity over a long time saturates at +cap
        let cap = (100_000i128) * (RATE_SCALE / 1_000_000) / SECS_PER_DAY;
        let d = advance_funding(fs, 1_000 + 86_400 * 365, 1_000_000_000, 1_000_000_000, u64::MAX / 1_000_000_000_000, 100_000, 1).unwrap();
        assert_eq!(d.rate, cap);
        // clock going backwards is a no-op
        assert_eq!(advance_funding(fs, 500, 1, 10, 1, 1, 1).unwrap(), fs);
    }

    #[test]
    fn funding_owed_zero_sum_and_rounding() {
        let idx = 10_000_000_000_000_000i128;
        let long = funding_owed(1_000_000, idx, 0).unwrap();
        let short = funding_owed(-1_000_000, idx, 0).unwrap();
        assert!(long > 0 && short < 0);
        // protocol-favoring: what the long pays >= what the short receives
        assert!(long >= -short);
        assert_eq!(funding_owed(0, idx, 0).unwrap(), 0);
        assert_eq!(funding_owed(1_000_000, 5, 5).unwrap(), 0);
        // negative rate: longs receive, rounded toward zero (<= exact)
        assert!(funding_owed(1, -1, 0).unwrap() <= 0);
    }

    /// Golden vectors shared with the app's BigInt port (app/src/lib/math.ts, `npm run test:golden`).
    /// `REGEN_GOLDEN=1 cargo test golden` rewrites tests/golden/math_vectors.json.
    #[test]
    fn golden_vectors_match_app_port() {
        let mut seed: u64 = 0x9E37_79B9_7F4A_7C15;
        let mut next = move |m: i128| -> i128 {
            seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
            ((seed >> 11) as i128) % m
        };
        let mut rows: Vec<String> = Vec::new();
        for i in 0..60 {
            let a = next(2_000_000_000_000) - 1_000_000_000_000;
            let b = next(1_000_000_000) - 400_000_000;
            let c = 1 + next(1_000_000_000_000);
            let up = i % 2 == 0;
            rows.push(format!(r#"["mulDiv","{a}","{b}","{c}",{up},"{}"]"#, mul_div(a, b, c, up).unwrap()));
        }
        for _ in 0..40 {
            let size = next(4_000_000_000) - 2_000_000_000;
            let entry = 1 + next(900_000_000) as u64;
            let price = 1 + next(900_000_000) as u64;
            rows.push(format!(r#"["pnl","{size}","{entry}","{price}","{}"]"#, position_pnl(size, entry, price).unwrap()));
            let sa = size.abs();
            rows.push(format!(r#"["notionalUp","{sa}","{price}","{}"]"#, notional_up(sa, price).unwrap()));
            let bps = (next(10_001)) as u16;
            rows.push(format!(r#"["bpsUp","{sa}","{bps}","{}"]"#, bps_up(sa, bps).unwrap()));
        }
        for i in 0..40 {
            let index = 100_000_000 + next(800_000_000) as u64;
            let scale = 1_000_000 + next(9_000_000_000) as u64;
            let before = next(2 * scale as i128) - scale as i128;
            let after = next(2 * scale as i128) - scale as i128;
            let up = i % 2 == 0;
            let r = fill_price(index, before, after, scale, up).unwrap();
            rows.push(format!(r#"["fillPrice","{index}","{before}","{after}","{scale}",{up},"{r}"]"#));
        }
        for _ in 0..40 {
            let size = next(4_000_000_000) - 2_000_000_000;
            let last = next(1_000_000_000_000_000_000_000);
            let now = last + next(2_000_000_000_000_000_000_000) - 500_000_000_000_000_000_000;
            rows.push(format!(r#"["fundingOwed","{size}","{now}","{last}","{}"]"#, funding_owed(size, now, last).unwrap()));
        }
        let json = format!("[
  {}
]
", rows.join(",
  "));
        let path = concat!(env!("CARGO_MANIFEST_DIR"), "/../../tests/golden/math_vectors.json");
        if std::env::var("REGEN_GOLDEN").is_ok() {
            std::fs::write(path, &json).unwrap();
        }
        let on_disk = std::fs::read_to_string(path).expect("run once with REGEN_GOLDEN=1");
        assert_eq!(on_disk.replace("

", "
"), json, "program math changed: regenerate golden vectors");
    }
}

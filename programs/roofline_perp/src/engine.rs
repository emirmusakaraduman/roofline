//! Market engine: trades, funding settlement, liquidation, LP share math.
//! Operates on plain `Market`/`Position` values (no CPI, no account validation) so it can be
//! unit-tested natively. Handlers in `lib.rs` do the account checks and token transfers.
use crate::errors::PerpError;
use crate::math::*;
use crate::state::*;
use anchor_lang::prelude::*;

fn sub_u64(a: u64, b: u64) -> Result<u64> {
    Ok(a.checked_sub(b).ok_or(PerpError::MathOverflow)?)
}
fn add_u64(a: u64, b: u64) -> Result<u64> {
    Ok(a.checked_add(b).ok_or(PerpError::MathOverflow)?)
}

/// Minimum pool cover of the larger OI side, in bps of its notional (N-03).
pub const POOL_COVER_BPS: u16 = 2_000; // V-03: 20% (was 10%): survives a 20% re-price after a breaker resume

pub fn skew(m: &Market) -> i128 {
    m.long_oi as i128 - m.short_oi as i128
}

// ------------------------------------------------------------------ parameter validation

pub fn validate_params(p: &MarketParams) -> Result<()> {
    let ok = p.skew_scale > 0
        && p.skew_scale <= MAX_SIZE_PARAM
        && p.max_oi > 0
        && p.max_oi <= MAX_SIZE_PARAM
        // V-07: |skew| <= max_oi after reduces/liquidations, so max_oi*2 <= skew_scale keeps fill_price defined
        && (p.max_oi as u128) * 2 <= p.skew_scale as u128
        && p.max_skew > 0
        && p.max_skew <= p.max_oi
        // keeps the fill-price factor within [0.5, 1.5]
        && (p.max_skew as u128) * 2 <= p.skew_scale as u128
        && p.min_size > 0
        && p.min_size <= p.max_skew
        && (2_000..=10_000).contains(&p.init_margin_bps)
        && p.maint_margin_bps >= 100
        && p.maint_margin_bps < p.init_margin_bps
        && p.liq_fee_bps > 0
        && p.liq_fee_bps < p.maint_margin_bps
        && p.trade_fee_bps <= 100
        && p.lp_reserve_bps <= 10_000
        && p.max_funding_rate_daily <= 1_000_000
        && p.max_funding_velocity_daily <= 1_000_000_000
        && (0..=30 * 86_400).contains(&p.lp_cooldown_secs);
    require!(ok, PerpError::InvalidParam);
    Ok(())
}

// ------------------------------------------------------------------ cash movements

/// Moves `cash` between the pool and a trader: positive = trader receives (capped by the pool),
/// negative = trader pays (capped by the trader's collateral; any excess loss is bad debt the pool eats).
pub fn apply_cash(m: &mut Market, p: &mut Position, cash: i128) -> Result<()> {
    if cash >= 0 {
        let pay = to_u64(cash.min(m.lp_assets as i128))?;
        m.lp_assets = sub_u64(m.lp_assets, pay)?;
        p.collateral = add_u64(p.collateral, pay)?;
        m.total_collateral = add_u64(m.total_collateral, pay)?;
    } else {
        let loss = cash.checked_neg().ok_or(PerpError::MathOverflow)?;
        let take = to_u64(loss.min(p.collateral as i128))?;
        p.collateral = sub_u64(p.collateral, take)?;
        m.total_collateral = sub_u64(m.total_collateral, take)?;
        m.lp_assets = add_u64(m.lp_assets, take)?;
    }
    Ok(())
}

// ------------------------------------------------------------------ funding

pub fn advance_market_funding(m: &mut Market, now: i64, price: u64) -> Result<()> {
    let fs = advance_funding(
        FundingState { rate: m.funding_rate, index: m.funding_index, last_ts: m.last_funding_ts },
        now,
        skew(m),
        m.skew_scale,
        m.max_funding_velocity_daily,
        m.max_funding_rate_daily,
        price,
    )?;
    m.funding_rate = fs.rate;
    m.funding_index = fs.index;
    m.last_funding_ts = fs.last_ts;
    Ok(())
}

/// Used while the oracle is not Active: funding does not accrue over the gap.
pub fn freeze_funding(m: &mut Market, now: i64) {
    if now > m.last_funding_ts {
        m.last_funding_ts = now;
    }
}

/// Realizes accrued funding into the position's collateral. Always resyncs `last_funding_index`.
pub fn settle_position_funding(m: &mut Market, p: &mut Position) -> Result<()> {
    let owed = funding_owed(p.size as i128, m.funding_index, p.last_funding_index)?;
    let adj = (p.size as i128)
        .checked_mul(m.funding_index.checked_sub(p.last_funding_index).ok_or(PerpError::MathOverflow)?)
        .ok_or(PerpError::MathOverflow)?;
    m.size_idx_sum = m.size_idx_sum.checked_add(adj).ok_or(PerpError::MathOverflow)?;
    p.last_funding_index = m.funding_index;
    if owed != 0 {
        apply_cash(m, p, owed.checked_neg().ok_or(PerpError::MathOverflow)?)?;
    }
    Ok(())
}

// ------------------------------------------------------------------ open interest bookkeeping

fn remove_position(m: &mut Market, size: i128, entry: u64) -> Result<()> {
    if size > 0 {
        m.long_oi = sub_u64(m.long_oi, to_u64(size)?)?;
        let c = (size as u128).checked_mul(entry as u128).ok_or(PerpError::MathOverflow)?;
        m.long_cost = m.long_cost.checked_sub(c).ok_or(PerpError::MathOverflow)?;
    } else if size < 0 {
        let a = size.unsigned_abs();
        m.short_oi = sub_u64(m.short_oi, u64::try_from(a).map_err(|_| PerpError::MathOverflow)?)?;
        let c = a.checked_mul(entry as u128).ok_or(PerpError::MathOverflow)?;
        m.short_cost = m.short_cost.checked_sub(c).ok_or(PerpError::MathOverflow)?;
    }
    Ok(())
}

fn add_position(m: &mut Market, size: i128, entry: u64) -> Result<()> {
    if size > 0 {
        m.long_oi = add_u64(m.long_oi, to_u64(size)?)?;
        let c = (size as u128).checked_mul(entry as u128).ok_or(PerpError::MathOverflow)?;
        m.long_cost = m.long_cost.checked_add(c).ok_or(PerpError::MathOverflow)?;
    } else if size < 0 {
        let a = size.unsigned_abs();
        m.short_oi = add_u64(m.short_oi, u64::try_from(a).map_err(|_| PerpError::MathOverflow)?)?;
        let c = a.checked_mul(entry as u128).ok_or(PerpError::MathOverflow)?;
        m.short_cost = m.short_cost.checked_add(c).ok_or(PerpError::MathOverflow)?;
    }
    Ok(())
}

// ------------------------------------------------------------------ trading

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TradeOutcome {
    pub fill_price: u64,
    pub realized_pnl: i128,
    pub fee: u64,
    pub new_size: i64,
}

/// Applies a signed size change. Caller must have advanced market funding and settled the
/// position's funding first. `oracle_active == false` restricts to reduce-only.
pub fn apply_trade(
    m: &mut Market,
    p: &mut Position,
    delta: i64,
    index: u64,
    oracle_active: bool,
) -> Result<TradeOutcome> {
    require!(delta != 0, PerpError::ZeroSize);
    require!(index > 0, PerpError::OracleNotActive);
    let old = p.size as i128;
    let d = delta as i128;
    let new = old.checked_add(d).ok_or(PerpError::MathOverflow)?;
    let new_i64 = i64::try_from(new).map_err(|_| PerpError::MathOverflow)?;
    // A sign flip opens fresh exposure on the other side, so it counts as increasing even when
    // |size| does not grow (otherwise reduce-only mode could be used to open a new position).
    let flips = old != 0 && new != 0 && old.signum() != new.signum();
    let increasing = new.abs() > old.abs() || flips;
    if increasing {
        require!(oracle_active, PerpError::OracleNotActive);
    }
    let min = m.min_size as i128;
    require!(d.abs() >= min, PerpError::BelowMinSize);
    require!(new == 0 || new.abs() >= min, PerpError::BelowMinSize);

    // Skew before/after (position replaced old -> new).
    let skew_before = skew(m);
    let (mut long_after, mut short_after) = (m.long_oi as i128, m.short_oi as i128);
    long_after = long_after - old.max(0) + new.max(0);
    short_after = short_after - (-old).max(0) + (-new).max(0);
    let skew_after = long_after - short_after;
    if increasing {
        require!(long_after <= m.max_oi as i128 && short_after <= m.max_oi as i128, PerpError::MaxOiExceeded);
        require!(skew_after.abs() <= m.max_skew as i128, PerpError::MaxSkewExceeded);
        // N-03: the pool must be able to back the larger side.
        let side = long_after.max(short_after);
        let cover = bps_up(notional_up(side, index)?, POOL_COVER_BPS)?;
        require!((m.lp_assets as i128) >= cover, PerpError::PoolInsufficient);
    }

    let fill = fill_price(index, skew_before, skew_after, m.skew_scale, d > 0)?;

    // PnL on the portion that closes existing exposure.
    let closing = old != 0 && old.signum() != d.signum();
    let closed_signed = if closing {
        old.signum() * old.abs().min(d.abs())
    } else {
        0
    };
    let pnl = if closed_signed != 0 {
        position_pnl(closed_signed, p.entry_price, fill)?
    } else {
        0
    };

    // New entry price.
    let new_entry: u64 = if new == 0 {
        0
    } else if old != 0 && old.signum() == new.signum() {
        if new.abs() > old.abs() {
            let added = new.abs() - old.abs();
            let num = old
                .abs()
                .checked_mul(p.entry_price as i128)
                .and_then(|x| x.checked_add(added.checked_mul(fill as i128)?))
                .ok_or(PerpError::MathOverflow)?;
            // worse for the trader: longs round the entry up, shorts down
            to_u64(mul_div(num, 1, new.abs(), new > 0)?)?
        } else {
            p.entry_price
        }
    } else {
        fill
    };

    // Fee on traded notional, rounded up.
    let traded = notional_up(d.abs(), fill)?;
    let fee = to_u64(bps_up(traded, m.trade_fee_bps)?)?;

    // Commit: OI/cost, then cash.
    remove_position(m, old, p.entry_price)?;
    add_position(m, new, new_entry)?;
    let dsum = d.checked_mul(p.last_funding_index).ok_or(PerpError::MathOverflow)?;
    m.size_idx_sum = m.size_idx_sum.checked_add(dsum).ok_or(PerpError::MathOverflow)?;
    p.size = new_i64;
    p.entry_price = new_entry;
    require!(pnl <= m.lp_assets as i128, PerpError::PoolInsufficient); // N-03: never silently clip a winner
    apply_cash(m, p, pnl)?;
    // N-08: an insolvent holder must still be able to reduce/close; cap the fee at what is left.
    // Increasing trades still require the full fee.
    let fee = if increasing { fee } else { fee.min(p.collateral) };
    require!(p.collateral >= fee, PerpError::InsufficientCollateral);
    p.collateral = sub_u64(p.collateral, fee)?;
    m.total_collateral = sub_u64(m.total_collateral, fee)?;
    m.lp_assets = add_u64(m.lp_assets, fee)?;

    // Margin (priced at the oracle index, not the premium-adjusted fill).
    if new != 0 {
        let notional = notional_up(new.abs(), index)?;
        let bps = if increasing { m.init_margin_bps } else { m.maint_margin_bps };
        let required = bps_up(notional, bps)?;
        let equity = (p.collateral as i128)
            .checked_add(position_pnl(new, new_entry, index)?)
            .ok_or(PerpError::MathOverflow)?;
        if increasing {
            require!(equity >= required, PerpError::InitialMarginViolated);
        } else {
            require!(equity >= required, PerpError::MaintenanceMarginViolated);
        }
    }

    Ok(TradeOutcome { fill_price: fill, realized_pnl: pnl, fee, new_size: new_i64 })
}

// ------------------------------------------------------------------ collateral withdrawal

/// Checks the position still meets initial margin after removing `amount` of collateral.
pub fn check_withdraw(m: &Market, p: &Position, amount: u64, index: u64) -> Result<()> {
    require!(amount > 0, PerpError::ZeroAmount);
    require!(amount <= p.collateral, PerpError::InsufficientCollateral);
    if p.size != 0 {
        let remaining = (p.collateral - amount) as i128;
        let size = p.size as i128;
        let equity = remaining
            .checked_add(position_pnl(size, p.entry_price, index)?)
            .ok_or(PerpError::MathOverflow)?;
        let required = bps_up(notional_up(size.abs(), index)?, m.init_margin_bps)?;
        require!(equity >= required, PerpError::InitialMarginViolated);
    }
    Ok(())
}

// ------------------------------------------------------------------ liquidation

pub fn is_liquidatable(m: &Market, p: &Position, index: u64) -> Result<bool> {
    if p.size == 0 {
        return Ok(false);
    }
    let size = p.size as i128;
    let equity = (p.collateral as i128)
        .checked_add(position_pnl(size, p.entry_price, index)?)
        .ok_or(PerpError::MathOverflow)?;
    let maint = bps_up(notional_up(size.abs(), index)?, m.maint_margin_bps)?;
    Ok(equity < maint)
}

/// Price at which the position becomes liquidatable (for UIs/tests); None if size == 0 or no
/// positive price exists. Ignores unsettled funding.
pub fn liquidation_price(m: &Market, p: &Position) -> Option<u64> {
    if p.size == 0 {
        return None;
    }
    // long : collateral + size*(P-E)/1e6 = maint*size*P/1e6/1e4
    //   P = (E*size - collateral*1e6) / (size*(1 - maint/1e4))  (valid for size>0)
    let size = p.size as i128;
    let e = p.entry_price as i128;
    let c = p.collateral as i128;
    let mbps = m.maint_margin_bps as i128;
    let (num, den) = if size > 0 {
        ((e * size - c * SIZE_SCALE) * BPS, size * (BPS - mbps))
    } else {
        ((e * size.abs() + c * SIZE_SCALE) * BPS, size.abs() * (BPS + mbps))
    };
    if den <= 0 || num < 0 {
        return None;
    }
    u64::try_from(num / den).ok()
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct LiquidationOutcome {
    pub realized_pnl: i128,
    pub fee: u64,
    pub keeper_reward: u64,
}

/// Closes the position at the oracle index. Caller must have advanced/settled funding.
/// The keeper reward leaves the vault; the remainder of the fee stays in the pool.
pub fn liquidate(m: &mut Market, p: &mut Position, index: u64) -> Result<LiquidationOutcome> {
    require!(p.size != 0, PerpError::NoPosition);
    require!(is_liquidatable(m, p, index)?, PerpError::NotLiquidatable);
    let size = p.size as i128;
    let notional = notional_up(size.abs(), index)?;
    let pnl = position_pnl(size, p.entry_price, index)?;

    remove_position(m, size, p.entry_price)?;
    let dsum = size.checked_mul(p.last_funding_index).ok_or(PerpError::MathOverflow)?;
    m.size_idx_sum = m.size_idx_sum.checked_sub(dsum).ok_or(PerpError::MathOverflow)?;
    p.size = 0;
    p.entry_price = 0;
    apply_cash(m, p, pnl)?;

    let fee = to_u64(bps_up(notional, m.liq_fee_bps)?)?.min(p.collateral);
    let keeper = fee / 2;
    p.collateral = sub_u64(p.collateral, fee)?;
    m.total_collateral = sub_u64(m.total_collateral, fee)?;
    m.lp_assets = add_u64(m.lp_assets, sub_u64(fee, keeper)?)?;
    Ok(LiquidationOutcome { realized_pnl: pnl, fee, keeper_reward: keeper })
}

// ------------------------------------------------------------------ LP pool

/// Trader unrealized PnL in atoms * 1e6 (exact). Positive = traders are up (pool is down).
pub fn trader_upnl_scaled(m: &Market, price: u64) -> Result<i128> {
    let p = price as i128;
    let long = (m.long_oi as i128)
        .checked_mul(p)
        .and_then(|x| x.checked_sub(m.long_cost as i128))
        .ok_or(PerpError::MathOverflow)?;
    let short = (m.short_cost as i128)
        .checked_sub((m.short_oi as i128).checked_mul(p).ok_or(PerpError::MathOverflow)?)
        .ok_or(PerpError::MathOverflow)?;
    Ok(long.checked_add(short).ok_or(PerpError::MathOverflow)?)
}

/// Net funding accrued but not yet settled into positions: positive = traders owe the pool. Floored.
/// Exact: sum_i size_i * (funding_index - last_index_i) / (SIZE_SCALE * INDEX_SCALE).
pub fn pending_funding(m: &Market) -> Result<i128> {
    let net = (m.long_oi as i128) - (m.short_oi as i128);
    let num = m
        .funding_index
        .checked_mul(net)
        .and_then(|x| x.checked_sub(m.size_idx_sum))
        .ok_or(PerpError::MathOverflow)?;
    mul_div(num, 1, SIZE_SCALE * INDEX_SCALE, false)
}

/// Pool value used to price new deposits: unrealized trader losses count, trader gains do not.
/// (High value => fewer shares for the depositor.)
pub fn pool_value_for_deposit(m: &Market, price: u64) -> Result<u64> {
    let gain = (-trader_upnl_scaled(m, price)?).max(0);
    // N-04: unsettled funding the traders owe the pool counts (receivable only).
    let recv = pending_funding(m)?.max(0);
    add_u64(add_u64(m.lp_assets, to_u64(gain / SIZE_SCALE)?)?, to_u64(recv)?)
}

/// Pool value used to price withdrawals: unrealized trader gains are deducted, losses ignored.
pub fn pool_value_for_withdraw(m: &Market, price: u64) -> Result<u64> {
    let owed = trader_upnl_scaled(m, price)?.max(0);
    let owed = to_u64(mul_div(owed, 1, SIZE_SCALE, true)?)?;
    // N-04: unsettled funding the pool owes traders is deducted (payable only).
    let payable = pending_funding(m)?.min(0).unsigned_abs();
    let payable = u64::try_from(payable).map_err(|_| PerpError::MathOverflow)?;
    Ok(m.lp_assets.saturating_sub(owed).saturating_sub(payable))
}

/// The first LP deposit must be at least 1.0 collateral unit. With 1 share per atom at the start, a
/// 1-atom first deposit would let an attacker inflate the pool value per share through real trading
/// profit and round later depositors down to a loss (audit finding F-01).
pub const MIN_FIRST_DEPOSIT: u64 = 1_000_000;

/// Shares minted for `amount` (rounded down). `total_shares` is the LP mint supply.
pub fn shares_for_deposit(m: &Market, amount: u64, total_shares: u64, price: u64) -> Result<u64> {
    require!(amount > 0, PerpError::ZeroAmount);
    let shares = if total_shares == 0 {
        require!(amount >= MIN_FIRST_DEPOSIT, PerpError::FirstDepositTooSmall);
        amount
    } else {
        let v = pool_value_for_deposit(m, price)?;
        require!(v > 0, PerpError::PoolEmpty);
        to_u64(mul_div(amount as i128, total_shares as i128, v as i128, false)?)?
    };
    require!(shares > 0, PerpError::ZeroShares);
    Ok(shares)
}

/// Atoms paid for burning `shares` (rounded down).
pub fn amount_for_withdraw(m: &Market, shares: u64, total_shares: u64, price: u64) -> Result<u64> {
    require!(shares > 0, PerpError::ZeroShares);
    require!(shares <= total_shares, PerpError::InsufficientShares);
    let v = pool_value_for_withdraw(m, price)?;
    to_u64(mul_div(shares as i128, v as i128, total_shares as i128, false)?)
}

/// After removing `amount` from the pool, it must still cover trader unrealized gains and keep
/// `lp_reserve_bps` of the net-skew notional.
pub fn check_lp_reserve(m: &Market, amount: u64, price: u64) -> Result<()> {
    let after = sub_u64(m.lp_assets, amount)? as i128;
    let owed = mul_div(trader_upnl_scaled(m, price)?.max(0), 1, SIZE_SCALE, true)?;
    require!(after >= owed, PerpError::LpReserveViolated);
    let skew_notional = notional_up(skew(m).abs(), price)?;
    let reserve = bps_up(skew_notional, m.lp_reserve_bps)?;
    require!(after >= reserve, PerpError::LpReserveViolated);
    let side = (m.long_oi.max(m.short_oi)) as i128;
    let cover = bps_up(notional_up(side, price)?, POOL_COVER_BPS)?;
    require!(after >= cover, PerpError::LpReserveViolated);
    Ok(())
}

pub fn apply_lp_deposit(m: &mut Market, amount: u64) -> Result<()> {
    m.lp_assets = add_u64(m.lp_assets, amount)?;
    Ok(())
}

pub fn apply_lp_withdraw(m: &mut Market, amount: u64) -> Result<()> {
    m.lp_assets = sub_u64(m.lp_assets, amount)?;
    Ok(())
}

// ================================================================== tests

#[cfg(test)]
mod tests {
    use super::*;

    pub fn market() -> Market {
        Market {
            admin: Pubkey::default(),
            oracle_config: Pubkey::default(),
            oracle_feed: Pubkey::default(),
            collateral_mint: Pubkey::default(),
            vault: Pubkey::default(),
            lp_mint: Pubkey::default(),
            paused: false,
            skew_scale: 1_000_000_000_000, // 1e6 units
            max_funding_velocity_daily: 50_000,
            max_funding_rate_daily: 100_000,
            max_oi: 100_000_000_000,   // 1e5 units
            max_skew: 50_000_000_000,  // 5e4 units
            min_size: 1_000,
            init_margin_bps: 3_300,
            maint_margin_bps: 1_500,
            liq_fee_bps: 200,
            trade_fee_bps: 10,
            lp_reserve_bps: 3_000,
            lp_cooldown_secs: 3_600,
            long_oi: 0,
            short_oi: 0,
            long_cost: 0,
            short_cost: 0,
            funding_rate: 0,
            funding_index: 0,
            last_funding_ts: 1_000,
            total_collateral: 0,
            lp_assets: 0,
            size_idx_sum: 0,
            bump: 0,
            vault_bump: 0,
            lp_mint_bump: 0,
        }
    }

    pub fn position(collateral: u64) -> Position {
        Position {
            market: Pubkey::default(),
            owner: Pubkey::default(),
            size: 0,
            entry_price: 0,
            collateral,
            last_funding_index: 0,
            bump: 0,
        }
    }

    fn code<T>(r: Result<T>) -> u32 {
        match r {
            Err(Error::AnchorError(a)) => a.error_code_number,
            Err(_) => 0,
            Ok(_) => u32::MAX,
        }
    }
    fn is<T>(r: Result<T>, e: PerpError) -> bool {
        code(r) == 6000 + e as u32
    }

    const IDX: u64 = 350_000_000; // 350.00
    const ONE: i64 = 1_000_000; // 1.0 index unit

    /// Funds the market the way the handlers do: deposits move vault, total_collateral, lp_assets.
    struct World {
        m: Market,
        vault: u64,
        ps: Vec<Position>,
    }
    impl World {
        fn new(lp: u64, users: usize, collateral: u64) -> Self {
            let mut m = market();
            m.lp_assets = lp;
            let mut vault = lp;
            let mut ps = vec![];
            for _ in 0..users {
                m.total_collateral += collateral;
                vault += collateral;
                ps.push(position(collateral));
            }
            World { m, vault, ps }
        }
        fn check(&self) {
            let (mut l, mut s, mut lc, mut sc, mut tc) = (0u64, 0u64, 0u128, 0u128, 0u64);
            for p in &self.ps {
                if p.size > 0 {
                    l += p.size as u64;
                    lc += p.size as u128 * p.entry_price as u128;
                } else if p.size < 0 {
                    s += p.size.unsigned_abs();
                    sc += p.size.unsigned_abs() as u128 * p.entry_price as u128;
                }
                tc += p.collateral;
            }
            assert_eq!(self.m.long_oi, l, "long_oi");
            assert_eq!(self.m.short_oi, s, "short_oi");
            assert_eq!(self.m.long_cost, lc, "long_cost");
            assert_eq!(self.m.short_cost, sc, "short_cost");
            assert_eq!(self.m.total_collateral, tc, "total_collateral");
            assert_eq!(self.vault, self.m.total_collateral + self.m.lp_assets, "vault solvency");
        }
        fn trade(&mut self, i: usize, delta: i64, idx: u64, now: i64) -> Result<TradeOutcome> {
            advance_market_funding(&mut self.m, now, idx)?;
            let mut p = self.ps[i].clone();
            let mut m = self.m.clone();
            settle_position_funding(&mut m, &mut p)?;
            let r = apply_trade(&mut m, &mut p, delta, idx, true)?;
            self.m = m;
            self.ps[i] = p;
            Ok(r)
        }
    }

    #[test]
    fn open_long_then_close_flat_costs_only_fees() {
        let mut w = World::new(10_000_000_000, 1, 200_000_000);
        let o = w.trade(0, ONE, IDX, 1_000).unwrap();
        // zero skew before; own-trade premium is ~5e-7 of the index, rounded up for the buyer
        assert!(o.fill_price >= IDX && o.fill_price < IDX + 1_000);
        w.check();
        assert_eq!(w.m.long_oi, 1_000_000);
        let c = w.trade(0, -ONE, IDX, 1_000).unwrap();
        w.check();
        assert_eq!(w.ps[0].size, 0);
        assert_eq!(w.m.long_oi, 0);
        assert_eq!(w.m.long_cost, 0);
        // paid two fees, no price move => collateral strictly below start, difference tiny
        assert!(w.ps[0].collateral < 200_000_000);
        assert!(200_000_000 - w.ps[0].collateral < 1_000_000);
        assert!(c.fee > 0 && o.fee > 0);
    }

    #[test]
    fn long_profit_paid_from_pool_and_short_loss_to_pool() {
        let mut w = World::new(10_000_000_000, 2, 200_000_000);
        w.trade(0, ONE, IDX, 1_000).unwrap();
        w.trade(1, -ONE, IDX, 1_000).unwrap();
        w.check();
        let up = IDX + 35_000_000; // +10%
        w.trade(0, -ONE, up, 1_000).unwrap();
        w.trade(1, ONE, up, 1_000).unwrap();
        w.check();
        assert!(w.ps[0].collateral > 200_000_000 + 30_000_000);
        assert!(w.ps[1].collateral < 200_000_000 - 30_000_000);
    }

    #[test]
    fn leverage_limit_enforced_on_open() {
        let mut w = World::new(10_000_000_000, 1, 100_000_000);
        // 1.0 unit notional 350 vs collateral 100 -> margin 28.6% < 33% -> rejected
        assert!(w.trade(0, ONE, IDX, 1_000).is_err());
        // 0.9 unit -> notional 315, need 103.95 > 100 -> rejected
        assert!(w.trade(0, 900_000, IDX, 1_000).is_err());
        // 0.8 unit -> notional 280, need 92.4 -> ok
        w.trade(0, 800_000, IDX, 1_000).unwrap();
        w.check();
    }

    #[test]
    fn caps_on_oi_skew_and_min_size() {
        let mut w = World::new(10_000_000_000, 1, 1_000_000_000_000);
        w.m.max_oi = 5_000_000;
        w.m.max_skew = 3_000_000;
        w.m.skew_scale = 10_000_000;
        assert!(is(w.trade(0, 4_000_000, IDX, 1_000), PerpError::MaxSkewExceeded));
        w.trade(0, 3_000_000, IDX, 1_000).unwrap();
        assert!(is(w.trade(0, 1, IDX, 1_000), PerpError::BelowMinSize));
        assert!(is(w.trade(0, -2_999_500, IDX, 1_000), PerpError::BelowMinSize)); // would leave dust
        w.check();
    }

    #[test]
    fn reduce_only_when_oracle_inactive() {
        let mut w = World::new(10_000_000_000, 1, 200_000_000);
        w.trade(0, ONE, IDX, 1_000).unwrap();
        let mut p = w.ps[0].clone();
        let mut m = w.m.clone();
        assert!(apply_trade(&mut m, &mut p, ONE, IDX, false).is_err()); // increase blocked
        // flipping to the other side is NOT reduce-only, even at equal magnitude
        assert!(apply_trade(&mut m.clone(), &mut p.clone(), -2 * ONE, IDX, false).is_err());
        assert!(apply_trade(&mut m, &mut p, -500_000, IDX, false).is_ok()); // reduce ok
        assert!(apply_trade(&mut m, &mut p, -500_000, IDX, false).is_ok()); // close ok
        assert_eq!(p.size, 0);
    }

    #[test]
    fn flip_realizes_old_side_and_opens_new_at_fill() {
        let mut w = World::new(10_000_000_000, 1, 300_000_000);
        w.trade(0, ONE, IDX, 1_000).unwrap();
        let up = IDX + 10_000_000;
        w.trade(0, -2 * ONE, up, 1_000).unwrap(); // close 1 long, open 1 short
        w.check();
        assert_eq!(w.ps[0].size, -ONE);
        assert_eq!(w.m.long_oi, 0);
        assert_eq!(w.m.short_oi, 1_000_000);
        assert_eq!(w.ps[0].entry_price, up);
    }

    #[test]
    fn adding_to_a_position_rounds_entry_against_trader() {
        // fills include a skew premium, so derive the exact average from the real fills
        // pick a second price that makes the exact average fractional
        let mut exercised = false;
        for k in 0..6u64 {
            let mut w = World::new(10_000_000_000, 1, 1_000_000_000);
            let a = w.trade(0, ONE, 333_333_333, 1_000).unwrap().fill_price as u128;
            let b = w.trade(0, 2 * ONE, 333_333_334 + k, 1_000).unwrap().fill_price as u128;
            let sum = a + 2 * b;
            let ceil = sum.div_ceil(3) as u64;
            assert_eq!(w.ps[0].entry_price, ceil, "long entry rounds up (k={k})");
            w.check();
            if sum % 3 != 0 {
                exercised = true;
            }
        }
        assert!(exercised, "test must exercise a fractional average");
        let mut s = World::new(10_000_000_000, 1, 1_000_000_000);
        let a = s.trade(0, -ONE, 333_333_333, 1_000).unwrap().fill_price as u128;
        let b = s.trade(0, -2 * ONE, 333_333_334, 1_000).unwrap().fill_price as u128;
        let sum = a + 2 * b;
        assert_eq!(s.ps[0].entry_price, (sum / 3) as u64, "short entry rounds down");
        s.check();
    }

    #[test]
    fn funding_flows_long_to_short_when_long_heavy_and_conserves_value() {
        let mut w = World::new(10_000_000_000, 2, 1_000_000_000);
        w.trade(0, 5 * ONE, IDX, 1_000).unwrap();
        w.trade(1, -ONE, IDX, 1_000).unwrap();
        w.check();
        // a month later, same price: long pays, short receives, pool nets the imbalance
        let later = 1_000 + 30 * 86_400;
        w.trade(0, -ONE, IDX, later).unwrap(); // settles both funding and a small trade
        w.trade(1, ONE, IDX, later).unwrap();
        w.check();
        assert!(w.m.funding_rate > 0 && w.m.funding_index > 0);
        let l = w.ps[0].collateral;
        let s = w.ps[1].collateral;
        assert!(l < 1_000_000_000, "long paid funding");
        assert!(s > l, "short fared better than long");
    }

    #[test]
    fn liquidation_flow_and_fee_split() {
        let mut w = World::new(10_000_000_000, 1, 120_000_000);
        w.trade(0, 800_000, IDX, 1_000).unwrap(); // notional 280, margin ~43%
        let p = w.ps[0].clone();
        assert!(!is_liquidatable(&w.m, &p, IDX).unwrap());
        // price falls ~30% -> equity < maintenance
        let crash = 230_000_000;
        assert!(is_liquidatable(&w.m, &p, crash).unwrap());
        let liq_p = liquidation_price(&w.m, &p).unwrap();
        assert!(liq_p > crash && liq_p < IDX);
        assert!(!is_liquidatable(&w.m, &p, liq_p + 10).unwrap());
        assert!(is_liquidatable(&w.m, &p, liq_p - 10).unwrap());

        let vault_before = w.vault;
        let mut m = w.m.clone();
        let mut pos = p.clone();
        let out = liquidate(&mut m, &mut pos, crash).unwrap();
        assert_eq!(pos.size, 0);
        assert_eq!(m.long_oi, 0);
        assert_eq!(out.keeper_reward, out.fee / 2);
        w.m = m;
        w.ps[0] = pos;
        w.vault = vault_before - out.keeper_reward;
        w.check();
    }

    #[test]
    fn liquidation_refused_when_healthy_or_empty() {
        let mut w = World::new(10_000_000_000, 1, 200_000_000);
        w.trade(0, ONE, IDX, 1_000).unwrap();
        let mut m = w.m.clone();
        let mut p = w.ps[0].clone();
        assert!(is(liquidate(&mut m, &mut p, IDX), PerpError::NotLiquidatable));
        let mut e = position(5);
        assert!(is(liquidate(&mut m, &mut e, IDX), PerpError::NoPosition));
    }

    #[test]
    fn bad_debt_is_capped_at_collateral_and_pool_absorbs_the_rest() {
        let mut w = World::new(10_000_000_000, 1, 120_000_000);
        w.trade(0, 800_000, IDX, 1_000).unwrap();
        let mut m = w.m.clone();
        let mut p = w.ps[0].clone();
        let lp_before = m.lp_assets;
        // price collapses to 100: loss 200 on 0.8 units... way beyond collateral
        let out = liquidate(&mut m, &mut p, 100_000_000).unwrap();
        assert_eq!(p.collateral, 0);
        assert_eq!(out.fee, 0);
        // pool got exactly the user's collateral; the rest of the loss is bad debt it absorbs
        assert_eq!(m.lp_assets, lp_before + w.ps[0].collateral);
    }

    #[test]
    fn withdraw_requires_initial_margin_while_open() {
        let mut w = World::new(10_000_000_000, 1, 200_000_000);
        w.trade(0, ONE, IDX, 1_000).unwrap(); // needs 115.5
        let p = w.ps[0].clone();
        assert!(check_withdraw(&w.m, &p, 50_000_000, IDX).is_ok());
        assert!(check_withdraw(&w.m, &p, 100_000_000, IDX).is_err());
        assert!(check_withdraw(&w.m, &p, 0, IDX).is_err());
        assert!(check_withdraw(&w.m, &p, p.collateral + 1, IDX).is_err());
        let flat = position(10);
        assert!(check_withdraw(&w.m, &flat, 10, IDX).is_ok());
    }

    #[test]
    fn lp_shares_first_deposit_then_proportional_and_round_down() {
        let mut m = market();
        assert_eq!(shares_for_deposit(&m, 1_000_000, 0, IDX).unwrap(), 1_000_000);
        assert!(is(shares_for_deposit(&m, 999_999, 0, IDX), PerpError::FirstDepositTooSmall));
        m.lp_assets = 1_000_000;
        // pool grew 50% from fees: a 1_000_000 deposit gets 1_000_000*1e6/1.5e6 = 666_666 shares
        m.lp_assets = 1_500_000;
        assert_eq!(shares_for_deposit(&m, 1_000_000, 1_000_000, IDX).unwrap(), 666_666);
        // withdraw: 666_666 of 1_666_666 shares at 2_500_000 pool -> floor
        m.lp_assets = 2_500_000;
        assert_eq!(amount_for_withdraw(&m, 666_666, 1_666_666, IDX).unwrap(), 999_999);
        assert!(amount_for_withdraw(&m, 2, 1, IDX).is_err());
        assert!(shares_for_deposit(&m, 0, 1, IDX).is_err());
        // dust deposit mints zero shares -> rejected
        m.lp_assets = 100_000_000;
        assert!(is(shares_for_deposit(&m, 1, 10_000_000, IDX), PerpError::ZeroShares));
    }

    #[test]
    fn lp_withdrawal_deducts_trader_gains_and_enforces_reserve() {
        let mut w = World::new(10_000_000_000, 1, 1_000_000_000);
        w.trade(0, 5 * ONE, IDX, 1_000).unwrap();
        let lp = w.m.lp_assets; // includes the trade fee
        let up = IDX + 35_000_000;
        // traders up ~5*35 = 175 USDC unrealized
        let v_w = pool_value_for_withdraw(&w.m, up).unwrap();
        assert!(v_w < lp - 174_000_000 && v_w > lp - 176_000_000, "withdraw value deducts gains");
        // deposit side ignores trader gains
        assert_eq!(pool_value_for_deposit(&w.m, up).unwrap(), lp);
        // traders down: deposit side counts the pool's gain, withdraw side ignores it
        let down = IDX - 35_000_000;
        assert!(pool_value_for_deposit(&w.m, down).unwrap() > lp);
        assert_eq!(pool_value_for_withdraw(&w.m, down).unwrap(), lp);
        // reserve: skew notional 1750 * 30% = 525 USDC must remain
        assert!(check_lp_reserve(&w.m, 9_000_000_000, IDX).is_ok());
        assert!(check_lp_reserve(&w.m, 9_600_000_000, IDX).is_err());
        assert!(check_lp_reserve(&w.m, 10_000_000_001, IDX).is_err());
    }

    #[test]
    fn param_validation() {
        let good = MarketParams {
            skew_scale: 1_000_000_000_000,
            max_funding_velocity_daily: 50_000,
            max_funding_rate_daily: 100_000,
            max_oi: 100_000_000_000,
            max_skew: 50_000_000_000,
            min_size: 1_000,
            init_margin_bps: 3_300,
            maint_margin_bps: 1_500,
            liq_fee_bps: 200,
            trade_fee_bps: 10,
            lp_reserve_bps: 3_000,
            lp_cooldown_secs: 3_600,
        };
        assert!(validate_params(&good).is_ok());
        let mut b = good.clone();
        b.maint_margin_bps = 3_300;
        assert!(validate_params(&b).is_err());
        let mut b = good.clone();
        b.liq_fee_bps = 1_500;
        assert!(validate_params(&b).is_err());
        let mut b = good.clone();
        b.max_skew = b.skew_scale; // premium could reach 100%
        assert!(validate_params(&b).is_err());
        let mut b = good.clone();
        b.max_oi = b.skew_scale / 2 + 1; // V-07: |skew| can reach max_oi after reduces
        assert!(validate_params(&b).is_err());
        let mut b = good.clone();
        b.skew_scale = u64::MAX;
        assert!(validate_params(&b).is_err());
        let mut b = good.clone();
        b.init_margin_bps = 1_000; // > 10x leverage
        assert!(validate_params(&b).is_err());
        let mut b = good.clone();
        b.lp_cooldown_secs = -1;
        assert!(validate_params(&b).is_err());
    }

    /// Deterministic pseudo-random walk over deposits, trades, price moves, funding, and
    /// liquidations; every step must keep all bookkeeping invariants.
    #[test]
    fn random_sequences_preserve_invariants() {
        let mut seed: u64 = 0x2545F4914F6CDD1D;
        let mut rnd = move || {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            seed
        };
        for round in 0..40 {
            let mut w = World::new(50_000_000_000, 4, 300_000_000);
            let mut idx = IDX;
            let mut now = 1_000i64;
            for _ in 0..200 {
                now += (rnd() % 200_000) as i64;
                idx = ((idx as i128 * (9_700 + (rnd() % 600) as i128)) / 10_000).max(50_000_000) as u64;
                let i = (rnd() % 4) as usize;
                match rnd() % 4 {
                    0 | 1 => {
                        let mag = 1_000 + (rnd() % 2_000_000) as i64;
                        let delta = if rnd() % 2 == 0 { mag } else { -mag };
                        let _ = w.trade(i, delta, idx, now);
                    }
                    2 => {
                        // liquidate if possible
                        let _ = advance_market_funding(&mut w.m, now, idx);
                        let mut m = w.m.clone();
                        let mut p = w.ps[i].clone();
                        if settle_position_funding(&mut m, &mut p).is_ok() {
                            if let Ok(out) = liquidate(&mut m, &mut p, idx) {
                                w.m = m;
                                w.ps[i] = p;
                                w.vault -= out.keeper_reward;
                            } else {
                                w.m = m;
                                w.ps[i] = p;
                            }
                        }
                    }
                    _ => {
                        // collateral withdrawal respecting margin
                        let p = w.ps[i].clone();
                        let amt = p.collateral / 4;
                        if amt > 0 && check_withdraw(&w.m, &p, amt, idx).is_ok() {
                            w.ps[i].collateral -= amt;
                            w.m.total_collateral -= amt;
                            w.vault -= amt;
                        }
                    }
                }
                w.check();
                assert!(w.m.lp_assets as u128 + w.m.total_collateral as u128 == w.vault as u128, "round {round}");
            }
        }
    }
}

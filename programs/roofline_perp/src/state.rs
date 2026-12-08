use anchor_lang::prelude::*;

/// Maximum value for size/OI-style parameters (keeps all i128 intermediates in range).
pub const MAX_SIZE_PARAM: u64 = 10_000_000_000_000; // 1e13 (= 1e7 index units)

#[derive(AnchorSerialize, AnchorDeserialize, Clone, Debug)]
pub struct MarketParams {
    /// Skew (index units, 1e6) at which the mark premium reaches 100%.
    pub skew_scale: u64,
    /// Funding-rate change per day at full skew, 1e6 fixed point (fraction per day per day).
    pub max_funding_velocity_daily: u64,
    /// Cap on |funding rate|, 1e6 fixed point (fraction per day).
    pub max_funding_rate_daily: u64,
    /// Max open interest per side, index units (1e6).
    pub max_oi: u64,
    /// Max |long_oi - short_oi|, index units (1e6).
    pub max_skew: u64,
    /// Smallest allowed trade / position size, index units (1e6).
    pub min_size: u64,
    pub init_margin_bps: u16,
    pub maint_margin_bps: u16,
    /// Liquidation fee as bps of notional (half to the keeper, half to the LP pool).
    pub liq_fee_bps: u16,
    pub trade_fee_bps: u16,
    /// Pool must keep this many bps of |skew| notional after an LP withdrawal.
    pub lp_reserve_bps: u16,
    pub lp_cooldown_secs: i64,
}

#[account]
#[derive(InitSpace)]
pub struct Market {
    pub admin: Pubkey,
    pub oracle_config: Pubkey,
    pub oracle_feed: Pubkey,
    pub collateral_mint: Pubkey,
    pub vault: Pubkey,
    pub lp_mint: Pubkey,
    pub paused: bool,

    // ---- parameters (immutable after creation)
    pub skew_scale: u64,
    pub max_funding_velocity_daily: u64,
    pub max_funding_rate_daily: u64,
    pub max_oi: u64,
    pub max_skew: u64,
    pub min_size: u64,
    pub init_margin_bps: u16,
    pub maint_margin_bps: u16,
    pub liq_fee_bps: u16,
    pub trade_fee_bps: u16,
    pub lp_reserve_bps: u16,
    pub lp_cooldown_secs: i64,

    // ---- state
    pub long_oi: u64,
    pub short_oi: u64,
    /// sum(size * entry_price) over long positions (exact, no rounding).
    pub long_cost: u128,
    /// sum(|size| * entry_price) over short positions.
    pub short_cost: u128,
    pub funding_rate: i128,
    pub funding_index: i128,
    pub last_funding_ts: i64,
    /// Sum of all trader collateral balances (atoms).
    pub total_collateral: u64,
    /// USDC attributed to the LP pool, excluding trader unrealized PnL (atoms).
    /// Invariant: vault.amount == total_collateral + lp_assets.
    pub lp_assets: u64,
    /// Sum over open positions of size * last_funding_index (lets the pool value include unsettled funding, N-04).
    pub size_idx_sum: i128,

    pub bump: u8,
    pub vault_bump: u8,
    pub lp_mint_bump: u8,
}

#[account]
#[derive(InitSpace)]
pub struct Position {
    pub market: Pubkey,
    pub owner: Pubkey,
    /// Signed size in index units (1e6): + long, - short.
    pub size: i64,
    pub entry_price: u64,
    pub collateral: u64,
    pub last_funding_index: i128,
    pub bump: u8,
}

#[account]
#[derive(InitSpace)]
pub struct LpPosition {
    pub market: Pubkey,
    pub owner: Pubkey,
    pub last_deposit_ts: i64,
    /// Shares credited to THIS position. Withdrawals are capped by it, so LP tokens
    /// transferred to another wallet cannot bypass the deposit cooldown.
    pub shares: u64,
    pub bump: u8,
}

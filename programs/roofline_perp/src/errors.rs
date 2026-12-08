use anchor_lang::prelude::*;

#[error_code]
pub enum PerpError {
    #[msg("Arithmetic overflow or division by zero")]
    MathOverflow,
    #[msg("Market is paused")]
    Paused,
    #[msg("Signer is not authorized")]
    Unauthorized,
    #[msg("Invalid market parameter")]
    InvalidParam,
    #[msg("Amount must be greater than zero")]
    ZeroAmount,
    #[msg("Size delta must be non-zero")]
    ZeroSize,
    #[msg("Position or trade size below the market minimum")]
    BelowMinSize,
    #[msg("Oracle is not Active: only reducing or closing is allowed")]
    OracleNotActive,
    #[msg("Max open interest exceeded")]
    MaxOiExceeded,
    #[msg("Max skew exceeded")]
    MaxSkewExceeded,
    #[msg("Insufficient collateral")]
    InsufficientCollateral,
    #[msg("Initial margin requirement not met")]
    InitialMarginViolated,
    #[msg("Position would be below maintenance margin")]
    MaintenanceMarginViolated,
    #[msg("Position is not liquidatable")]
    NotLiquidatable,
    #[msg("Position still has size or collateral")]
    PositionNotEmpty,
    #[msg("Position has no open size")]
    NoPosition,
    #[msg("LP cooldown has not elapsed")]
    CooldownActive,
    #[msg("Withdrawal would leave the pool under its risk reserve")]
    LpReserveViolated,
    #[msg("Zero shares would be minted or burned")]
    ZeroShares,
    #[msg("Pool has no value for existing shares")]
    PoolEmpty,
    #[msg("Oracle accounts do not match this market")]
    InvalidOracle,
    #[msg("Not enough LP shares")]
    InsufficientShares,
    #[msg("First LP deposit is below the minimum")]
    FirstDepositTooSmall,
    #[msg("Oracle is Halted: no trading until the admin resumes the feed")]
    OracleHalted,
    #[msg("An oracle update is pending: no LP moves until it is finalized or the lock expires")]
    UpdatePending,
    #[msg("The LP pool cannot cover this position or payout (pool capacity)")]
    PoolInsufficient,
}

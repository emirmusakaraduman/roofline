use anchor_lang::prelude::*;

pub const MAX_PUBLISHERS: usize = 7;
/// While a round for a newer period is open and not finalized, the next value is visible on-chain.
/// `roofline_perp` allows no trading and no LP moves for this long after the last `submit` (review R-02).
/// It is also the freshness window of a submission: `finalize` ignores submissions older than this, so a
/// round whose lock lapsed cannot be finalized with stale values in the same transaction as a trade (V-01).
pub const UPDATE_LOCK_SECS: i64 = 7 * 86_400;

#[derive(AnchorSerialize, AnchorDeserialize, Clone, Copy, Debug, PartialEq, Eq, InitSpace)]
pub enum FeedStatus {
    Active,
    Stale,
    Halted,
}

#[derive(AnchorSerialize, AnchorDeserialize, Clone, Debug, PartialEq, Eq, InitSpace)]
pub struct ParamChange {
    pub max_round_deviation_bps: u16,
    pub max_period_change_bps: u16,
    pub max_staleness_secs: i64,
}

#[derive(AnchorSerialize, AnchorDeserialize, Clone, Debug, PartialEq, Eq, InitSpace)]
pub struct PendingChange {
    #[max_len(7)]
    pub publishers: Vec<Pubkey>,
    pub threshold: u8,
    /// Earliest unix timestamp at which the change may be executed.
    pub eta: i64,
    /// Optional new risk parameters, applied together with the publisher set at execution.
    pub params: Option<ParamChange>,
}

#[account]
#[derive(InitSpace)]
pub struct OracleConfig {
    pub feed_id: [u8; 16],
    /// Multisig authority (e.g. a Squads vault PDA) that must sign admin instructions.
    pub admin: Pubkey,
    #[max_len(7)]
    pub publishers: Vec<Pubkey>,
    pub threshold: u8,
    pub max_round_deviation_bps: u16,
    pub max_period_change_bps: u16,
    pub max_staleness_secs: i64,
    pub timelock_secs: i64,
    pub pending: Option<PendingChange>,
    pub bump: u8,
}

#[account]
#[derive(InitSpace)]
pub struct FeedState {
    pub config: Pubkey,
    pub feed_id: [u8; 16],
    /// Last finalized value, 1e6 fixed point.
    pub value: u64,
    /// Last finalized period (YYYYMM). 0 = never finalized.
    pub period: u32,
    pub published_ts: i64,
    /// Stored status: Active or Halted. `Stale` is derived at read time (see `view`).
    pub status: FeedStatus,
    /// Unix ts when a round for a newer period was opened; 0 = none pending. Cleared by `finalize`.
    pub pending_since: i64,
    pub bump: u8,
}

#[account]
#[derive(InitSpace)]
pub struct Round {
    pub config: Pubkey,
    pub period: u32,
    #[max_len(7)]
    pub submitters: Vec<Pubkey>,
    #[max_len(7)]
    pub values: Vec<u64>,
    /// Unix ts of each submission (same order as `submitters`); refreshed by `update_submission`.
    #[max_len(7)]
    pub times: Vec<i64>,
    pub finalized: bool,
    pub median: u64,
    pub bump: u8,
}

/// The only thing `roofline_perp` is allowed to read from the oracle.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct OracleView {
    pub value: u64,
    pub period: u32,
    pub published_ts: i64,
    pub status: FeedStatus,
    /// True while an unfinalized round is open and its lock has not expired.
    pub update_pending: bool,
}

impl FeedState {
    /// Derives the effective status: a never-finalized or too-old feed is `Stale`.
    pub fn view(&self, max_staleness_secs: i64, now: i64) -> OracleView {
        let mut status = self.status;
        if status == FeedStatus::Active {
            let age = now.checked_sub(self.published_ts);
            let stale = self.period == 0
                || match age {
                    Some(a) => a > max_staleness_secs,
                    None => true,
                };
            if stale {
                status = FeedStatus::Stale;
            }
        }
        OracleView {
            value: self.value,
            period: self.period,
            published_ts: self.published_ts,
            status,
            update_pending: self.pending_since != 0
                && !matches!(now.checked_sub(self.pending_since), Some(a) if a >= UPDATE_LOCK_SECS),
        }
    }
}

use anchor_lang::prelude::*;

#[error_code]
pub enum OracleError {
    #[msg("Signer is not a registered publisher")]
    NotPublisher,
    #[msg("Publisher already submitted for this period")]
    AlreadySubmitted,
    #[msg("Period must be greater than the last finalized period")]
    PeriodNotNewer,
    #[msg("Period is not a valid YYYYMM value")]
    InvalidPeriod,
    #[msg("Value is zero or above the sanity bound")]
    InvalidValue,
    #[msg("Round is already finalized")]
    RoundFinalized,
    #[msg("Round already holds the maximum number of submissions")]
    RoundFull,
    #[msg("Fewer than threshold submissions")]
    NotEnoughSubmissions,
    #[msg("Fewer than threshold submissions agree within the allowed deviation")]
    NotEnoughAgreement,
    #[msg("Invalid publisher set (size, duplicates or zero key)")]
    InvalidPublisherSet,
    #[msg("Invalid threshold (must be a strict majority of the publisher set)")]
    InvalidThreshold,
    #[msg("Invalid parameter")]
    InvalidParam,
    #[msg("A config change is already pending")]
    ChangeAlreadyPending,
    #[msg("No config change is pending")]
    NoPendingChange,
    #[msg("Timelock has not elapsed")]
    TimelockNotElapsed,
    #[msg("Feed is not halted")]
    FeedNotHalted,
    #[msg("Arithmetic overflow")]
    MathOverflow,
    #[msg("Period is in the future")]
    PeriodInFuture,
    #[msg("Only the month right after the last finalized period can be opened")]
    PeriodNotNext,
    #[msg("Publisher has not submitted to this round yet")]
    NoSubmission,
    #[msg("Feed is not stale: skipping a period is only allowed for a stuck feed")]
    FeedNotStale,
    #[msg("Invalid skip target (must skip at least one month, and not be in the future)")]
    InvalidSkip,
    #[msg("Round is not finalized yet")]
    RoundNotFinalized,
}

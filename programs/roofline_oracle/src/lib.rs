use anchor_lang::prelude::*;

pub mod errors;
pub mod logic;
pub mod state;

use errors::OracleError;
use logic::*;
use state::*;

declare_id!("AVoNFULDAHZiAmpkz9RzkN4ELeeNZU2FoRLR1hBQRsrq");

#[derive(AnchorSerialize, AnchorDeserialize, Clone, Debug)]
pub struct InitParams {
    pub publishers: Vec<Pubkey>,
    pub threshold: u8,
    pub max_round_deviation_bps: u16,
    pub max_period_change_bps: u16,
    pub max_staleness_secs: i64,
    pub timelock_secs: i64,
}

#[event]
pub struct RoundFinalized {
    pub feed_id: [u8; 16],
    pub period: u32,
    pub value: u64,
    pub accepted: u8,
    pub halted: bool,
}

#[program]
pub mod roofline_oracle {
    use super::*;

    /// Creates the feed. `admin` must sign (a multisig vault in production).
    pub fn initialize_feed(
        ctx: Context<InitializeFeed>,
        feed_id: [u8; 16],
        params: InitParams,
    ) -> Result<()> {
        validate_publisher_set(&params.publishers, params.threshold)?;
        require!(
            params.max_round_deviation_bps <= 10_000 && params.max_period_change_bps <= 10_000,
            OracleError::InvalidParam
        );
        require!(params.max_staleness_secs > 0, OracleError::InvalidParam);
        require!(params.timelock_secs >= MIN_TIMELOCK_SECS, OracleError::InvalidParam);

        let config = &mut ctx.accounts.config;
        config.feed_id = feed_id;
        config.admin = ctx.accounts.admin.key();
        config.publishers = params.publishers;
        config.threshold = params.threshold;
        config.max_round_deviation_bps = params.max_round_deviation_bps;
        config.max_period_change_bps = params.max_period_change_bps;
        config.max_staleness_secs = params.max_staleness_secs;
        config.timelock_secs = params.timelock_secs;
        config.pending = None;
        config.bump = ctx.bumps.config;

        let feed = &mut ctx.accounts.feed;
        feed.config = config.key();
        feed.feed_id = feed_id;
        feed.value = 0;
        feed.period = 0;
        feed.published_ts = 0;
        feed.status = FeedStatus::Active; // reads as Stale until period > 0
        feed.pending_since = 0;
        feed.bump = ctx.bumps.feed;
        Ok(())
    }

    /// A registered publisher creates the round account for `period` (no init_if_needed).
    pub fn open_round(ctx: Context<OpenRound>, period: u32) -> Result<()> {
        require!(valid_period(period), OracleError::InvalidPeriod);
        require!(
            ctx.accounts.config.publishers.contains(&ctx.accounts.publisher.key()),
            OracleError::NotPublisher
        );
        require!(period > ctx.accounts.feed.period, OracleError::PeriodNotNewer);
        require!(
            period_not_future(period, Clock::get()?.unix_timestamp),
            OracleError::PeriodInFuture
        );
        // N-05: only the next month can be opened, so one publisher cannot chain locks across periods.
        if ctx.accounts.feed.period != 0 {
            require!(
                next_period(ctx.accounts.feed.period) == Some(period),
                OracleError::PeriodNotNext
            );
        }

        let now = Clock::get()?.unix_timestamp;
        let feed = &mut ctx.accounts.feed;
        if feed.pending_since == 0 || now.saturating_sub(feed.pending_since) >= UPDATE_LOCK_SECS {
            feed.pending_since = now; // starts the trading lock; expiry bounds griefing (review R-02)
        }

        let round = &mut ctx.accounts.round;
        round.config = ctx.accounts.config.key();
        round.period = period;
        round.submitters = Vec::new();
        round.values = Vec::new();
        round.times = Vec::new();
        round.finalized = false;
        round.median = 0;
        round.bump = ctx.bumps.round;
        Ok(())
    }

    /// One submission per registered publisher per period.
    pub fn submit(ctx: Context<Submit>, period: u32, value: u64) -> Result<()> {
        let key = ctx.accounts.publisher.key();
        require!(ctx.accounts.config.publishers.contains(&key), OracleError::NotPublisher);
        require!(period > ctx.accounts.feed.period, OracleError::PeriodNotNewer);
        require!(value > 0 && value <= MAX_VALUE, OracleError::InvalidValue);

        // N-01: every submission (re)arms the trading lock, so it cannot lapse before the value is final.
        ctx.accounts.feed.pending_since = Clock::get()?.unix_timestamp;

        let round = &mut ctx.accounts.round;
        require!(!round.finalized, OracleError::RoundFinalized);
        require!(round.period == period, OracleError::InvalidPeriod);
        require!(!round.submitters.contains(&key), OracleError::AlreadySubmitted);
        require!(round.submitters.len() < MAX_PUBLISHERS, OracleError::RoundFull);

        round.submitters.push(key);
        round.values.push(value);
        round.times.push(Clock::get()?.unix_timestamp);
        Ok(())
    }

    /// N-06: a publisher may correct its own earlier submission until the round is finalized.
    /// Does not re-arm the update lock (otherwise one publisher could hold it indefinitely).
    pub fn update_submission(ctx: Context<Submit>, period: u32, value: u64) -> Result<()> {
        let key = ctx.accounts.publisher.key();
        require!(ctx.accounts.config.publishers.contains(&key), OracleError::NotPublisher);
        require!(value > 0 && value <= MAX_VALUE, OracleError::InvalidValue);
        let round = &mut ctx.accounts.round;
        require!(!round.finalized, OracleError::RoundFinalized);
        require!(round.period == period, OracleError::InvalidPeriod);
        let i = round.submitters.iter().position(|k| *k == key).ok_or(OracleError::NoSubmission)?;
        round.values[i] = value;
        round.times[i] = Clock::get()?.unix_timestamp; // freshness only; the lock is not re-armed
        Ok(())
    }

    /// Anyone may call. Median -> drop outliers -> need >= threshold agreeing -> final median.
    pub fn finalize(ctx: Context<Finalize>, period: u32) -> Result<()> {
        let config = &ctx.accounts.config;
        let feed = &mut ctx.accounts.feed;
        let round = &mut ctx.accounts.round;

        require!(!round.finalized, OracleError::RoundFinalized);
        require!(round.period == period, OracleError::InvalidPeriod);
        require!(period > feed.period, OracleError::PeriodNotNewer);
        let now = Clock::get()?.unix_timestamp;
        require!(period_not_future(period, now), OracleError::PeriodInFuture);
        // V-02: months cannot be skipped (after the first period).
        if feed.period != 0 {
            require!(next_period(feed.period) == Some(period), OracleError::PeriodNotNext);
        }

        // Only fresh submissions (V-01) from publishers still registered count.
        let vals: Vec<u64> = round
            .submitters
            .iter()
            .zip(round.values.iter())
            .zip(round.times.iter())
            .filter(|((k, _), t)| {
                config.publishers.contains(k) && now.saturating_sub(**t) < UPDATE_LOCK_SECS
            })
            .map(|((_, v), _)| *v)
            .collect();
        let m = config.threshold as usize;
        require!(vals.len() >= m, OracleError::NotEnoughSubmissions);

        let first = median(&vals).ok_or(OracleError::NotEnoughSubmissions)?;
        let kept: Vec<u64> = vals
            .iter()
            .copied()
            .filter(|v| within_deviation(*v, first, config.max_round_deviation_bps))
            .collect();
        require!(kept.len() >= m, OracleError::NotEnoughAgreement);
        let value = median(&kept).ok_or(OracleError::NotEnoughAgreement)?;

        let tripped = feed.period != 0
            && breaker_tripped(feed.value, value, config.max_period_change_bps);
        let halted = tripped || feed.status == FeedStatus::Halted;

        feed.value = value;
        feed.period = period;
        feed.published_ts = now;
        feed.pending_since = 0;
        feed.status = if halted { FeedStatus::Halted } else { FeedStatus::Active };

        round.finalized = true;
        round.median = value;

        emit!(RoundFinalized {
            feed_id: config.feed_id,
            period,
            value,
            accepted: u8::try_from(kept.len()).map_err(|_| OracleError::MathOverflow)?,
            halted,
        });
        Ok(())
    }

    /// Admin proposes a full replacement publisher set + threshold; executable after the timelock.
    pub fn propose_config_change(
        ctx: Context<AdminConfig>,
        new_publishers: Vec<Pubkey>,
        new_threshold: u8,
    ) -> Result<()> {
        let config = &mut ctx.accounts.config;
        require!(config.pending.is_none(), OracleError::ChangeAlreadyPending);
        validate_publisher_set(&new_publishers, new_threshold)?;
        let now = Clock::get()?.unix_timestamp;
        let eta = now
            .checked_add(config.timelock_secs)
            .ok_or(OracleError::MathOverflow)?;
        config.pending = Some(PendingChange {
            publishers: new_publishers,
            threshold: new_threshold,
            eta,
            params: None,
        });
        Ok(())
    }

    /// Timelocked change of the risk parameters; the publisher set and threshold stay as they are now.
    pub fn propose_param_change(
        ctx: Context<AdminConfig>,
        max_round_deviation_bps: u16,
        max_period_change_bps: u16,
        max_staleness_secs: i64,
    ) -> Result<()> {
        let config = &mut ctx.accounts.config;
        require!(config.pending.is_none(), OracleError::ChangeAlreadyPending);
        require!(
            max_round_deviation_bps <= 10_000 && max_period_change_bps <= 10_000 && max_staleness_secs > 0,
            OracleError::InvalidParam
        );
        let eta = Clock::get()?
            .unix_timestamp
            .checked_add(config.timelock_secs)
            .ok_or(OracleError::MathOverflow)?;
        config.pending = Some(PendingChange {
            publishers: config.publishers.clone(),
            threshold: config.threshold,
            eta,
            params: Some(ParamChange { max_round_deviation_bps, max_period_change_bps, max_staleness_secs }),
        });
        Ok(())
    }

    pub fn execute_config_change(ctx: Context<AdminConfig>) -> Result<()> {
        let config = &mut ctx.accounts.config;
        let pending = config.pending.clone().ok_or(OracleError::NoPendingChange)?;
        let now = Clock::get()?.unix_timestamp;
        require!(now >= pending.eta, OracleError::TimelockNotElapsed);
        validate_publisher_set(&pending.publishers, pending.threshold)?;
        config.publishers = pending.publishers;
        config.threshold = pending.threshold;
        if let Some(pc) = pending.params {
            config.max_round_deviation_bps = pc.max_round_deviation_bps;
            config.max_period_change_bps = pc.max_period_change_bps;
            config.max_staleness_secs = pc.max_staleness_secs;
        }
        config.pending = None;
        Ok(())
    }

    pub fn cancel_config_change(ctx: Context<AdminConfig>) -> Result<()> {
        let config = &mut ctx.accounts.config;
        require!(config.pending.is_some(), OracleError::NoPendingChange);
        config.pending = None;
        Ok(())
    }

    /// V-04: liveness escape. If the feed is stale (no finalize for `max_staleness_secs`), the admin multisig may
    /// advance the last finalized period to `skip_to` so publishers can resume from the month after it. The value
    /// is kept (and still reads Stale until a new finalize); a large jump then trips the breaker as usual.
    pub fn skip_period(ctx: Context<ResumeFeed>, skip_to: u32) -> Result<()> {
        let now = Clock::get()?.unix_timestamp;
        let max_staleness = ctx.accounts.config.max_staleness_secs;
        let feed = &mut ctx.accounts.feed;
        require!(feed.period != 0, OracleError::FeedNotStale);
        require!(now.saturating_sub(feed.published_ts) >= max_staleness, OracleError::FeedNotStale);
        require!(valid_period(skip_to), OracleError::InvalidPeriod);
        require!(period_not_future(skip_to, now), OracleError::PeriodInFuture);
        let next = next_period(feed.period).ok_or(OracleError::InvalidPeriod)?;
        require!(skip_to >= next, OracleError::InvalidSkip);
        feed.period = skip_to;
        feed.pending_since = 0; // any round for a skipped period is dead
        Ok(())
    }

    /// A registered publisher reclaims the rent of a finalized round. Safe: `open_round` only accepts periods
    /// newer than the feed's last finalized period, so a closed round can never be recreated.
    pub fn close_round(ctx: Context<CloseRound>, _period: u32) -> Result<()> {
        require!(
            ctx.accounts.config.publishers.contains(&ctx.accounts.publisher.key()),
            OracleError::NotPublisher
        );
        require!(ctx.accounts.round.finalized, OracleError::RoundNotFinalized);
        Ok(())
    }

    /// Admin (multisig) clears a circuit-breaker halt after human review.
    pub fn resume_feed(ctx: Context<ResumeFeed>) -> Result<()> {
        let feed = &mut ctx.accounts.feed;
        require!(feed.status == FeedStatus::Halted, OracleError::FeedNotHalted);
        feed.status = FeedStatus::Active;
        Ok(())
    }
}

#[derive(Accounts)]
#[instruction(feed_id: [u8; 16])]
pub struct InitializeFeed<'info> {
    #[account(mut)]
    pub payer: Signer<'info>,
    pub admin: Signer<'info>,
    #[account(
        init, payer = payer, space = 8 + OracleConfig::INIT_SPACE,
        seeds = [b"config", feed_id.as_ref()], bump
    )]
    pub config: Account<'info, OracleConfig>,
    #[account(
        init, payer = payer, space = 8 + FeedState::INIT_SPACE,
        seeds = [b"feed", feed_id.as_ref()], bump
    )]
    pub feed: Account<'info, FeedState>,
    pub system_program: Program<'info, System>,
}

#[derive(Accounts)]
#[instruction(period: u32)]
pub struct OpenRound<'info> {
    #[account(mut)]
    pub publisher: Signer<'info>,
    #[account(seeds = [b"config", config.feed_id.as_ref()], bump = config.bump)]
    pub config: Account<'info, OracleConfig>,
    #[account(
        mut,
        seeds = [b"feed", config.feed_id.as_ref()], bump = feed.bump,
        has_one = config
    )]
    pub feed: Account<'info, FeedState>,
    #[account(
        init, payer = publisher, space = 8 + Round::INIT_SPACE,
        seeds = [b"round", config.feed_id.as_ref(), &period.to_le_bytes()], bump
    )]
    pub round: Account<'info, Round>,
    pub system_program: Program<'info, System>,
}

#[derive(Accounts)]
#[instruction(period: u32)]
pub struct Submit<'info> {
    pub publisher: Signer<'info>,
    #[account(seeds = [b"config", config.feed_id.as_ref()], bump = config.bump)]
    pub config: Account<'info, OracleConfig>,
    #[account(
        mut,
        seeds = [b"feed", config.feed_id.as_ref()], bump = feed.bump,
        has_one = config
    )]
    pub feed: Account<'info, FeedState>,
    #[account(
        mut,
        seeds = [b"round", config.feed_id.as_ref(), &period.to_le_bytes()], bump = round.bump,
        has_one = config
    )]
    pub round: Account<'info, Round>,
}

#[derive(Accounts)]
#[instruction(period: u32)]
pub struct Finalize<'info> {
    pub caller: Signer<'info>,
    #[account(seeds = [b"config", config.feed_id.as_ref()], bump = config.bump)]
    pub config: Account<'info, OracleConfig>,
    #[account(
        mut,
        seeds = [b"feed", config.feed_id.as_ref()], bump = feed.bump,
        has_one = config
    )]
    pub feed: Account<'info, FeedState>,
    #[account(
        mut,
        seeds = [b"round", config.feed_id.as_ref(), &period.to_le_bytes()], bump = round.bump,
        has_one = config
    )]
    pub round: Account<'info, Round>,
}

#[derive(Accounts)]
#[instruction(period: u32)]
pub struct CloseRound<'info> {
    #[account(mut)]
    pub publisher: Signer<'info>,
    #[account(seeds = [b"config", config.feed_id.as_ref()], bump = config.bump)]
    pub config: Account<'info, OracleConfig>,
    #[account(
        mut, close = publisher,
        seeds = [b"round", config.feed_id.as_ref(), &period.to_le_bytes()], bump = round.bump,
        has_one = config
    )]
    pub round: Account<'info, Round>,
}

#[derive(Accounts)]
pub struct AdminConfig<'info> {
    pub admin: Signer<'info>,
    #[account(
        mut,
        seeds = [b"config", config.feed_id.as_ref()], bump = config.bump,
        has_one = admin
    )]
    pub config: Account<'info, OracleConfig>,
}

#[derive(Accounts)]
pub struct ResumeFeed<'info> {
    pub admin: Signer<'info>,
    #[account(
        seeds = [b"config", config.feed_id.as_ref()], bump = config.bump,
        has_one = admin
    )]
    pub config: Account<'info, OracleConfig>,
    #[account(
        mut,
        seeds = [b"feed", config.feed_id.as_ref()], bump = feed.bump,
        has_one = config
    )]
    pub feed: Account<'info, FeedState>,
}

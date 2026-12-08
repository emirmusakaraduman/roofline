use anchor_lang::prelude::*;
use anchor_spl::token::{self, Burn, Mint, MintTo, Token, TokenAccount, Transfer};
use roofline_oracle::state::{FeedState, FeedStatus, OracleConfig, OracleView};

pub mod engine;
pub mod errors;
pub mod math;
pub mod state;

use errors::PerpError;
use state::*;

declare_id!("8oTayAzX6HyDjVDkQZjsTCYSM7zJj2eJ3fF9reB9ue8i");

fn oracle_view(cfg: &OracleConfig, feed: &FeedState, now: i64) -> OracleView {
    feed.view(cfg.max_staleness_secs, now)
}

/// Funding accrues only while the oracle is Active; otherwise the gap is skipped.
fn sync_funding(m: &mut Market, view: &OracleView, now: i64) -> Result<bool> {
    let active = view.status == FeedStatus::Active;
    if active {
        engine::advance_market_funding(m, now, view.value)?;
    } else {
        engine::freeze_funding(m, now);
    }
    Ok(active)
}

#[event]
pub struct TradeEvent {
    pub market: Pubkey,
    pub owner: Pubkey,
    pub size_delta: i64,
    pub new_size: i64,
    pub fill_price: u64,
    pub realized_pnl: i64,
    pub fee: u64,
}

#[event]
pub struct LiquidationEvent {
    pub market: Pubkey,
    pub owner: Pubkey,
    pub keeper: Pubkey,
    pub index_price: u64,
    pub fee: u64,
    pub keeper_reward: u64,
}

#[program]
pub mod roofline_perp {
    use super::*;

    /// Creates the market for an oracle feed. Only the oracle's admin can do this.
    pub fn initialize_market(ctx: Context<InitializeMarket>, params: MarketParams) -> Result<()> {
        engine::validate_params(&params)?;
        let m = &mut ctx.accounts.market;
        m.admin = ctx.accounts.admin.key();
        m.oracle_config = ctx.accounts.oracle_config.key();
        m.oracle_feed = ctx.accounts.oracle_feed.key();
        m.collateral_mint = ctx.accounts.collateral_mint.key();
        m.vault = ctx.accounts.vault.key();
        m.lp_mint = ctx.accounts.lp_mint.key();
        m.paused = false;
        m.skew_scale = params.skew_scale;
        m.max_funding_velocity_daily = params.max_funding_velocity_daily;
        m.max_funding_rate_daily = params.max_funding_rate_daily;
        m.max_oi = params.max_oi;
        m.max_skew = params.max_skew;
        m.min_size = params.min_size;
        m.init_margin_bps = params.init_margin_bps;
        m.maint_margin_bps = params.maint_margin_bps;
        m.liq_fee_bps = params.liq_fee_bps;
        m.trade_fee_bps = params.trade_fee_bps;
        m.lp_reserve_bps = params.lp_reserve_bps;
        m.lp_cooldown_secs = params.lp_cooldown_secs;
        m.long_oi = 0;
        m.short_oi = 0;
        m.long_cost = 0;
        m.short_cost = 0;
        m.funding_rate = 0;
        m.funding_index = 0;
        m.last_funding_ts = Clock::get()?.unix_timestamp;
        m.total_collateral = 0;
        m.lp_assets = 0;
        m.size_idx_sum = 0;
        m.bump = ctx.bumps.market;
        m.vault_bump = ctx.bumps.vault;
        m.lp_mint_bump = ctx.bumps.lp_mint;
        Ok(())
    }

    /// Admin (multisig) only. While paused every user instruction is rejected.
    pub fn set_paused(ctx: Context<SetPaused>, paused: bool) -> Result<()> {
        ctx.accounts.market.paused = paused;
        Ok(())
    }

    pub fn init_position(ctx: Context<InitPosition>) -> Result<()> {
        require!(!ctx.accounts.market.paused, PerpError::Paused);
        let p = &mut ctx.accounts.position;
        p.market = ctx.accounts.market.key();
        p.owner = ctx.accounts.owner.key();
        p.size = 0;
        p.entry_price = 0;
        p.collateral = 0;
        p.last_funding_index = ctx.accounts.market.funding_index;
        p.bump = ctx.bumps.position;
        Ok(())
    }

    /// Reclaims rent of an empty position (size == 0, collateral == 0).
    pub fn close_position_account(_ctx: Context<ClosePositionAccount>) -> Result<()> {
        Ok(())
    }

    pub fn deposit_collateral(ctx: Context<CollateralIo>, amount: u64) -> Result<()> {
        require!(!ctx.accounts.market.paused, PerpError::Paused);
        require!(amount > 0, PerpError::ZeroAmount);
        token::transfer(
            CpiContext::new(
                ctx.accounts.token_program.to_account_info(),
                Transfer {
                    from: ctx.accounts.owner_token.to_account_info(),
                    to: ctx.accounts.vault.to_account_info(),
                    authority: ctx.accounts.owner.to_account_info(),
                },
            ),
            amount,
        )?;
        let p = &mut ctx.accounts.position;
        p.collateral = p.collateral.checked_add(amount).ok_or(PerpError::MathOverflow)?;
        let m = &mut ctx.accounts.market;
        m.total_collateral = m.total_collateral.checked_add(amount).ok_or(PerpError::MathOverflow)?;
        Ok(())
    }

    pub fn withdraw_collateral(ctx: Context<CollateralIo>, amount: u64) -> Result<()> {
        require!(!ctx.accounts.market.paused, PerpError::Paused);
        let now = Clock::get()?.unix_timestamp;
        let view = oracle_view(&ctx.accounts.oracle_config, &ctx.accounts.oracle_feed, now);
        let m = &mut ctx.accounts.market;
        let p = &mut ctx.accounts.position;
        let active = sync_funding(m, &view, now)?;
        engine::settle_position_funding(m, p)?;
        if p.size != 0 {
            // Valuing an open position needs a live price.
            require!(active, PerpError::OracleNotActive);
            // N-02: no exits at the stale price while a newer value is pending.
            require!(!view.update_pending, PerpError::UpdatePending);
        }
        engine::check_withdraw(m, p, amount, view.value)?;
        p.collateral = p.collateral.checked_sub(amount).ok_or(PerpError::MathOverflow)?;
        m.total_collateral = m.total_collateral.checked_sub(amount).ok_or(PerpError::MathOverflow)?;

        let cfg = m.oracle_config;
        let bump = [m.bump];
        let seeds: &[&[u8]] = &[b"market", cfg.as_ref(), &bump];
        token::transfer(
            CpiContext::new_with_signer(
                ctx.accounts.token_program.to_account_info(),
                Transfer {
                    from: ctx.accounts.vault.to_account_info(),
                    to: ctx.accounts.owner_token.to_account_info(),
                    authority: ctx.accounts.market.to_account_info(),
                },
                &[seeds],
            ),
            amount,
        )?;
        Ok(())
    }

    /// Changes the position by a signed size. Increasing needs an Active oracle; reducing and
    /// closing are always allowed (reduce-only mode when the oracle is Stale/Halted).
    pub fn open_or_modify_position(ctx: Context<Trade>, size_delta: i64) -> Result<()> {
        require!(!ctx.accounts.market.paused, PerpError::Paused);
        trade(ctx, size_delta)
    }

    pub fn close_position(ctx: Context<Trade>) -> Result<()> {
        require!(!ctx.accounts.market.paused, PerpError::Paused);
        let size = ctx.accounts.position.size;
        require!(size != 0, PerpError::NoPosition);
        trade(ctx, size.checked_neg().ok_or(PerpError::MathOverflow)?)
    }

    /// Anyone may call. Needs an Active oracle; closes at the oracle index; pays the keeper.
    pub fn liquidate(ctx: Context<Liquidate>) -> Result<()> {
        require!(!ctx.accounts.market.paused, PerpError::Paused);
        let now = Clock::get()?.unix_timestamp;
        let view = oracle_view(&ctx.accounts.oracle_config, &ctx.accounts.oracle_feed, now);
        require!(view.status == FeedStatus::Active, PerpError::OracleNotActive);
        require!(!view.update_pending, PerpError::UpdatePending); // N-07

        let m = &mut ctx.accounts.market;
        let p = &mut ctx.accounts.position;
        engine::advance_market_funding(m, now, view.value)?;
        engine::settle_position_funding(m, p)?;
        let out = engine::liquidate(m, p, view.value)?;

        if out.keeper_reward > 0 {
            let cfg = m.oracle_config;
            let bump = [m.bump];
            let seeds: &[&[u8]] = &[b"market", cfg.as_ref(), &bump];
            token::transfer(
                CpiContext::new_with_signer(
                    ctx.accounts.token_program.to_account_info(),
                    Transfer {
                        from: ctx.accounts.vault.to_account_info(),
                        to: ctx.accounts.keeper_token.to_account_info(),
                        authority: ctx.accounts.market.to_account_info(),
                    },
                    &[seeds],
                ),
                out.keeper_reward,
            )?;
        }
        emit!(LiquidationEvent {
            market: ctx.accounts.market.key(),
            owner: ctx.accounts.position.owner,
            keeper: ctx.accounts.keeper.key(),
            index_price: view.value,
            fee: out.fee,
            keeper_reward: out.keeper_reward,
        });
        Ok(())
    }

    /// Anyone may call: accrues market funding and realizes it on one position.
    pub fn settle_funding(ctx: Context<SettleFunding>) -> Result<()> {
        require!(!ctx.accounts.market.paused, PerpError::Paused);
        let now = Clock::get()?.unix_timestamp;
        let view = oracle_view(&ctx.accounts.oracle_config, &ctx.accounts.oracle_feed, now);
        let m = &mut ctx.accounts.market;
        sync_funding(m, &view, now)?;
        engine::settle_position_funding(m, &mut ctx.accounts.position)?;
        Ok(())
    }

    pub fn init_lp_position(ctx: Context<InitLpPosition>) -> Result<()> {
        require!(!ctx.accounts.market.paused, PerpError::Paused);
        let l = &mut ctx.accounts.lp_position;
        l.market = ctx.accounts.market.key();
        l.owner = ctx.accounts.owner.key();
        l.last_deposit_ts = 0;
        l.shares = 0;
        l.bump = ctx.bumps.lp_position;
        Ok(())
    }

    pub fn lp_deposit(ctx: Context<LpIo>, amount: u64) -> Result<()> {
        require!(!ctx.accounts.market.paused, PerpError::Paused);
        let now = Clock::get()?.unix_timestamp;
        let view = oracle_view(&ctx.accounts.oracle_config, &ctx.accounts.oracle_feed, now);
        let m = &mut ctx.accounts.market;
        if m.long_oi != 0 || m.short_oi != 0 {
            require!(view.status == FeedStatus::Active, PerpError::OracleNotActive);
            require!(!view.update_pending, PerpError::UpdatePending);
        }
        if m.long_oi != 0 || m.short_oi != 0 {
            engine::advance_market_funding(m, now, view.value)?; // N-04: pool valued with funding up to date
        }
        let shares = engine::shares_for_deposit(m, amount, ctx.accounts.lp_mint.supply, view.value)?;
        engine::apply_lp_deposit(m, amount)?;
        ctx.accounts.lp_position.last_deposit_ts = now;
        ctx.accounts.lp_position.shares = ctx
            .accounts
            .lp_position
            .shares
            .checked_add(shares)
            .ok_or(PerpError::MathOverflow)?;

        token::transfer(
            CpiContext::new(
                ctx.accounts.token_program.to_account_info(),
                Transfer {
                    from: ctx.accounts.owner_token.to_account_info(),
                    to: ctx.accounts.vault.to_account_info(),
                    authority: ctx.accounts.owner.to_account_info(),
                },
            ),
            amount,
        )?;
        let cfg = ctx.accounts.market.oracle_config;
        let bump = [ctx.accounts.market.bump];
        let seeds: &[&[u8]] = &[b"market", cfg.as_ref(), &bump];
        token::mint_to(
            CpiContext::new_with_signer(
                ctx.accounts.token_program.to_account_info(),
                MintTo {
                    mint: ctx.accounts.lp_mint.to_account_info(),
                    to: ctx.accounts.owner_lp_token.to_account_info(),
                    authority: ctx.accounts.market.to_account_info(),
                },
                &[seeds],
            ),
            shares,
        )?;
        Ok(())
    }

    pub fn lp_withdraw(ctx: Context<LpIo>, shares: u64) -> Result<()> {
        require!(!ctx.accounts.market.paused, PerpError::Paused);
        let now = Clock::get()?.unix_timestamp;
        let m = &mut ctx.accounts.market;
        let unlock = ctx
            .accounts
            .lp_position
            .last_deposit_ts
            .checked_add(m.lp_cooldown_secs)
            .ok_or(PerpError::MathOverflow)?;
        require!(now >= unlock, PerpError::CooldownActive);
        require!(shares <= ctx.accounts.owner_lp_token.amount, PerpError::InsufficientShares);
        require!(shares <= ctx.accounts.lp_position.shares, PerpError::InsufficientShares);

        let view = oracle_view(&ctx.accounts.oracle_config, &ctx.accounts.oracle_feed, now);
        if m.long_oi != 0 || m.short_oi != 0 {
            require!(view.status == FeedStatus::Active, PerpError::OracleNotActive);
            require!(!view.update_pending, PerpError::UpdatePending);
        }
        if m.long_oi != 0 || m.short_oi != 0 {
            engine::advance_market_funding(m, now, view.value)?; // N-04: pool valued with funding up to date
        }
        let amount = engine::amount_for_withdraw(m, shares, ctx.accounts.lp_mint.supply, view.value)?;
        require!(amount > 0, PerpError::ZeroAmount);
        engine::check_lp_reserve(m, amount, view.value)?;
        engine::apply_lp_withdraw(m, amount)?;
        ctx.accounts.lp_position.shares = ctx
            .accounts
            .lp_position
            .shares
            .checked_sub(shares)
            .ok_or(PerpError::InsufficientShares)?;

        token::burn(
            CpiContext::new(
                ctx.accounts.token_program.to_account_info(),
                Burn {
                    mint: ctx.accounts.lp_mint.to_account_info(),
                    from: ctx.accounts.owner_lp_token.to_account_info(),
                    authority: ctx.accounts.owner.to_account_info(),
                },
            ),
            shares,
        )?;
        let cfg = ctx.accounts.market.oracle_config;
        let bump = [ctx.accounts.market.bump];
        let seeds: &[&[u8]] = &[b"market", cfg.as_ref(), &bump];
        token::transfer(
            CpiContext::new_with_signer(
                ctx.accounts.token_program.to_account_info(),
                Transfer {
                    from: ctx.accounts.vault.to_account_info(),
                    to: ctx.accounts.owner_token.to_account_info(),
                    authority: ctx.accounts.market.to_account_info(),
                },
                &[seeds],
            ),
            amount,
        )?;
        Ok(())
    }
}

fn trade(ctx: Context<Trade>, size_delta: i64) -> Result<()> {
    let now = Clock::get()?.unix_timestamp;
    let view = oracle_view(&ctx.accounts.oracle_config, &ctx.accounts.oracle_feed, now);
    // A Halted feed holds an unconfirmed value (circuit breaker tripped): even reducing at it would let a
    // manipulated price drain the pool (review R-01). Trading resumes after the admin calls `resume_feed`.
    require!(view.status != FeedStatus::Halted, PerpError::OracleHalted);
    // N-02: while a newer value is pending every trade (reduce/close too) is refused; otherwise informed holders
    // exit at the stale price. The lock is bounded (UPDATE_LOCK_SECS) and cleared by `finalize`.
    require!(!view.update_pending, PerpError::UpdatePending);
    let m = &mut ctx.accounts.market;
    let p = &mut ctx.accounts.position;
    let active = sync_funding(m, &view, now)?;
    engine::settle_position_funding(m, p)?;
    let out = engine::apply_trade(m, p, size_delta, view.value, active)?;
    emit!(TradeEvent {
        market: ctx.accounts.market.key(),
        owner: ctx.accounts.owner.key(),
        size_delta,
        new_size: out.new_size,
        fill_price: out.fill_price,
        realized_pnl: i64::try_from(out.realized_pnl).map_err(|_| PerpError::MathOverflow)?,
        fee: out.fee,
    });
    Ok(())
}

// ============================================================================ accounts

#[derive(Accounts)]
pub struct InitializeMarket<'info> {
    #[account(mut)]
    pub payer: Signer<'info>,
    /// Must be the oracle's admin (multisig in production).
    #[account(constraint = oracle_config.admin == admin.key() @ PerpError::Unauthorized)]
    pub admin: Signer<'info>,
    /// Owner/discriminator checked by `Account`; its address seeds the market PDA.
    pub oracle_config: Box<Account<'info, OracleConfig>>,
    #[account(constraint = oracle_feed.config == oracle_config.key() @ PerpError::InvalidOracle)]
    pub oracle_feed: Box<Account<'info, FeedState>>,
    #[account(
        constraint = collateral_mint.decimals == 6 @ PerpError::InvalidParam,
        constraint = collateral_mint.freeze_authority.is_none() @ PerpError::InvalidParam,
    )]
    pub collateral_mint: Box<Account<'info, Mint>>,
    #[account(
        init, payer = payer, space = 8 + Market::INIT_SPACE,
        seeds = [b"market", oracle_config.key().as_ref()], bump
    )]
    pub market: Box<Account<'info, Market>>,
    #[account(
        init, payer = payer,
        seeds = [b"vault", market.key().as_ref()], bump,
        token::mint = collateral_mint, token::authority = market,
    )]
    pub vault: Box<Account<'info, TokenAccount>>,
    #[account(
        init, payer = payer,
        seeds = [b"lp_mint", market.key().as_ref()], bump,
        mint::decimals = 6, mint::authority = market,
    )]
    pub lp_mint: Box<Account<'info, Mint>>,
    pub token_program: Program<'info, Token>,
    pub system_program: Program<'info, System>,
}

#[derive(Accounts)]
pub struct SetPaused<'info> {
    pub admin: Signer<'info>,
    #[account(
        mut,
        seeds = [b"market", market.oracle_config.as_ref()], bump = market.bump,
        has_one = admin @ PerpError::Unauthorized
    )]
    pub market: Account<'info, Market>,
}

#[derive(Accounts)]
pub struct InitPosition<'info> {
    #[account(mut)]
    pub owner: Signer<'info>,
    #[account(seeds = [b"market", market.oracle_config.as_ref()], bump = market.bump)]
    pub market: Account<'info, Market>,
    #[account(
        init, payer = owner, space = 8 + Position::INIT_SPACE,
        seeds = [b"position", market.key().as_ref(), owner.key().as_ref()], bump
    )]
    pub position: Account<'info, Position>,
    pub system_program: Program<'info, System>,
}

#[derive(Accounts)]
pub struct ClosePositionAccount<'info> {
    #[account(mut)]
    pub owner: Signer<'info>,
    #[account(seeds = [b"market", market.oracle_config.as_ref()], bump = market.bump)]
    pub market: Account<'info, Market>,
    #[account(
        mut, close = owner,
        seeds = [b"position", market.key().as_ref(), owner.key().as_ref()], bump = position.bump,
        has_one = market, has_one = owner,
        constraint = position.size == 0 && position.collateral == 0 @ PerpError::PositionNotEmpty
    )]
    pub position: Account<'info, Position>,
}

#[derive(Accounts)]
pub struct CollateralIo<'info> {
    pub owner: Signer<'info>,
    #[account(
        mut,
        seeds = [b"market", market.oracle_config.as_ref()], bump = market.bump,
        has_one = oracle_config @ PerpError::InvalidOracle,
        has_one = oracle_feed @ PerpError::InvalidOracle,
    )]
    pub market: Box<Account<'info, Market>>,
    pub oracle_config: Box<Account<'info, OracleConfig>>,
    #[account(constraint = oracle_feed.config == oracle_config.key() @ PerpError::InvalidOracle)]
    pub oracle_feed: Box<Account<'info, FeedState>>,
    #[account(
        mut,
        seeds = [b"position", market.key().as_ref(), owner.key().as_ref()], bump = position.bump,
        has_one = market, has_one = owner,
    )]
    pub position: Box<Account<'info, Position>>,
    #[account(mut, token::mint = market.collateral_mint, token::authority = owner)]
    pub owner_token: Box<Account<'info, TokenAccount>>,
    #[account(mut, address = market.vault)]
    pub vault: Box<Account<'info, TokenAccount>>,
    pub token_program: Program<'info, Token>,
}

#[derive(Accounts)]
pub struct Trade<'info> {
    pub owner: Signer<'info>,
    #[account(
        mut,
        seeds = [b"market", market.oracle_config.as_ref()], bump = market.bump,
        has_one = oracle_config @ PerpError::InvalidOracle,
        has_one = oracle_feed @ PerpError::InvalidOracle,
    )]
    pub market: Box<Account<'info, Market>>,
    pub oracle_config: Box<Account<'info, OracleConfig>>,
    #[account(constraint = oracle_feed.config == oracle_config.key() @ PerpError::InvalidOracle)]
    pub oracle_feed: Box<Account<'info, FeedState>>,
    #[account(
        mut,
        seeds = [b"position", market.key().as_ref(), owner.key().as_ref()], bump = position.bump,
        has_one = market, has_one = owner,
    )]
    pub position: Box<Account<'info, Position>>,
}

#[derive(Accounts)]
pub struct Liquidate<'info> {
    pub keeper: Signer<'info>,
    #[account(
        mut,
        seeds = [b"market", market.oracle_config.as_ref()], bump = market.bump,
        has_one = oracle_config @ PerpError::InvalidOracle,
        has_one = oracle_feed @ PerpError::InvalidOracle,
    )]
    pub market: Box<Account<'info, Market>>,
    pub oracle_config: Box<Account<'info, OracleConfig>>,
    #[account(constraint = oracle_feed.config == oracle_config.key() @ PerpError::InvalidOracle)]
    pub oracle_feed: Box<Account<'info, FeedState>>,
    #[account(
        mut,
        seeds = [b"position", market.key().as_ref(), position.owner.as_ref()], bump = position.bump,
        has_one = market,
    )]
    pub position: Box<Account<'info, Position>>,
    #[account(mut, token::mint = market.collateral_mint, token::authority = keeper)]
    pub keeper_token: Box<Account<'info, TokenAccount>>,
    #[account(mut, address = market.vault)]
    pub vault: Box<Account<'info, TokenAccount>>,
    pub token_program: Program<'info, Token>,
}

#[derive(Accounts)]
pub struct SettleFunding<'info> {
    pub caller: Signer<'info>,
    #[account(
        mut,
        seeds = [b"market", market.oracle_config.as_ref()], bump = market.bump,
        has_one = oracle_config @ PerpError::InvalidOracle,
        has_one = oracle_feed @ PerpError::InvalidOracle,
    )]
    pub market: Box<Account<'info, Market>>,
    pub oracle_config: Box<Account<'info, OracleConfig>>,
    #[account(constraint = oracle_feed.config == oracle_config.key() @ PerpError::InvalidOracle)]
    pub oracle_feed: Box<Account<'info, FeedState>>,
    #[account(
        mut,
        seeds = [b"position", market.key().as_ref(), position.owner.as_ref()], bump = position.bump,
        has_one = market,
    )]
    pub position: Box<Account<'info, Position>>,
}

#[derive(Accounts)]
pub struct InitLpPosition<'info> {
    #[account(mut)]
    pub owner: Signer<'info>,
    #[account(seeds = [b"market", market.oracle_config.as_ref()], bump = market.bump)]
    pub market: Account<'info, Market>,
    #[account(
        init, payer = owner, space = 8 + LpPosition::INIT_SPACE,
        seeds = [b"lp", market.key().as_ref(), owner.key().as_ref()], bump
    )]
    pub lp_position: Account<'info, LpPosition>,
    pub system_program: Program<'info, System>,
}

#[derive(Accounts)]
pub struct LpIo<'info> {
    pub owner: Signer<'info>,
    #[account(
        mut,
        seeds = [b"market", market.oracle_config.as_ref()], bump = market.bump,
        has_one = oracle_config @ PerpError::InvalidOracle,
        has_one = oracle_feed @ PerpError::InvalidOracle,
    )]
    pub market: Box<Account<'info, Market>>,
    pub oracle_config: Box<Account<'info, OracleConfig>>,
    #[account(constraint = oracle_feed.config == oracle_config.key() @ PerpError::InvalidOracle)]
    pub oracle_feed: Box<Account<'info, FeedState>>,
    #[account(
        mut,
        seeds = [b"lp", market.key().as_ref(), owner.key().as_ref()], bump = lp_position.bump,
        has_one = market, has_one = owner,
    )]
    pub lp_position: Box<Account<'info, LpPosition>>,
    #[account(mut, address = market.lp_mint)]
    pub lp_mint: Box<Account<'info, Mint>>,
    #[account(mut, token::mint = lp_mint, token::authority = owner)]
    pub owner_lp_token: Box<Account<'info, TokenAccount>>,
    #[account(mut, token::mint = market.collateral_mint, token::authority = owner)]
    pub owner_token: Box<Account<'info, TokenAccount>>,
    #[account(mut, address = market.vault)]
    pub vault: Box<Account<'info, TokenAccount>>,
    pub token_program: Program<'info, Token>,
}

//! Roofline perp fuzz harness (Trident).
//!
//! Every iteration builds a fresh market (real `initialize_market`), 4 traders/LPs, and then runs random
//! flows against the real SBF binary. After EVERY flow the protocol invariants below are re-checked and the
//! harness panics (= Trident failure) on any violation:
//!   I1  vault token balance == market.total_collateral + market.lp_assets          (solvency / no unbacked funds)
//!   I2  sum(position.collateral) == market.total_collateral
//!   I3  market.long_oi / short_oi == sum of long / short position sizes
//!   I4  market.long_cost / short_cost == sum(|size| * entry_price)
//!   I5  OI <= max_oi, |skew| <= max_oi (max_skew only gates exposure-increasing trades; reductions/liquidations may exceed it by design)
//!   I6  no program panic in logs (checked-math failures return the custom MathOverflow error, which is fine)
//!   I7  LP share supply > 0  <=>  lp_assets > 0 is not required, but a successful LP withdraw must never
//!       pay out more than the withdrawer's pro-rata share of `lp_assets` (checked on the cash delta)
use fuzz_accounts::*;
use trident_fuzz::fuzzing::*;
mod fuzz_accounts;
mod types;
use types::roofline_perp::*;

const T0: i64 = 1_700_000_000;
const DAY: i64 = 86_400;
const IDX0: u64 = 350_000_000;
const PERIOD: u32 = 202609;
const N_USERS: usize = 4;
const START_USDC: u64 = 2_000_000_000_000; // 2M USDC per user


struct U {
    owner: Pubkey,
    token: Pubkey,
    lp_token: Pubkey,
    position: Pubkey,
    lp_position: Pubkey,
}

#[derive(Default)]
struct World {
    ready: bool,
    paused: bool,
    perp: Pubkey,
    oracle_prog: Pubkey,
    feed_id: [u8; 16],
    oracle_cfg: Pubkey,
    oracle_feed: Pubkey,
    admin: Pubkey,
    mint: Pubkey,
    market: Pubkey,
    vault: Pubkey,
    lp_mint: Pubkey,
    index: u64,
    period: u32,
    users: Vec<UBox>,
    ok_calls: u64,
    stats: std::collections::BTreeMap<String, (u64, u64)>,
}
struct UBox(U);
impl Default for UBox {
    fn default() -> Self {
        UBox(U {
            owner: Pubkey::default(),
            token: Pubkey::default(),
            lp_token: Pubkey::default(),
            position: Pubkey::default(),
            lp_position: Pubkey::default(),
        })
    }
}

#[derive(FuzzTestMethods)]
struct FuzzTest {
    trident: Trident,
    fuzz_accounts: AccountAddresses,
    w: World,
}

fn token_amount(t: &mut Trident, key: &Pubkey) -> u64 {
    let a = t.get_account(key);
    let d = a.data();
    if d.len() < 72 {
        return 0;
    }
    u64::from_le_bytes(d[64..72].try_into().unwrap())
}

fn mint_supply(t: &mut Trident, key: &Pubkey) -> u64 {
    let a = t.get_account(key);
    let d = a.data();
    if d.len() < 44 {
        return 0;
    }
    u64::from_le_bytes(d[36..44].try_into().unwrap())
}

#[flow_executor]
impl FuzzTest {
    fn new() -> Self {
        Self {
            trident: Trident::default(),
            fuzz_accounts: AccountAddresses::default(),
            w: World::default(),
        }
    }

    // ---------------------------------------------------------------- setup
    #[init]
    fn start(&mut self) {
        let perp = Pubkey::from_str_const("8oTayAzX6HyDjVDkQZjsTCYSM7zJj2eJ3fF9reB9ue8i");
        let oracle_prog = Pubkey::from_str_const("AVoNFULDAHZiAmpkz9RzkN4ELeeNZU2FoRLR1hBQRsrq");
        let admin = self.trident.payer().pubkey();
        self.trident.airdrop(&admin, 100_000_000_000);
        self.trident.warp_to_timestamp(T0);

        let mut feed_id = [0u8; 16];
        feed_id[..6].copy_from_slice(b"NYXRSA");
        let (oracle_cfg, cb) = self.trident.find_program_address(&[b"config", &feed_id], &oracle_prog);
        let (oracle_feed, fb) = self.trident.find_program_address(&[b"feed", &feed_id], &oracle_prog);
        let cfg = OracleConfig {
            feed_id,
            admin,
            publishers: vec![self.trident.random_pubkey(), self.trident.random_pubkey(), self.trident.random_pubkey()],
            threshold: 2,
            max_round_deviation_bps: 50,
            max_period_change_bps: 500,
            max_staleness_secs: 75 * DAY,
            timelock_secs: 60,
            pending: None,
            bump: cb,
        };
        self.trident.set_account_with_type(&oracle_cfg, &oracle_prog, &cfg, None);
        let feed = FeedState {
            config: oracle_cfg,
            feed_id,
            value: IDX0,
            period: PERIOD,
            published_ts: T0,
            status: FeedStatus::Active,
            pending_since: 0,
            bump: fb,
        };
        self.trident.set_account_with_type(&oracle_feed, &oracle_prog, &feed, None);

        // collateral mint (6 decimals, no freeze authority), admin is mint authority
        let mint = self.trident.random_pubkey();
        let ixs = self.trident.initialize_mint(&admin, &mint, 6, &admin, None);
        assert!(self.trident.process_transaction(&ixs, Some("mint")).is_success(), "mint setup");

        let (market, _) = self.trident.find_program_address(&[b"market", oracle_cfg.as_ref()], &perp);
        let (vault, _) = self.trident.find_program_address(&[b"vault", market.as_ref()], &perp);
        let (lp_mint, _) = self.trident.find_program_address(&[b"lp_mint", market.as_ref()], &perp);

        // Randomised (but valid) market parameters.
        let skew_scale = self.trident.random_from_range(200_000_000_000u64..=2_000_000_000_000u64);
        let max_oi = self.trident.random_from_range(skew_scale / 20..=skew_scale / 2);
        let max_skew = self.trident.random_from_range(max_oi / 4 + 1..=(skew_scale / 2).min(max_oi));
        let params = MarketParams {
            skew_scale,
            max_funding_velocity_daily: self.trident.random_from_range(1_000u64..=200_000u64),
            max_funding_rate_daily: self.trident.random_from_range(10_000u64..=300_000u64),
            max_oi,
            max_skew,
            min_size: 1_000,
            init_margin_bps: 3_300,
            maint_margin_bps: 1_500,
            liq_fee_bps: 200,
            trade_fee_bps: 10,
            lp_reserve_bps: self.trident.random_from_range(0u16..=5_000u16),
            lp_cooldown_secs: self.trident.random_from_range(0i64..=7_200i64),
        };
        let ix = InitializeMarketInstruction::data(InitializeMarketInstructionData::new(params))
            .accounts(InitializeMarketInstructionAccounts::new(
                admin, admin, oracle_cfg, oracle_feed, mint, market, vault, lp_mint,
            ))
            .instruction();
        let r = self.trident.process_transaction(&[ix], Some("initialize_market"));
        assert!(r.is_success(), "initialize_market failed: {:?}", r.logs());

        let mut users = Vec::new();
        for _ in 0..N_USERS {
            let owner = self.trident.random_pubkey();
            self.trident.airdrop(&owner, 10_000_000_000);
            let token = self.trident.random_pubkey();
            let lp_token = self.trident.random_pubkey();
            let mut ixs = self.trident.initialize_token_account(&admin, &token, &mint, &owner);
            ixs.extend(self.trident.initialize_token_account(&admin, &lp_token, &lp_mint, &owner));
            ixs.push(self.trident.mint_to(&token, &mint, &admin, START_USDC));
            let r = self.trident.process_transaction(&ixs, Some("user_setup"));
            assert!(r.is_success(), "user setup failed: {:?}", r.logs());
            let (position, _) = self.trident.find_program_address(&[b"position", market.as_ref(), owner.as_ref()], &perp);
            let (lp_position, _) = self.trident.find_program_address(&[b"lp", market.as_ref(), owner.as_ref()], &perp);
            let a = InitPositionInstruction::data(InitPositionInstructionData::new())
                .accounts(InitPositionInstructionAccounts::new(owner, market, position))
                .instruction();
            let b = InitLpPositionInstruction::data(InitLpPositionInstructionData::new())
                .accounts(InitLpPositionInstructionAccounts::new(owner, market, lp_position))
                .instruction();
            let r = self.trident.process_transaction(&[a, b], Some("init_positions"));
            assert!(r.is_success(), "init positions failed: {:?}", r.logs());
            users.push(UBox(U { owner, token, lp_token, position, lp_position }));
        }

        self.w = World {
            ready: true,
            paused: false,
            perp,
            oracle_prog,
            feed_id,
            oracle_cfg,
            oracle_feed,
            admin,
            mint,
            market,
            vault,
            lp_mint,
            index: IDX0,
            period: PERIOD,
            users,
            ok_calls: 0,
            stats: Default::default(),
        };
        // Seed LP liquidity so trading is possible.
        self.lp_deposit_for(0, 500_000_000_000);
        for i in 0..N_USERS {
            let (owner, tok, _, pos, _) = self.u(i);
            let w = &self.w;
            let ix = DepositCollateralInstruction::data(DepositCollateralInstructionData::new(300_000_000_000))
                .accounts(DepositCollateralInstructionAccounts::new(owner, w.market, w.oracle_cfg, w.oracle_feed, pos, tok, w.vault))
                .instruction();
            assert!(self.run("deposit_collateral", ix), "initial deposit");
        }
        self.check();
    }

    // ---------------------------------------------------------------- helpers
    fn run(&mut self, name: &str, ix: Instruction) -> bool {
        let r = self.trident.process_transaction(&[ix], Some(name));
        let ok = r.is_success();
        for l in r.logs().lines() {
            let l = l.to_lowercase();
            assert!(!l.contains("panicked"), "{name}: program panicked: {l}");
        }
        *self.w.stats.entry(name.to_string()).or_insert((0, 0)) = {
            let e = self.w.stats.get(name).copied().unwrap_or((0, 0));
            (e.0 + ok as u64, e.1 + 1)
        };
        if ok {
            self.w.ok_calls += 1;
        }
        ok
    }

    fn u(&self, i: usize) -> (Pubkey, Pubkey, Pubkey, Pubkey, Pubkey) {
        let u = &self.w.users[i].0;
        (u.owner, u.token, u.lp_token, u.position, u.lp_position)
    }

    fn pick(&mut self) -> usize {
        self.trident.random_from_range(0..N_USERS)
    }

    fn amount(&mut self, max: u64) -> u64 {
        match self.trident.random_from_range(0u8..10) {
            0 => 0,
            1 => 1,
            2 => max,
            3 => max.saturating_add(1),
            _ => self.trident.random_from_range(1..=max.max(1)),
        }
    }

    fn lp_deposit_for(&mut self, i: usize, amount: u64) -> bool {
        let w = &self.w;
        let (owner, tok, lptok, _, lpp) = self.u(i);
        let ix = LpDepositInstruction::data(LpDepositInstructionData::new(amount))
            .accounts(LpDepositInstructionAccounts::new(
                owner, w.market, w.oracle_cfg, w.oracle_feed, lpp, w.lp_mint, lptok, tok, w.vault,
            ))
            .instruction();
        self.run("lp_deposit", ix)
    }

    fn set_oracle(&mut self, value: u64, status: FeedStatus) {
        let now = self.trident.get_sysvar::<solana_sdk::clock::Clock>().unix_timestamp;
        let (cfg, prog, fid) = (self.w.oracle_cfg, self.w.oracle_prog, self.w.feed_id);
        let (feed_key, fb) = self.trident.find_program_address(&[b"feed", &fid], &prog);
        let feed = FeedState { config: cfg, feed_id: fid, value, period: self.w.period, published_ts: now, status, pending_since: 0, bump: fb };
        self.trident.set_account_with_type(&feed_key, &prog, &feed, None);
        self.w.index = value;
    }

    // ---------------------------------------------------------------- invariants
    fn check(&mut self) {
        if !self.w.ready {
            return;
        }
        let (market, vault) = (self.w.market, self.w.vault);
        let m: Market = self.trident.get_account_with_type(&market, None).expect("market readable");
        let vault_bal = token_amount(&mut self.trident, &vault);
        assert_eq!(
            vault_bal as u128,
            m.total_collateral as u128 + m.lp_assets as u128,
            "I1 vault {} != total_collateral {} + lp_assets {}",
            vault_bal, m.total_collateral, m.lp_assets
        );

        let (mut coll, mut lo, mut so, mut lc, mut sc) = (0u128, 0u128, 0u128, 0u128, 0u128);
        for i in 0..N_USERS {
            let (_, _, _, pos, _) = self.u(i);
            let p: Position = self.trident.get_account_with_type(&pos, None).expect("position readable");
            coll += p.collateral as u128;
            let abs = p.size.unsigned_abs() as u128;
            if p.size > 0 {
                lo += abs;
                lc += abs * p.entry_price as u128;
            } else if p.size < 0 {
                so += abs;
                sc += abs * p.entry_price as u128;
            }
        }
        assert_eq!(coll, m.total_collateral as u128, "I2 sum(position.collateral) != total_collateral");
        assert_eq!(lo, m.long_oi as u128, "I3 long_oi mismatch");
        assert_eq!(so, m.short_oi as u128, "I3 short_oi mismatch");
        assert_eq!(lc, m.long_cost, "I4 long_cost mismatch");
        assert_eq!(sc, m.short_cost, "I4 short_cost mismatch");
        assert!(m.long_oi <= m.max_oi && m.short_oi <= m.max_oi, "I5 OI above max_oi");
        let skew = (m.long_oi as i128 - m.short_oi as i128).unsigned_abs();
        assert!(skew <= m.max_oi as u128, "I5 |skew| above max_oi");
    }

    // ---------------------------------------------------------------- flows
    #[flow]
    fn deposit_collateral(&mut self) {
        let i = self.pick();
        let (owner, tok, _, pos, _) = self.u(i);
        let bal = token_amount(&mut self.trident, &tok);
        let amt = self.amount(bal.min(200_000_000_000));
        let w = &self.w;
        let ix = DepositCollateralInstruction::data(DepositCollateralInstructionData::new(amt))
            .accounts(DepositCollateralInstructionAccounts::new(owner, w.market, w.oracle_cfg, w.oracle_feed, pos, tok, w.vault))
            .instruction();
        self.run("deposit_collateral", ix);
        self.check();
    }

    #[flow]
    fn withdraw_collateral(&mut self) {
        let i = self.pick();
        let (owner, tok, _, pos, _) = self.u(i);
        let p: Position = self.trident.get_account_with_type(&pos, None).unwrap();
        let amt = self.amount(p.collateral);
        let w = &self.w;
        let before = token_amount(&mut self.trident, &tok);
        let ix = WithdrawCollateralInstruction::data(WithdrawCollateralInstructionData::new(amt))
            .accounts(WithdrawCollateralInstructionAccounts::new(owner, w.market, w.oracle_cfg, w.oracle_feed, pos, tok, w.vault))
            .instruction();
        let ok = self.run("withdraw_collateral", ix);
        if ok {
            let after = token_amount(&mut self.trident, &tok);
            assert!(after - before <= amt, "withdrew more than requested");
        }
        self.check();
    }

    #[flow]
    fn trade(&mut self) {
        let i = self.pick();
        let (owner, _, _, pos, _) = self.u(i);
        let mag: i64 = match self.trident.random_from_range(0u8..8) {
            0 => self.trident.random_from_range(1i64..=2_000),
            1 => self.trident.random_from_range(1_000i64..=100_000),
            2 => 1_000_000,
            3 | 4 | 5 => self.trident.random_from_range(1_000_000i64..=1_500_000_000),
            6 => self.trident.random_from_range(1_000_000i64..=50_000_000_000),
            _ => i64::MAX,
        };
        let delta = if self.trident.random_bool() { mag } else { -mag };
        let w = &self.w;
        let ix = OpenOrModifyPositionInstruction::data(OpenOrModifyPositionInstructionData::new(delta))
            .accounts(OpenOrModifyPositionInstructionAccounts::new(owner, w.market, w.oracle_cfg, w.oracle_feed, pos))
            .instruction();
        self.run("open_or_modify_position", ix);
        self.check();
    }

    /// Near-max-leverage trade sized from the user's current collateral, to make liquidations reachable.
    #[flow]
    fn trade_high_leverage(&mut self) {
        let i = self.pick();
        let (owner, _, _, pos, _) = self.u(i);
        let p: Position = self.trident.get_account_with_type(&pos, None).unwrap();
        let frac = self.trident.random_from_range(60u128..=100u128);
        let max_size = (p.collateral as u128 * 3 * 1_000_000 / self.w.index.max(1) as u128 * frac / 100).min(i64::MAX as u128) as i64;
        if max_size <= 0 {
            return;
        }
        let delta = if self.trident.random_bool() { max_size } else { -max_size };
        let w = &self.w;
        let ix = OpenOrModifyPositionInstruction::data(OpenOrModifyPositionInstructionData::new(delta))
            .accounts(OpenOrModifyPositionInstructionAccounts::new(owner, w.market, w.oracle_cfg, w.oracle_feed, pos))
            .instruction();
        self.run("open_or_modify_position", ix);
        self.check();
    }

    #[flow]
    fn close(&mut self) {
        let i = self.pick();
        let (owner, _, _, pos, _) = self.u(i);
        let w = &self.w;
        let ix = ClosePositionInstruction::data(ClosePositionInstructionData::new())
            .accounts(ClosePositionInstructionAccounts::new(owner, w.market, w.oracle_cfg, w.oracle_feed, pos))
            .instruction();
        self.run("close_position", ix);
        self.check();
    }

    #[flow]
    fn liquidate(&mut self) {
        let k = self.pick();
        let v = self.pick();
        let (keeper, ktok, _, _, _) = self.u(k);
        let (_, _, _, pos, _) = self.u(v);
        // Half of the time first push the oracle against the victim's position so liquidation is reachable.
        if self.trident.random_bool() {
            let p: Position = self.trident.get_account_with_type(&pos, None).unwrap();
            if p.size != 0 {
                let bps = self.trident.random_from_range(800i128..=3_500i128);
                let adverse = if p.size > 0 { 10_000 - bps } else { 10_000 + bps };
                let nv = (self.w.index as i128 * adverse / 10_000).max(1_000_000) as u64;
                self.set_oracle(nv, FeedStatus::Active);
            }
        }
        let w = &self.w;
        let ix = LiquidateInstruction::data(LiquidateInstructionData::new())
            .accounts(LiquidateInstructionAccounts::new(keeper, w.market, w.oracle_cfg, w.oracle_feed, pos, ktok, w.vault))
            .instruction();
        self.run("liquidate", ix);
        self.check();
    }

    #[flow]
    fn settle_funding(&mut self) {
        let c = self.pick();
        let v = self.pick();
        let (caller, _, _, _, _) = self.u(c);
        let (_, _, _, pos, _) = self.u(v);
        let w = &self.w;
        let ix = SettleFundingInstruction::data(SettleFundingInstructionData::new())
            .accounts(SettleFundingInstructionAccounts::new(caller, w.market, w.oracle_cfg, w.oracle_feed, pos))
            .instruction();
        self.run("settle_funding", ix);
        self.check();
    }

    #[flow]
    fn lp_deposit(&mut self) {
        let i = self.pick();
        let (_, tok, _, _, _) = self.u(i);
        let bal = token_amount(&mut self.trident, &tok);
        let amt = self.amount(bal.min(300_000_000_000));
        self.lp_deposit_for(i, amt);
        self.check();
    }

    #[flow]
    fn lp_withdraw(&mut self) {
        let i = self.pick();
        let (owner, tok, lptok, _, lpp) = self.u(i);
        let shares_held = token_amount(&mut self.trident, &lptok);
        let shares = self.amount(shares_held);
        let m: Market = self.trident.get_account_with_type(&self.w.market, None).unwrap();
        let supply = mint_supply(&mut self.trident, &self.w.lp_mint);
        let before = token_amount(&mut self.trident, &tok);
        let w = &self.w;
        let ix = LpWithdrawInstruction::data(LpWithdrawInstructionData::new(shares))
            .accounts(LpWithdrawInstructionAccounts::new(
                owner, w.market, w.oracle_cfg, w.oracle_feed, lpp, w.lp_mint, lptok, tok, w.vault,
            ))
            .instruction();
        let ok = self.run("lp_withdraw", ix);
        if ok && supply > 0 {
            let paid = token_amount(&mut self.trident, &tok) - before;
            // never more than the pro-rata share of the pool's assets (rounding must favour the protocol)
            let cap = (shares as u128 * m.lp_assets as u128) / supply as u128;
            assert!(paid as u128 <= cap + 1, "I7 LP withdrew {paid} > pro-rata cap {cap}");
        }
        self.check();
    }

    #[flow]
    fn oracle_update(&mut self) {
        // Move the index (usually <= 4%, sometimes a huge jump), optionally change status / refresh timestamp.
        let now = self.trident.get_sysvar::<solana_sdk::clock::Clock>().unix_timestamp;
        let bps: i64 = match self.trident.random_from_range(0u8..8) {
            0 => self.trident.random_from_range(-2_500i64..=2_500),
            1 => self.trident.random_from_range(-1_200i64..=1_200),
            _ => self.trident.random_from_range(-400i64..=400),
        };
        let new_val = ((self.w.index as i128) * (10_000 + bps as i128) / 10_000).max(1_000_000) as u64;
        let status = match self.trident.random_from_range(0u8..12) {
            0 => FeedStatus::Halted,
            1 => FeedStatus::Stale,
            _ => FeedStatus::Active,
        };
        if self.trident.random_from_range(0u8..4) == 0 {
            self.w.period += 1;
        }
        let (cfg, prog, fid) = (self.w.oracle_cfg, self.w.oracle_prog, self.w.feed_id);
        let (feed_key, fb) = self.trident.find_program_address(&[b"feed", &fid], &prog);
        let feed = FeedState {
            config: cfg,
            feed_id: fid,
            value: new_val,
            period: self.w.period,
            published_ts: now,
            status,
            pending_since: 0,
            bump: fb,
        };
        self.trident.set_account_with_type(&feed_key, &prog, &feed, None);
        self.w.index = new_val;
        self.check();
    }

    #[flow]
    fn time_passes(&mut self) {
        let secs = match self.trident.random_from_range(0u8..4) {
            0 => self.trident.random_from_range(1i64..=60),
            1 => self.trident.random_from_range(60i64..=7_200),
            2 => self.trident.random_from_range(7_200i64..=3 * DAY),
            _ => self.trident.random_from_range(3 * DAY..=40 * DAY),
        };
        self.trident.forward_in_time(secs);
        self.check();
    }

    #[flow]
    fn toggle_pause(&mut self) {
        // rare, and a paused market is usually unpaused again soon so most iterations trade
        let paused = if self.w.paused {
            self.trident.random_from_range(0u8..3) == 0
        } else {
            if self.trident.random_from_range(0u8..12) != 0 {
                return;
            }
            true
        };
        let w = &self.w;
        let ix = SetPausedInstruction::data(SetPausedInstructionData::new(paused))
            .accounts(SetPausedInstructionAccounts::new(w.admin, w.market))
            .instruction();
        if self.run("set_paused", ix) {
            self.w.paused = paused;
        }
        self.check();
    }

    #[end]
    fn end(&mut self) {
        self.check();
        if std::env::var("FUZZ_STATS").is_ok() {
            eprintln!("STATS {:?}", self.w.stats);
        }
    }
}

fn main() {
    FuzzTest::fuzz(10_000_000, 100);
}

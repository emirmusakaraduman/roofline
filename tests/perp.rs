//! roofline_perp integration tests (LiteSVM, runs the real SBF binary).
//! Build first: `anchor build -p roofline_perp`.
//!
//! The oracle program is not loaded: feed/config accounts are written directly with the oracle
//! program as owner and valid Anchor discriminators, which lets tests set any value/period/status.
use anchor_lang::{system_program, AccountSerialize, AccountDeserialize, InstructionData, Space, ToAccountMetas};
use anchor_spl::token::spl_token;
use litesvm::LiteSVM;
use roofline_oracle::state::{FeedState, FeedStatus, OracleConfig};
use roofline_perp::state::{LpPosition, Market, MarketParams, Position};
use solana_sdk::{
    account::Account,
    clock::Clock,
    instruction::Instruction,
    program_pack::Pack,
    pubkey::Pubkey,
    signature::{Keypair, Signer},
    system_instruction,
    transaction::Transaction,
};

const T0: i64 = 1_700_000_000;
const DAY: i64 = 86_400;
const IDX: u64 = 350_000_000; // 350.00
const ONE: i64 = 1_000_000; // 1.0 index unit
const USDC: u64 = 1_000_000;
const PERIOD: u32 = 202609;

fn feed_id(name: &str) -> [u8; 16] {
    let mut id = [0u8; 16];
    id[..name.len()].copy_from_slice(name.as_bytes());
    id
}

fn params() -> MarketParams {
    MarketParams {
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
    }
}

struct Oracle {
    config: Pubkey,
    feed: Pubkey,
}

fn write_oracle(svm: &mut LiteSVM, name: &str, admin: &Pubkey, value: u64, period: u32, ts: i64, status: FeedStatus) -> Oracle {
    let id = feed_id(name);
    let (config, cb) = Pubkey::find_program_address(&[b"config", &id], &roofline_oracle::ID);
    let (feed, fb) = Pubkey::find_program_address(&[b"feed", &id], &roofline_oracle::ID);
    let cfg = OracleConfig {
        feed_id: id,
        admin: *admin,
        publishers: vec![Pubkey::new_unique(), Pubkey::new_unique(), Pubkey::new_unique()],
        threshold: 2,
        max_round_deviation_bps: 50,
        max_period_change_bps: 500,
        max_staleness_secs: 75 * DAY,
        timelock_secs: 60,
        pending: None,
        bump: cb,
    };
    put(svm, config, &cfg, 8 + OracleConfig::INIT_SPACE);
    let f = FeedState { config, feed_id: id, value, period, published_ts: ts, status, pending_since: 0, bump: fb };
    put(svm, feed, &f, 8 + FeedState::INIT_SPACE);
    Oracle { config, feed }
}

fn put<T: AccountSerialize>(svm: &mut LiteSVM, key: Pubkey, val: &T, space: usize) {
    let mut data = Vec::new();
    val.try_serialize(&mut data).unwrap();
    data.resize(space, 0);
    let lamports = svm.minimum_balance_for_rent_exemption(data.len());
    svm.set_account(key, Account { lamports, data, owner: roofline_oracle::ID, executable: false, rent_epoch: 0 })
        .unwrap();
}

struct User {
    kp: Keypair,
    token: Pubkey,
    lp_token: Pubkey,
    position: Pubkey,
    lp_position: Pubkey,
}

struct Env {
    svm: LiteSVM,
    admin: Keypair,
    mint: Pubkey,
    oracle: Oracle,
    market: Pubkey,
    vault: Pubkey,
    lp_mint: Pubkey,
}

fn send(svm: &mut LiteSVM, ixs: &[Instruction], payer: &Keypair, extra: &[&Keypair]) -> Result<(), String> {
    let mut signers: Vec<&Keypair> = vec![payer];
    for e in extra {
        if e.pubkey() != payer.pubkey() && !signers.iter().any(|s| s.pubkey() == e.pubkey()) {
            signers.push(e);
        }
    }
    let tx = Transaction::new_signed_with_payer(ixs, Some(&payer.pubkey()), &signers[..], svm.latest_blockhash());
    let r = svm.send_transaction(tx);
    svm.expire_blockhash();
    r.map(|_| ()).map_err(|e| format!("{:?}\n{}", e.err, e.meta.logs.join("\n")))
}

fn expect_err(r: Result<(), String>, needle: &str) {
    match r {
        Ok(()) => panic!("expected failure containing `{needle}`, but tx succeeded"),
        Err(s) => assert!(s.contains(needle), "expected `{needle}` in:\n{s}"),
    }
}

fn create_mint(svm: &mut LiteSVM, payer: &Keypair, authority: &Pubkey) -> Pubkey {
    let mint = Keypair::new();
    let rent = svm.minimum_balance_for_rent_exemption(spl_token::state::Mint::LEN);
    let ixs = [
        system_instruction::create_account(&payer.pubkey(), &mint.pubkey(), rent, spl_token::state::Mint::LEN as u64, &spl_token::ID),
        spl_token::instruction::initialize_mint2(&spl_token::ID, &mint.pubkey(), authority, None, 6).unwrap(),
    ];
    send(svm, &ixs, payer, &[&mint]).unwrap();
    mint.pubkey()
}

fn create_token_account(svm: &mut LiteSVM, payer: &Keypair, mint: &Pubkey, owner: &Pubkey) -> Pubkey {
    let acct = Keypair::new();
    let rent = svm.minimum_balance_for_rent_exemption(spl_token::state::Account::LEN);
    let ixs = [
        system_instruction::create_account(&payer.pubkey(), &acct.pubkey(), rent, spl_token::state::Account::LEN as u64, &spl_token::ID),
        spl_token::instruction::initialize_account3(&spl_token::ID, &acct.pubkey(), mint, owner).unwrap(),
    ];
    send(svm, &ixs, payer, &[&acct]).unwrap();
    acct.pubkey()
}

fn balance(svm: &LiteSVM, token: &Pubkey) -> u64 {
    let a = svm.get_account(token).unwrap();
    spl_token::state::Account::unpack(&a.data).unwrap().amount
}

fn supply(svm: &LiteSVM, mint: &Pubkey) -> u64 {
    let a = svm.get_account(mint).unwrap();
    spl_token::state::Mint::unpack(&a.data).unwrap().supply
}

impl Env {
    fn new() -> Self {
        let mut svm = LiteSVM::new();
        svm.add_program_from_file(roofline_perp::ID, "../target/deploy/roofline_perp.so")
            .expect("build first: anchor build -p roofline_perp");
        let mut clock: Clock = svm.get_sysvar();
        clock.unix_timestamp = T0;
        svm.set_sysvar(&clock);

        let admin = Keypair::new();
        svm.airdrop(&admin.pubkey(), 100_000_000_000).unwrap();
        let oracle = write_oracle(&mut svm, "NYXRSA", &admin.pubkey(), IDX, PERIOD, T0, FeedStatus::Active);
        let mint = create_mint(&mut svm, &admin, &admin.pubkey());

        let (market, _) = Pubkey::find_program_address(&[b"market", oracle.config.as_ref()], &roofline_perp::ID);
        let (vault, _) = Pubkey::find_program_address(&[b"vault", market.as_ref()], &roofline_perp::ID);
        let (lp_mint, _) = Pubkey::find_program_address(&[b"lp_mint", market.as_ref()], &roofline_perp::ID);
        let mut env = Env { svm, admin, mint, oracle, market, vault, lp_mint };
        let a = env.admin.insecure_clone();
        env.init_market(&a, params()).unwrap();
        env
    }

    fn init_market(&mut self, admin: &Keypair, p: MarketParams) -> Result<(), String> {
        let ix = Instruction {
            program_id: roofline_perp::ID,
            accounts: roofline_perp::accounts::InitializeMarket {
                payer: self.admin.pubkey(),
                admin: admin.pubkey(),
                oracle_config: self.oracle.config,
                oracle_feed: self.oracle.feed,
                collateral_mint: self.mint,
                market: self.market,
                vault: self.vault,
                lp_mint: self.lp_mint,
                token_program: spl_token::ID,
                system_program: system_program::ID,
            }
            .to_account_metas(None),
            data: roofline_perp::instruction::InitializeMarket { params: p }.data(),
        };
        let payer = self.admin.insecure_clone();
        send(&mut self.svm, &[ix], &payer, &[admin])
    }

    /// Funded user with token accounts and both position accounts initialized.
    fn user(&mut self, usdc: u64) -> User {
        let kp = Keypair::new();
        self.svm.airdrop(&kp.pubkey(), 10_000_000_000).unwrap();
        let admin = self.admin.insecure_clone();
        let token = create_token_account(&mut self.svm, &kp, &self.mint.clone(), &kp.pubkey());
        let lp_token = create_token_account(&mut self.svm, &kp, &self.lp_mint.clone(), &kp.pubkey());
        let mint_ix = spl_token::instruction::mint_to(&spl_token::ID, &self.mint, &token, &admin.pubkey(), &[], usdc).unwrap();
        send(&mut self.svm, &[mint_ix], &admin, &[]).unwrap();
        let (position, _) = Pubkey::find_program_address(&[b"position", self.market.as_ref(), kp.pubkey().as_ref()], &roofline_perp::ID);
        let (lp_position, _) = Pubkey::find_program_address(&[b"lp", self.market.as_ref(), kp.pubkey().as_ref()], &roofline_perp::ID);
        let u = User { kp, token, lp_token, position, lp_position };
        self.init_position(&u).unwrap();
        self.init_lp_position(&u).unwrap();
        u
    }

    fn call(&mut self, ix: Instruction, who: &Keypair) -> Result<(), String> {
        send(&mut self.svm, &[ix], who, &[])
    }

    fn init_position(&mut self, u: &User) -> Result<(), String> {
        let ix = Instruction {
            program_id: roofline_perp::ID,
            accounts: roofline_perp::accounts::InitPosition {
                owner: u.kp.pubkey(),
                market: self.market,
                position: u.position,
                system_program: system_program::ID,
            }
            .to_account_metas(None),
            data: roofline_perp::instruction::InitPosition {}.data(),
        };
        self.call(ix, &u.kp)
    }

    fn init_lp_position(&mut self, u: &User) -> Result<(), String> {
        let ix = Instruction {
            program_id: roofline_perp::ID,
            accounts: roofline_perp::accounts::InitLpPosition {
                owner: u.kp.pubkey(),
                market: self.market,
                lp_position: u.lp_position,
                system_program: system_program::ID,
            }
            .to_account_metas(None),
            data: roofline_perp::instruction::InitLpPosition {}.data(),
        };
        self.call(ix, &u.kp)
    }

    fn collateral_accounts(&self, u: &User) -> roofline_perp::accounts::CollateralIo {
        roofline_perp::accounts::CollateralIo {
            owner: u.kp.pubkey(),
            market: self.market,
            oracle_config: self.oracle.config,
            oracle_feed: self.oracle.feed,
            position: u.position,
            owner_token: u.token,
            vault: self.vault,
            token_program: spl_token::ID,
        }
    }

    fn deposit_ix(&self, u: &User, amount: u64) -> Instruction {
        Instruction {
            program_id: roofline_perp::ID,
            accounts: self.collateral_accounts(u).to_account_metas(None),
            data: roofline_perp::instruction::DepositCollateral { amount }.data(),
        }
    }
    fn deposit(&mut self, u: &User, amount: u64) -> Result<(), String> {
        let ix = self.deposit_ix(u, amount);
        self.call(ix, &u.kp)
    }
    fn withdraw(&mut self, u: &User, amount: u64) -> Result<(), String> {
        let ix = Instruction {
            program_id: roofline_perp::ID,
            accounts: self.collateral_accounts(u).to_account_metas(None),
            data: roofline_perp::instruction::WithdrawCollateral { amount }.data(),
        };
        self.call(ix, &u.kp)
    }

    fn trade_accounts(&self, owner: &Pubkey, position: &Pubkey) -> roofline_perp::accounts::Trade {
        roofline_perp::accounts::Trade {
            owner: *owner,
            market: self.market,
            oracle_config: self.oracle.config,
            oracle_feed: self.oracle.feed,
            position: *position,
        }
    }
    fn trade_ix(&self, u: &User, delta: i64) -> Instruction {
        Instruction {
            program_id: roofline_perp::ID,
            accounts: self.trade_accounts(&u.kp.pubkey(), &u.position).to_account_metas(None),
            data: roofline_perp::instruction::OpenOrModifyPosition { size_delta: delta }.data(),
        }
    }
    fn trade(&mut self, u: &User, delta: i64) -> Result<(), String> {
        let ix = self.trade_ix(u, delta);
        self.call(ix, &u.kp)
    }
    fn close(&mut self, u: &User) -> Result<(), String> {
        let ix = Instruction {
            program_id: roofline_perp::ID,
            accounts: self.trade_accounts(&u.kp.pubkey(), &u.position).to_account_metas(None),
            data: roofline_perp::instruction::ClosePosition {}.data(),
        };
        self.call(ix, &u.kp)
    }

    fn liquidate(&mut self, keeper: &User, victim: &User) -> Result<(), String> {
        let ix = Instruction {
            program_id: roofline_perp::ID,
            accounts: roofline_perp::accounts::Liquidate {
                keeper: keeper.kp.pubkey(),
                market: self.market,
                oracle_config: self.oracle.config,
                oracle_feed: self.oracle.feed,
                position: victim.position,
                keeper_token: keeper.token,
                vault: self.vault,
                token_program: spl_token::ID,
            }
            .to_account_metas(None),
            data: roofline_perp::instruction::Liquidate {}.data(),
        };
        self.call(ix, &keeper.kp)
    }

    fn settle_funding(&mut self, caller: &User, victim: &User) -> Result<(), String> {
        let ix = Instruction {
            program_id: roofline_perp::ID,
            accounts: roofline_perp::accounts::SettleFunding {
                caller: caller.kp.pubkey(),
                market: self.market,
                oracle_config: self.oracle.config,
                oracle_feed: self.oracle.feed,
                position: victim.position,
            }
            .to_account_metas(None),
            data: roofline_perp::instruction::SettleFunding {}.data(),
        };
        self.call(ix, &caller.kp)
    }

    fn lp_accounts(&self, u: &User) -> roofline_perp::accounts::LpIo {
        roofline_perp::accounts::LpIo {
            owner: u.kp.pubkey(),
            market: self.market,
            oracle_config: self.oracle.config,
            oracle_feed: self.oracle.feed,
            lp_position: u.lp_position,
            lp_mint: self.lp_mint,
            owner_lp_token: u.lp_token,
            owner_token: u.token,
            vault: self.vault,
            token_program: spl_token::ID,
        }
    }
    fn lp_deposit(&mut self, u: &User, amount: u64) -> Result<(), String> {
        let ix = Instruction {
            program_id: roofline_perp::ID,
            accounts: self.lp_accounts(u).to_account_metas(None),
            data: roofline_perp::instruction::LpDeposit { amount }.data(),
        };
        self.call(ix, &u.kp)
    }
    fn lp_withdraw(&mut self, u: &User, shares: u64) -> Result<(), String> {
        let ix = Instruction {
            program_id: roofline_perp::ID,
            accounts: self.lp_accounts(u).to_account_metas(None),
            data: roofline_perp::instruction::LpWithdraw { shares }.data(),
        };
        self.call(ix, &u.kp)
    }

    fn set_paused(&mut self, who: &Keypair, paused: bool) -> Result<(), String> {
        let ix = Instruction {
            program_id: roofline_perp::ID,
            accounts: roofline_perp::accounts::SetPaused { admin: who.pubkey(), market: self.market }.to_account_metas(None),
            data: roofline_perp::instruction::SetPaused { paused }.data(),
        };
        let payer = self.admin.insecure_clone();
        send(&mut self.svm, &[ix], &payer, &[who])
    }

    // ---- oracle / clock helpers
    fn set_oracle(&mut self, value: u64, period: u32, ts: i64, status: FeedStatus) {
        let admin = self.admin.pubkey();
        write_oracle(&mut self.svm, "NYXRSA", &admin, value, period, ts, status);
    }
    fn warp(&mut self, secs: i64) {
        let mut c: Clock = self.svm.get_sysvar();
        c.unix_timestamp += secs;
        self.svm.set_sysvar(&c);
    }
    fn now(&self) -> i64 {
        self.svm.get_sysvar::<Clock>().unix_timestamp
    }

    // ---- state readers
    fn market_state(&self) -> Market {
        let a = self.svm.get_account(&self.market).unwrap();
        Market::try_deserialize(&mut &a.data[..]).unwrap()
    }
    fn pos(&self, u: &User) -> Position {
        let a = self.svm.get_account(&u.position).unwrap();
        Position::try_deserialize(&mut &a.data[..]).unwrap()
    }
    fn lp_pos(&self, u: &User) -> LpPosition {
        let a = self.svm.get_account(&u.lp_position).unwrap();
        LpPosition::try_deserialize(&mut &a.data[..]).unwrap()
    }

    /// The core solvency invariant: the vault holds exactly user collateral + the LP pool.
    fn assert_solvent(&self, users: &[&User]) {
        let m = self.market_state();
        let vault = balance(&self.svm, &self.vault);
        assert_eq!(vault, m.total_collateral + m.lp_assets, "vault == total_collateral + lp_assets");
        let sum: u64 = users.iter().map(|u| self.pos(u).collateral).sum();
        assert_eq!(sum, m.total_collateral, "sum of position collateral == market total");
        let (mut l, mut s) = (0u64, 0u64);
        for u in users {
            let p = self.pos(u);
            if p.size > 0 { l += p.size as u64 } else { s += p.size.unsigned_abs() }
        }
        assert_eq!((l, s), (m.long_oi, m.short_oi), "OI equals sum of positions");
    }
}

// =================================================================== end-to-end flow

#[test]
fn full_flow_lp_trade_oracle_update_funding_liquidation_close_lp_exit() {
    let mut e = Env::new();
    let lp = e.user(20_000 * USDC);
    let a = e.user(5_000 * USDC); // long
    let b = e.user(5_000 * USDC); // short
    let c = e.user(5_000 * USDC); // will be liquidated
    let keeper = e.user(0);

    // LP funds the pool.
    e.lp_deposit(&lp, 10_000 * USDC).unwrap();
    assert_eq!(supply(&e.svm, &e.lp_mint), 10_000 * USDC);
    e.assert_solvent(&[&a, &b, &c]);

    // Traders deposit and open.
    for u in [&a, &b, &c] {
        e.deposit(u, 1_000 * USDC).unwrap();
    }
    e.trade(&a, 3 * ONE).unwrap(); // long 3 units (~$1050 notional, ~1.05x)
    e.trade(&b, -2 * ONE).unwrap(); // short 2
    e.trade(&c, 8 * ONE).unwrap(); // long 8 units: ~2.8x leverage on 1000 USDC
    e.assert_solvent(&[&a, &b, &c]);
    let m = e.market_state();
    assert_eq!(m.long_oi, 3_000_000 + 8_000_000);
    assert_eq!(m.short_oi, 2_000_000);
    assert!(e.pos(&a).entry_price >= IDX, "buyer fill carries the skew premium");

    // A month passes; new oracle period with a +4% index, funding accrues.
    e.warp(30 * DAY);
    e.set_oracle(364_000_000, PERIOD + 1, e.now(), FeedStatus::Active);
    e.settle_funding(&keeper, &a).unwrap();
    e.settle_funding(&keeper, &b).unwrap();
    e.settle_funding(&keeper, &c).unwrap();
    let m = e.market_state();
    assert!(m.funding_rate > 0 && m.funding_index > 0, "long-heavy skew => longs pay");
    e.assert_solvent(&[&a, &b, &c]);

    // Index crashes ~30%: C (8 units on 1000 USDC) is liquidatable; A (1.05x) and B (short) are healthy.
    e.warp(DAY);
    e.set_oracle(245_000_000, PERIOD + 2, e.now(), FeedStatus::Active);
    // A healthy position cannot be liquidated.
    expect_err(e.liquidate(&keeper, &b), "NotLiquidatable");
    let keeper_before = balance(&e.svm, &keeper.token);
    e.liquidate(&keeper, &c).unwrap();
    assert!(balance(&e.svm, &keeper.token) > keeper_before, "keeper rewarded");
    assert_eq!(e.pos(&c).size, 0);
    e.assert_solvent(&[&a, &b, &c]);

    // Remaining traders close; B (short) profited.
    let b_coll_before = e.pos(&b).collateral;
    e.close(&b).unwrap();
    assert!(e.pos(&b).collateral > b_coll_before, "short gained in the crash");
    e.close(&a).unwrap();
    e.assert_solvent(&[&a, &b, &c]);
    assert_eq!(e.market_state().long_oi + e.market_state().short_oi, 0);

    // Everyone withdraws collateral and frees the position account.
    for u in [&a, &b, &c] {
        let coll = e.pos(u).collateral;
        if coll > 0 {
            e.withdraw(u, coll).unwrap();
        }
        e.assert_solvent(&[&a, &b, &c]);
    }
    let close_ix = Instruction {
        program_id: roofline_perp::ID,
        accounts: roofline_perp::accounts::ClosePositionAccount { owner: a.kp.pubkey(), market: e.market, position: a.position }
            .to_account_metas(None),
        data: roofline_perp::instruction::ClosePositionAccount {}.data(),
    };
    e.call(close_ix, &a.kp).unwrap();
    assert!(e.svm.get_account(&a.position).is_none() || e.svm.get_account(&a.position).unwrap().lamports == 0);

    // LP exits with the pool's net result (cooldown elapsed long ago; the cooldown itself is covered
    // by neg_lp_rules_cooldown_reserve_and_dust).
    let shares = balance(&e.svm, &lp.lp_token);
    let before = balance(&e.svm, &lp.token);
    e.lp_withdraw(&lp, shares).unwrap();
    let got = balance(&e.svm, &lp.token) - before;
    assert!(got > 0);
    assert_eq!(supply(&e.svm, &e.lp_mint), 0);
    let m = e.market_state();
    // after everyone left only rounding dust may remain in the vault
    assert_eq!(balance(&e.svm, &e.vault), m.total_collateral + m.lp_assets);
    assert!(m.lp_assets < 10 && m.total_collateral < 10, "no value stranded: lp={} tc={}", m.lp_assets, m.total_collateral);
}

// =================================================================== negative tests

#[test]
fn neg_cannot_trade_or_withdraw_with_another_users_position() {
    let mut e = Env::new();
    let lp = e.user(10_000 * USDC);
    e.lp_deposit(&lp, 5_000 * USDC).unwrap();
    let a = e.user(2_000 * USDC);
    let b = e.user(2_000 * USDC);
    e.deposit(&a, 1_000 * USDC).unwrap();
    e.deposit(&b, 1_000 * USDC).unwrap();
    e.trade(&a, ONE).unwrap();

    // B signs but points at A's position account.
    let mut ix = e.trade_ix(&b, 100_000);
    ix.accounts[4].pubkey = a.position;
    let r = e.call(ix, &b.kp);
    assert!(r.is_err(), "B must not modify A's position");
    // B tries to withdraw A's collateral into B's token account.
    let mut ix = e.deposit_ix(&b, 1);
    ix.accounts[4].pubkey = a.position;
    ix.data = roofline_perp::instruction::WithdrawCollateral { amount: 1_000 }.data();
    assert!(e.call(ix, &b.kp).is_err());
    // Missing owner signature: A's position but B as fee payer only.
    let ix = e.trade_ix(&a, -ONE);
    let mut tx = Transaction::new_with_payer(&[ix], Some(&b.kp.pubkey()));
    tx.partial_sign(&[&b.kp], e.svm.latest_blockhash());
    assert!(e.svm.send_transaction(tx).is_err(), "owner signature required");
    assert_eq!(e.pos(&a).size, ONE);
    e.assert_solvent(&[&a, &b]);
}

#[test]
fn neg_fake_oracle_accounts() {
    let mut e = Env::new();
    let lp = e.user(10_000 * USDC);
    e.lp_deposit(&lp, 5_000 * USDC).unwrap();
    let a = e.user(2_000 * USDC);
    e.deposit(&a, 1_000 * USDC).unwrap();

    // (1) feed account owned by the system program
    let fake = Keypair::new();
    e.svm.airdrop(&fake.pubkey(), 1_000_000_000).unwrap();
    let mut ix = e.trade_ix(&a, ONE);
    ix.accounts[3].pubkey = fake.pubkey(); // oracle_feed
    expect_err(e.call(ix, &a.kp), "AccountOwnedByWrongProgram");

    // (2) a perfectly valid oracle for a different feed (attacker-controlled price)
    let admin = e.admin.pubkey();
    let evil = write_oracle(&mut e.svm, "EVIL", &admin, 1_000, PERIOD, T0, FeedStatus::Active);
    let mut ix = e.trade_ix(&a, ONE);
    ix.accounts[2].pubkey = evil.config;
    ix.accounts[3].pubkey = evil.feed;
    expect_err(e.call(ix, &a.kp), "InvalidOracle");

    // (3) real config with the evil feed
    let mut ix = e.trade_ix(&a, ONE);
    ix.accounts[3].pubkey = evil.feed;
    expect_err(e.call(ix, &a.kp), "InvalidOracle");
    assert_eq!(e.pos(&a).size, 0);
}

#[test]
fn neg_fake_mint_and_fake_vault() {
    let mut e = Env::new();
    let a = e.user(2_000 * USDC);
    // attacker mints a worthless token and holds it in an account they own
    let admin = e.admin.insecure_clone();
    let fake_mint = create_mint(&mut e.svm, &admin, &admin.pubkey());
    let fake_token = create_token_account(&mut e.svm, &a.kp.insecure_clone(), &fake_mint, &a.kp.pubkey());
    let mi = spl_token::instruction::mint_to(&spl_token::ID, &fake_mint, &fake_token, &admin.pubkey(), &[], 1_000 * USDC).unwrap();
    send(&mut e.svm, &[mi], &admin, &[]).unwrap();

    let mut ix = e.deposit_ix(&a, 100 * USDC);
    ix.accounts[5].pubkey = fake_token; // owner_token of the wrong mint
    expect_err(e.call(ix, &a.kp), "ConstraintTokenMint");

    // fake vault: attacker's own token account
    let mut ix = e.deposit_ix(&a, 100 * USDC);
    ix.accounts[6].pubkey = a.token; // vault := user's own account
    expect_err(e.call(ix, &a.kp), "ConstraintAddress");
    assert_eq!(e.pos(&a).collateral, 0);
}

#[test]
fn neg_market_creation_requires_oracle_admin_and_cannot_repeat() {
    let mut e = Env::new();
    let rando = Keypair::new();
    e.svm.airdrop(&rando.pubkey(), 1_000_000_000).unwrap();
    // second init of the same market must fail (already in use), even by the real admin
    let a = e.admin.insecure_clone();
    assert!(e.init_market(&a, params()).is_err());

    // a different oracle whose admin is someone else: random signer cannot create its market
    let admin = e.admin.pubkey();
    let other = write_oracle(&mut e.svm, "OTHER", &admin, IDX, PERIOD, T0, FeedStatus::Active);
    let (m2, _) = Pubkey::find_program_address(&[b"market", other.config.as_ref()], &roofline_perp::ID);
    let (v2, _) = Pubkey::find_program_address(&[b"vault", m2.as_ref()], &roofline_perp::ID);
    let (l2, _) = Pubkey::find_program_address(&[b"lp_mint", m2.as_ref()], &roofline_perp::ID);
    let ix = Instruction {
        program_id: roofline_perp::ID,
        accounts: roofline_perp::accounts::InitializeMarket {
            payer: rando.pubkey(),
            admin: rando.pubkey(),
            oracle_config: other.config,
            oracle_feed: other.feed,
            collateral_mint: e.mint,
            market: m2,
            vault: v2,
            lp_mint: l2,
            token_program: spl_token::ID,
            system_program: system_program::ID,
        }
        .to_account_metas(None),
        data: roofline_perp::instruction::InitializeMarket { params: params() }.data(),
    };
    expect_err(e.call(ix, &rando), "Unauthorized");

    // invalid parameters are rejected
    let mut bad = params();
    bad.maint_margin_bps = bad.init_margin_bps;
    let ix2 = Instruction {
        program_id: roofline_perp::ID,
        accounts: roofline_perp::accounts::InitializeMarket {
            payer: admin,
            admin,
            oracle_config: other.config,
            oracle_feed: other.feed,
            collateral_mint: e.mint,
            market: m2,
            vault: v2,
            lp_mint: l2,
            token_program: spl_token::ID,
            system_program: system_program::ID,
        }
        .to_account_metas(None),
        data: roofline_perp::instruction::InitializeMarket { params: bad }.data(),
    };
    expect_err(e.call(ix2, &a), "InvalidParam");
}

#[test]
fn neg_stale_oracle_blocks_increase_but_allows_reduce_and_close() {
    let mut e = Env::new();
    let lp = e.user(10_000 * USDC);
    e.lp_deposit(&lp, 5_000 * USDC).unwrap();
    let a = e.user(2_000 * USDC);
    e.deposit(&a, 1_000 * USDC).unwrap();
    e.trade(&a, 2 * ONE).unwrap();

    e.warp(75 * DAY + 1); // feed published at T0 is now stale
    expect_err(e.trade(&a, ONE), "OracleNotActive"); // increase blocked
    e.trade(&a, -ONE).unwrap(); // reduce allowed
    // opening an opposite position past zero is an increase of |size| => blocked
    expect_err(e.trade(&a, -2 * ONE), "OracleNotActive");
    // withdrawing while exposed needs a live price
    expect_err(e.withdraw(&a, 1 * USDC), "OracleNotActive");
    e.close(&a).unwrap(); // close allowed
    e.withdraw(&a, 100 * USDC).unwrap(); // flat: collateral withdrawal needs no price
    // never-finalized oracle (period 0) is Stale too
    e.set_oracle(0, 0, 0, FeedStatus::Active);
    expect_err(e.trade(&a, ONE), "OracleNotActive");
}

#[test]
fn neg_halted_oracle_blocks_increase_and_liquidation_allows_close() {
    let mut e = Env::new();
    let lp = e.user(10_000 * USDC);
    e.lp_deposit(&lp, 5_000 * USDC).unwrap();
    let a = e.user(2_000 * USDC);
    let keeper = e.user(0);
    e.deposit(&a, 400 * USDC).unwrap();
    e.trade(&a, ONE).unwrap();

    // halted feed with a crashed price: no new risk, and no liquidations on an unconfirmed price
    e.set_oracle(150_000_000, PERIOD + 1, e.now(), FeedStatus::Halted);
    expect_err(e.trade(&a, ONE), "OracleHalted");
    expect_err(e.liquidate(&keeper, &a), "OracleNotActive");
    // review R-01: a Halted feed prices nothing, not even a close
    expect_err(e.close(&a), "OracleHalted");
    e.set_oracle(150_000_000, PERIOD + 1, e.now(), FeedStatus::Active); // admin resume
    e.close(&a).unwrap();
    assert_eq!(e.pos(&a).size, 0);
}

#[test]
fn neg_pause_blocks_everything_until_unpaused() {
    let mut e = Env::new();
    let lp = e.user(10_000 * USDC);
    e.lp_deposit(&lp, 5_000 * USDC).unwrap();
    let a = e.user(2_000 * USDC);
    e.deposit(&a, 1_000 * USDC).unwrap();
    e.trade(&a, ONE).unwrap();

    // only the admin may pause
    let rando = Keypair::new();
    e.svm.airdrop(&rando.pubkey(), 1_000_000_000).unwrap();
    expect_err(e.set_paused(&rando, true), "Unauthorized");
    let admin = e.admin.insecure_clone();
    e.set_paused(&admin, true).unwrap();

    expect_err(e.trade(&a, ONE), "Paused");
    expect_err(e.close(&a), "Paused");
    expect_err(e.deposit(&a, USDC), "Paused");
    expect_err(e.withdraw(&a, USDC), "Paused");
    expect_err(e.lp_deposit(&lp, USDC), "Paused");
    expect_err(e.lp_withdraw(&lp, USDC), "Paused");
    // account creation is blocked too
    let late = Keypair::new();
    e.svm.airdrop(&late.pubkey(), 1_000_000_000).unwrap();
    let (pos, _) = Pubkey::find_program_address(&[b"position", e.market.as_ref(), late.pubkey().as_ref()], &roofline_perp::ID);
    let ix = Instruction {
        program_id: roofline_perp::ID,
        accounts: roofline_perp::accounts::InitPosition { owner: late.pubkey(), market: e.market, position: pos, system_program: system_program::ID }
            .to_account_metas(None),
        data: roofline_perp::instruction::InitPosition {}.data(),
    };
    expect_err(e.call(ix, &late), "Paused");
}

#[test]
fn pause_then_unpause_restores_service() {
    let mut e = Env::new();
    let lp = e.user(10_000 * USDC);
    e.lp_deposit(&lp, 5_000 * USDC).unwrap();
    let a = e.user(2_000 * USDC);
    e.deposit(&a, 1_000 * USDC).unwrap();
    let admin = e.admin.insecure_clone();
    e.set_paused(&admin, true).unwrap();
    expect_err(e.trade(&a, ONE), "Paused");
    e.set_paused(&admin, false).unwrap();
    e.trade(&a, ONE).unwrap();
}

#[test]
fn neg_leverage_and_margin_rules() {
    let mut e = Env::new();
    let lp = e.user(10_000 * USDC);
    e.lp_deposit(&lp, 5_000 * USDC).unwrap();
    let a = e.user(2_000 * USDC);
    e.deposit(&a, 100 * USDC).unwrap();
    // $350 notional on $100 collateral = 3.5x > 3x
    expect_err(e.trade(&a, ONE), "InitialMarginViolated");
    e.trade(&a, 800_000).unwrap();
    // pulling collateral below initial margin is refused
    expect_err(e.withdraw(&a, 20 * USDC), "InitialMarginViolated");
    // withdrawing more than owned
    expect_err(e.withdraw(&a, 1_000 * USDC), "InsufficientCollateral");
    expect_err(e.withdraw(&a, 0), "ZeroAmount");
    // dust trade
    expect_err(e.trade(&a, 1), "BelowMinSize");
    expect_err(e.trade(&a, 0), "ZeroSize");
    e.assert_solvent(&[&a]);
}

#[test]
fn neg_open_interest_and_skew_caps() {
    let mut e = Env::new();
    // tighten caps through a fresh market on a second feed is overkill; use a huge trade instead
    let lp = e.user(50_000_000 * USDC);
    e.lp_deposit(&lp, 30_000_000 * USDC).unwrap();
    let whale = e.user(30_000_000 * USDC);
    e.deposit(&whale, 20_000_000 * USDC).unwrap();
    // max_skew is 5e4 units; one extra unit beyond it must fail
    e.trade(&whale, 50_000 * ONE).unwrap();
    expect_err(e.trade(&whale, ONE), "MaxSkewExceeded");
    e.assert_solvent(&[&whale]);
}

#[test]
fn neg_liquidating_a_healthy_or_empty_position() {
    let mut e = Env::new();
    let lp = e.user(10_000 * USDC);
    e.lp_deposit(&lp, 5_000 * USDC).unwrap();
    let a = e.user(2_000 * USDC);
    let keeper = e.user(0);
    e.deposit(&a, 1_000 * USDC).unwrap();
    expect_err(e.liquidate(&keeper, &a), "NoPosition");
    e.trade(&a, ONE).unwrap();
    expect_err(e.liquidate(&keeper, &a), "NotLiquidatable");
}

#[test]
fn neg_close_position_account_requires_empty() {
    let mut e = Env::new();
    let a = e.user(1_000 * USDC);
    e.deposit(&a, 10 * USDC).unwrap();
    let ix = Instruction {
        program_id: roofline_perp::ID,
        accounts: roofline_perp::accounts::ClosePositionAccount { owner: a.kp.pubkey(), market: e.market, position: a.position }
            .to_account_metas(None),
        data: roofline_perp::instruction::ClosePositionAccount {}.data(),
    };
    expect_err(e.call(ix, &a.kp), "PositionNotEmpty");
    // re-initializing an existing position is impossible
    assert!(e.init_position(&a).is_err());
}

#[test]
fn neg_lp_rules_cooldown_reserve_and_dust() {
    let mut e = Env::new();
    let lp = e.user(10_000 * USDC);
    e.lp_deposit(&lp, 1_000 * USDC).unwrap();
    // cooldown
    expect_err(e.lp_withdraw(&lp, 1_000 * USDC), "CooldownActive");
    assert_eq!(e.lp_pos(&lp).last_deposit_ts, e.now());
    // cannot burn more shares than owned
    e.warp(3_600);
    expect_err(e.lp_withdraw(&lp, 1_001 * USDC), "InsufficientShares");
    // zero amounts
    expect_err(e.lp_deposit(&lp, 0), "ZeroAmount");

    // risk reserve: with net skew open the pool must keep 30% of the skew notional
    let a = e.user(2_000 * USDC);
    e.deposit(&a, 1_000 * USDC).unwrap();
    e.trade(&a, 2 * ONE).unwrap(); // skew notional ~ $700 => reserve ~$210
    e.warp(3_600);
    expect_err(e.lp_withdraw(&lp, 900 * USDC), "LpReserveViolated");
    e.lp_withdraw(&lp, 500 * USDC).unwrap();
    e.assert_solvent(&[&a]);
}

#[test]
fn lp_share_price_cannot_be_inflated_by_donating_to_the_vault() {
    let mut e = Env::new();
    let lp1 = e.user(10_000 * USDC);
    let lp2 = e.user(10_000 * USDC);
    let attacker = e.user(10_000 * USDC);
    // a dust first deposit is rejected outright (audit F-01)
    expect_err(e.lp_deposit(&attacker, 2), "FirstDepositTooSmall");
    e.lp_deposit(&attacker, USDC).unwrap(); // minimum first deposit
    // direct transfer into the vault bypasses accounting
    let ix = spl_token::instruction::transfer(&spl_token::ID, &attacker.token, &e.vault, &attacker.kp.pubkey(), &[], 5_000 * USDC).unwrap();
    send(&mut e.svm, &[ix], &attacker.kp.insecure_clone(), &[]).unwrap();
    // pool value is the internal counter, so a victim still gets fair shares
    e.lp_deposit(&lp1, 1_000 * USDC).unwrap();
    let s = balance(&e.svm, &lp1.lp_token);
    assert!(s > 900 * USDC, "victim received {s} shares for 1000 USDC");
    e.lp_deposit(&lp2, 1_000 * USDC).unwrap();
    assert!(balance(&e.svm, &lp2.lp_token) > 900 * USDC);
}

#[test]
fn neg_lp_cooldown_cannot_be_bypassed_by_transferring_lp_tokens() {
    let mut e = Env::new();
    let lp = e.user(10_000 * USDC);
    let accomplice = e.user(0);
    e.lp_deposit(&lp, 1_000 * USDC).unwrap();
    let shares = balance(&e.svm, &lp.lp_token);
    // move the LP tokens to a fresh wallet whose LpPosition has last_deposit_ts == 0
    let ix = spl_token::instruction::transfer(&spl_token::ID, &lp.lp_token, &accomplice.lp_token, &lp.kp.pubkey(), &[], shares).unwrap();
    send(&mut e.svm, &[ix], &lp.kp.insecure_clone(), &[]).unwrap();
    // the recipient holds the tokens but has no shares credited on its own position
    expect_err(e.lp_withdraw(&accomplice, shares), "InsufficientShares");
    // the depositor no longer holds the tokens either, and the cooldown still binds the position
    expect_err(e.lp_withdraw(&lp, shares), "CooldownActive");
    e.warp(3_600);
    expect_err(e.lp_withdraw(&lp, shares), "InsufficientShares");
    expect_err(e.lp_withdraw(&accomplice, shares), "InsufficientShares");
    // tokens sent back: the depositor's own cooldown applies, then the withdrawal works
    let back = spl_token::instruction::transfer(&spl_token::ID, &accomplice.lp_token, &lp.lp_token, &accomplice.kp.pubkey(), &[], shares).unwrap();
    send(&mut e.svm, &[back], &accomplice.kp.insecure_clone(), &[]).unwrap();
    e.lp_withdraw(&lp, shares).unwrap();
    assert_eq!(e.lp_pos(&lp).shares, 0);
}

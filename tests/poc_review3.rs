//! Third-round independent review PoCs (perp + oracle). Helpers copied from poc_perp.rs.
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

const T0: i64 = 1_800_000_000;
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

// ================================================================ PoCs (independent review)
use roofline_oracle::state::Round;

fn oracle_pdas(id: &[u8; 16]) -> (Pubkey, Pubkey) {
    (
        Pubkey::find_program_address(&[b"config", id], &roofline_oracle::ID).0,
        Pubkey::find_program_address(&[b"feed", id], &roofline_oracle::ID).0,
    )
}

/// Replaces the directly-written config with one whose publishers we control, loads the real oracle program.
fn real_oracle(e: &mut Env, pubs: &[Keypair]) {
    e.svm
        .add_program_from_file(roofline_oracle::ID, "../target/deploy/roofline_oracle.so")
        .unwrap();
    let id = feed_id("NYXRSA");
    let (config, cb) = (e.oracle.config, oracle_pdas(&id).0);
    let _ = cb;
    let a = e.svm.get_account(&config).unwrap();
    let mut cfg = OracleConfig::try_deserialize(&mut &a.data[..]).unwrap();
    cfg.publishers = pubs.iter().map(|k| k.pubkey()).collect();
    put(&mut e.svm, config, &cfg, 8 + OracleConfig::INIT_SPACE);
    for p in pubs {
        e.svm.airdrop(&p.pubkey(), 5_000_000_000).unwrap();
    }
}

fn round_pda(period: u32) -> Pubkey {
    Pubkey::find_program_address(&[b"round", &feed_id("NYXRSA"), &period.to_le_bytes()], &roofline_oracle::ID).0
}

fn oracle_open_submit(e: &mut Env, who: &Keypair, period: u32, value: Option<u64>, open: bool) {
    if open {
        let ix = Instruction {
            program_id: roofline_oracle::ID,
            accounts: roofline_oracle::accounts::OpenRound {
                publisher: who.pubkey(),
                config: e.oracle.config,
                feed: e.oracle.feed,
                round: round_pda(period),
                system_program: system_program::ID,
            }
            .to_account_metas(None),
            data: roofline_oracle::instruction::OpenRound { period }.data(),
        };
        e.call(ix, who).unwrap();
    }
    if let Some(value) = value {
        let ix = Instruction {
            program_id: roofline_oracle::ID,
            accounts: roofline_oracle::accounts::Submit {
                publisher: who.pubkey(),
                config: e.oracle.config,
                feed: e.oracle.feed,
                round: round_pda(period),
            }
            .to_account_metas(None),
            data: roofline_oracle::instruction::Submit { period, value }.data(),
        };
        e.call(ix, who).unwrap();
    }
}

fn finalize_ix(e: &Env, caller: &Pubkey, period: u32) -> Instruction {
    Instruction {
        program_id: roofline_oracle::ID,
        accounts: roofline_oracle::accounts::Finalize {
            caller: *caller,
            config: e.oracle.config,
            feed: e.oracle.feed,
            round: round_pda(period),
        }
        .to_account_metas(None),
        data: roofline_oracle::instruction::Finalize { period }.data(),
    }
}


fn collateral_of(e: &Env, u: &User) -> u64 {
    e.pos(u).collateral
}

/// N-01 (High): the R-02 update lock is only (re)armed inside `open_round`, which can run once per period
/// (round PDA is `init`). A single registered publisher pre-opens the round early; the 24h lock expires; when the
/// honest M-th submission lands there is NO lock, and permissionless `finalize` makes [open, finalize, close] atomic again.
#[test]
fn poc_n01_preopened_round_defeats_update_lock() {
    let mut e = Env::new();
    let pubs: Vec<Keypair> = (0..3).map(|_| Keypair::new()).collect();
    real_oracle(&mut e, &pubs);
    let lp = e.user(20_000 * USDC);
    let t = e.user(10_000 * USDC);
    e.lp_deposit(&lp, 10_000 * USDC).unwrap();
    e.deposit(&t, 2_000 * USDC).unwrap();
    e.trade(&t, ONE).unwrap(); // OI != 0

    e.warp(30 * DAY);
    // malicious/early publisher opens the round for the next period well before data exists, never submits
    oracle_open_submit(&mut e, &pubs[0], PERIOD + 1, None, true);
    e.warp(2 * DAY); // lock (24h) expires
    // later, two honest publishers submit +3%; open_round can't be called again (round PDA exists)
    let new_val = IDX * 103 / 100;
    oracle_open_submit(&mut e, &pubs[1], PERIOD + 1, Some(new_val), false);
    oracle_open_submit(&mut e, &pubs[2], PERIOD + 1, Some(new_val), false);

    let before = collateral_of(&e, &t);
    let ixs = [
        e.trade_ix(&t, 5 * ONE),
        finalize_ix(&e, &t.kp.pubkey(), PERIOD + 1),
        e.trade_ix(&t, -5 * ONE),
    ];
    let payer = Keypair::from_bytes(&t.kp.to_bytes()).unwrap();
    expect_err(send(&mut e.svm, &ixs, &payer, &[]), "UpdatePending"); // FIXED: submit re-arms the lock
    assert_eq!(collateral_of(&e, &t), before, "no profit: atomic front-run rejected");
}

/// N-02 (Medium): the lock is "reduce-only", but reducing/closing at the OLD price is exactly the informed trade:
/// a holder who sees the (public) pending value closes at the stale price and avoids the loss; LP bears it.
#[test]
fn poc_n02_informed_exit_during_lock() {
    let mut e = Env::new();
    let pubs: Vec<Keypair> = (0..3).map(|_| Keypair::new()).collect();
    real_oracle(&mut e, &pubs);
    let lp = e.user(20_000 * USDC);
    let t = e.user(10_000 * USDC);
    e.lp_deposit(&lp, 10_000 * USDC).unwrap();
    e.deposit(&t, 2_000 * USDC).unwrap();
    e.trade(&t, 5 * ONE).unwrap(); // long 5

    e.warp(30 * DAY);
    let new_val = IDX * 97 / 100; // -3% coming
    oracle_open_submit(&mut e, &pubs[0], PERIOD + 1, Some(new_val), true);
    oracle_open_submit(&mut e, &pubs[1], PERIOD + 1, Some(new_val), false);
    // lock is active: increasing is refused...
    expect_err(e.trade(&t, ONE), "UpdatePending");
    let lp_before = e.market_state().lp_assets;
    let c0 = collateral_of(&e, &t);
    // ...but the informed holder exits at the stale price
    expect_err(e.close(&t), "UpdatePending"); expect_err(e.withdraw(&t, USDC), "UpdatePending"); // FIXED (N-02)
    let c1 = collateral_of(&e, &t);
    let fin = finalize_ix(&e, &t.kp.pubkey(), PERIOD + 1);
    let payer = Keypair::from_bytes(&t.kp.to_bytes()).unwrap();
    e.call(fin, &payer).unwrap();
    let avoided = 5 * ONE as u64 * (IDX - new_val) / 1_000_000; // atoms the long would have lost by holding
    println!("N-02: collateral {} -> {} on exit; loss avoided ~{} atoms; lp_assets {} -> {}", c0, c1, avoided, lp_before, e.market_state().lp_assets);
    assert_eq!(c1, c0);
    e.close(&t).unwrap(); // after finalize the exit happens at the new price: loss is borne by the holder
    assert!(collateral_of(&e, &t) + 40 * USDC < c0);
    assert!(avoided > 40 * USDC);
}

/// N-03 (Medium): no pool-capacity check when opening. With a 1-USDC pool a trader opens ~1750 USDC notional;
/// the winning side's profit is silently clipped to lp_assets (apply_cash) and the position is closed anyway.
#[test]
fn poc_n03_thin_pool_clips_winner_profit() {
    let mut e = Env::new();
    let lp = e.user(2 * USDC);
    let t = e.user(10_000 * USDC);
    e.lp_deposit(&lp, USDC).unwrap(); // minimum first deposit
    e.deposit(&t, 1_000 * USDC).unwrap();
    expect_err(e.trade(&t, 5 * ONE), "PoolInsufficient"); // FIXED (N-03): pool must back the larger side
    let lp2 = e.user(1_000 * USDC);
    e.lp_deposit(&lp2, 400 * USDC).unwrap();
    e.trade(&t, 5 * ONE).unwrap(); // pool now covers 20% of 1750 (V-03)
    let c0 = collateral_of(&e, &t);
    let up = IDX * 104 / 100;
    e.set_oracle(up, PERIOD, e.now(), FeedStatus::Active);
    e.close(&t).expect("pool can pay");
    let c1 = collateral_of(&e, &t);
    let expected = 5 * ONE as u64 * (up - IDX) / 1_000_000; // ~70 USDC owed
    println!("N-03: expected profit ~{} atoms, got {} atoms", expected, c1 as i64 - c0 as i64);
    assert!(expected > 60 * USDC);
    assert!(c1 + 2 * USDC >= c0 + expected, "winner is paid in full (no silent clip)");
    e.assert_solvent(&[&t]);
}

/// N-04 (Medium): accrued-but-unsettled funding is not in LP valuation and `settle_funding` is permissionless:
/// a fresh LP deposits at the pre-funding price, settles the whole book, and withdraws a share of income earned
/// before they arrived.
#[test]
fn poc_n04_funding_dilution_sandwich() {
    let mut e = Env::new();
    let lp1 = e.user(20_000_000 * USDC);
    let lp2 = e.user(20_000_000 * USDC);
    let t = e.user(10_000_000 * USDC);
    e.lp_deposit(&lp1, 10_000_000 * USDC).unwrap();
    e.deposit(&t, 5_000_000 * USDC).unwrap();
    e.trade(&t, 10_000 * ONE).unwrap(); // 10k units long (3.5M notional), skew 1% of scale
    // keep oracle Active through the wait: refresh feed timestamp
    e.warp(20 * DAY);
    let (v, p, now) = (IDX, PERIOD, e.now());
    e.set_oracle(v, p, now, FeedStatus::Active);
    // lp2 joins at pre-funding value, then anyone settles the long's funding
    e.lp_deposit(&lp2, 10_000_000 * USDC).unwrap();
    let lpa_before = e.market_state().lp_assets;
    e.settle_funding(&lp2, &t).unwrap();
    let lpa_after = e.market_state().lp_assets;
    let gained = lpa_after as i64 - lpa_before as i64;
    println!("N-04: funding realized after lp2 joined = {} atoms; lp2 owns ~50% of pool", gained);
    assert!(gained > 0);
    e.warp(DAY);
    let (v, p, now) = (IDX, PERIOD, e.now());
    e.set_oracle(v, p, now, FeedStatus::Active);
    let shares = {
        let a = e.svm.get_account(&lp2.lp_token).unwrap();
        spl_token::state::Account::unpack(&a.data).unwrap().amount
    };
    let tok_before = balance(&e.svm, &lp2.token);
    e.lp_withdraw(&lp2, shares).unwrap();
    let got = balance(&e.svm, &lp2.token) - tok_before;
    println!("N-04: lp2 deposited 10,000,000 USDC, withdrew {} atoms (profit {})", got, got as i64 - (10_000_000 * USDC) as i64);
    assert!(got <= 10_000_000 * USDC + 10 * USDC, "FIXED (N-04): late LP no longer captures prior funding");
}

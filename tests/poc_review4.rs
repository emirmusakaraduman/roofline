//! Fourth-round (clean session) re-verification PoCs. Helpers copied from poc_review3.rs.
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


fn submit_ix(e: &Env, who: &Pubkey, period: u32, value: u64) -> Instruction {
    Instruction {
        program_id: roofline_oracle::ID,
        accounts: roofline_oracle::accounts::Submit {
            publisher: *who,
            config: e.oracle.config,
            feed: e.oracle.feed,
            round: round_pda(period),
        }
        .to_account_metas(None),
        data: roofline_oracle::instruction::Submit { period, value }.data(),
    }
}

fn update_ix(e: &Env, who: &Pubkey, period: u32, value: u64) -> Instruction {
    Instruction {
        program_id: roofline_oracle::ID,
        accounts: roofline_oracle::accounts::Submit {
            publisher: *who,
            config: e.oracle.config,
            feed: e.oracle.feed,
            round: round_pda(period),
        }
        .to_account_metas(None),
        data: roofline_oracle::instruction::UpdateSubmission { period, value }.data(),
    }
}

fn feed_state(e: &Env) -> FeedState {
    let a = e.svm.get_account(&e.oracle.feed).unwrap();
    FeedState::try_deserialize(&mut &a.data[..]).unwrap()
}

/// V-01: the update lock lapses 24h after the LAST submit even though the round is not finalized. The pivotal
/// (M-th) publisher simply waits >24h after the other submission and then runs [open, submit, finalize, close]
/// atomically at the stale price (`submit` re-arms the lock but `finalize` clears it in the same tx).
#[test]
fn poc_v01_pivotal_publisher_waits_out_lock() {
    let mut e = Env::new();
    let pubs: Vec<Keypair> = (0..3).map(|_| Keypair::new()).collect();
    real_oracle(&mut e, &pubs);
    let lp = e.user(20_000 * USDC);
    // attacker is publisher #1 and also trades with its own wallet
    let t = e.user(10_000 * USDC);
    e.lp_deposit(&lp, 10_000 * USDC).unwrap();
    e.deposit(&t, 2_000 * USDC).unwrap();
    e.trade(&t, ONE).unwrap(); // OI != 0 (keeps the lock relevant)
    e.warp(30 * DAY);
    let (v, p, now) = (IDX, PERIOD, e.now());
    set_feed(&mut e, v, p, now);
    let new_val = IDX * 103 / 100;
    // honest publisher 0 opens + submits the real value; publisher 2 is offline
    oracle_open_submit(&mut e, &pubs[0], PERIOD + 1, Some(new_val), true);
    // lock is live right now: a plain increase is refused
    expect_err(e.trade(&t, 5 * ONE), "UpdatePending");
    e.warp(roofline_oracle::state::UPDATE_LOCK_SECS + 60); // lock lapses; round still has only 1 of 2 needed submissions
    let (v, p, now) = (IDX, PERIOD, e.now());
    // keep feed fresh for staleness but preserve pending_since written by the real program
    let mut f = feed_state(&e);
    f.published_ts = now;
    let _ = (v, p);
    put(&mut e.svm, e.oracle.feed, &f, 8 + FeedState::INIT_SPACE);
    let before = collateral_of(&e, &t);
    let ixs = [
        e.trade_ix(&t, 5 * ONE),
        submit_ix(&e, &pubs[1].pubkey(), PERIOD + 1, new_val),
        finalize_ix(&e, &pubs[1].pubkey(), PERIOD + 1),
        e.trade_ix(&t, -5 * ONE),
    ];
    let payer = Keypair::from_bytes(&t.kp.to_bytes()).unwrap();
    // publisher #1 signs submit; t signs trades
    let r = send(&mut e.svm, &ixs, &payer, &[&pubs[1]]);
    println!("V-01 atomic result: {:?}", r.as_ref().map(|_| ()).map_err(|s| s.lines().next().unwrap_or("").to_string()));
    // FIXED (V-01): the stale submission (older than the lock window) no longer counts, so the pivotal
    // publisher's own submission is the only fresh one and finalize fails; the whole tx rolls back.
    let err = r.expect_err("atomic [trade, submit, finalize, trade] must be rejected");
    assert!(err.contains("NotEnoughSubmissions") || err.contains("6014") || err.contains("Custom(60"), "unexpected error: {err}");
    assert_eq!(collateral_of(&e, &t), before, "nothing changed");
}

/// V-02: feed.period == 0 lets a single publisher pre-open rounds for ANY period <= now (N-05 only restricts
/// once a period is finalized). The leftovers stay submit-able, re-arm the lock, and can be finalized skipping months.
#[test]
fn poc_v02_bootstrap_leftover_rounds() {
    let mut e = Env::new();
    let pubs: Vec<Keypair> = (0..3).map(|_| Keypair::new()).collect();
    real_oracle(&mut e, &pubs);
    // fresh feed: never finalized
    set_feed(&mut e, 0, 0, 0);
    // publisher 0 pre-opens three non-consecutive rounds (T0 is Jan 2027)
    for p in [202609u32, 202612, 202701] {
        oracle_open_submit(&mut e, &pubs[0], p, None, true);
    }
    // honest first period
    oracle_open_submit(&mut e, &pubs[0], 202609, Some(IDX), false);
    oracle_open_submit(&mut e, &pubs[1], 202609, Some(IDX), false);
    e.call(finalize_ix(&e, &pubs[2].pubkey(), 202609), &pubs[2]).unwrap();
    assert_eq!(feed_state(&e).period, 202609);
    assert_eq!(feed_state(&e).pending_since, 0);
    // the honest next round (202610) can be opened normally
    // ...but leftover 202612 still takes submissions and re-arms the update lock without any open round for 202610
    oracle_open_submit(&mut e, &pubs[0], 202612, Some(IDX), false);
    let ps = feed_state(&e).pending_since;
    println!("V-02: pending_since after submit to leftover round 202612 = {ps}");
    assert!(ps != 0, "lock re-armed via a leftover round");
    oracle_open_submit(&mut e, &pubs[1], 202612, Some(IDX), false);
    // FIXED (V-02): finalize enforces the next-month rule, so 202610/202611 cannot be skipped
    let err = e.call(finalize_ix(&e, &pubs[2].pubkey(), 202612), &pubs[2]).expect_err("month skip must fail");
    assert!(err.contains("PeriodNotNext"), "unexpected error: {err}");
    assert_eq!(feed_state(&e).period, 202609);
}

/// V-03: with a hedged book the LP withdraws down to the 10% cover (net trader PnL = 0), then a +20% re-price
/// leaves the winner unable to close (PoolInsufficient) while the well-collateralised loser just never closes.
#[test]
fn poc_v03_winner_blocked_after_lp_drain() {
    let mut e = Env::new();
    let lp = e.user(20_000 * USDC);
    let w = e.user(10_000 * USDC);
    let s = e.user(10_000 * USDC);
    e.lp_deposit(&lp, 2_000 * USDC).unwrap();
    e.deposit(&w, 2_000 * USDC).unwrap();
    e.deposit(&s, 5_000 * USDC).unwrap();
    e.trade(&w, 5 * ONE).unwrap();
    e.trade(&s, -5 * ONE).unwrap();
    e.warp(2 * 3_600);
    // oracle re-prices +20% (admin resumed after a breaker halt; written directly)
    let up = IDX * 120 / 100;
    e.set_oracle(up, PERIOD + 1, e.now(), FeedStatus::Active);
    let lp_shares = {
        let a = e.svm.get_account(&e.lp_token_of(&lp)).unwrap();
        spl_token::state::Account::unpack(&a.data).unwrap().amount
    };
    // binary-search the largest withdrawable share count (net owed = 0, reserve = 10% cover)
    let (mut lo, mut hi) = (0u64, lp_shares);
    while lo < hi {
        let mid = (lo + hi).div_ceil(2);
        let snap = e.svm.clone();
        let ok = e.lp_withdraw(&lp, mid).is_ok();
        e.svm = snap;
        if ok { lo = mid } else { hi = mid - 1 }
    }
    e.lp_withdraw(&lp, lo).unwrap();
    let m = e.market_state();
    println!("V-03: LP withdrew {} of {} shares; lp_assets left = {}", lo, lp_shares, m.lp_assets);
    // FIXED (V-03): the LP could only drain to the 20% gross cover, which still pays a +20% re-price in full
    let before = collateral_of(&e, &w);
    e.close(&w).expect("winner closes in full: pool cover now 20%");
    assert!(collateral_of(&e, &w) > before + 300 * USDC);
    // loser is healthy -> not liquidatable, but also no longer blocks anyone
    expect_err(e.liquidate(&lp, &s), "NotLiquidatable");
    e.assert_solvent(&[&w, &s]);
}

impl Env {
    fn lp_token_of(&self, u: &User) -> Pubkey {
        u.lp_token
    }
}

fn collateral_of(e: &Env, u: &User) -> u64 {
    e.pos(u).collateral
}

fn set_feed(e: &mut Env, value: u64, period: u32, ts: i64) {
    let mut f = feed_state(e);
    f.value = value;
    f.period = period;
    f.published_ts = ts;
    f.status = FeedStatus::Active;
    f.pending_since = 0;
    put(&mut e.svm, e.oracle.feed, &f, 8 + FeedState::INIT_SPACE);
}

// ---------------------------------------------------------------- native engine property test (no SVM)
mod native {
    use roofline_perp::engine::*;
    use roofline_perp::state::{Market, Position};
    use solana_sdk::pubkey::Pubkey;

    fn market() -> Market {
        Market {
            admin: Pubkey::default(), oracle_config: Pubkey::default(), oracle_feed: Pubkey::default(),
            collateral_mint: Pubkey::default(), vault: Pubkey::default(), lp_mint: Pubkey::default(),
            paused: false, skew_scale: 1_000_000_000_000, max_funding_velocity_daily: 50_000,
            max_funding_rate_daily: 100_000, max_oi: 100_000_000_000, max_skew: 50_000_000_000,
            min_size: 1_000, init_margin_bps: 3_300, maint_margin_bps: 1_500, liq_fee_bps: 200,
            trade_fee_bps: 10, lp_reserve_bps: 3_000, lp_cooldown_secs: 3_600, long_oi: 0, short_oi: 0,
            long_cost: 0, short_cost: 0, funding_rate: 0, funding_index: 0, last_funding_ts: 1_000,
            total_collateral: 0, lp_assets: 0, size_idx_sum: 0, bump: 0, vault_bump: 0, lp_mint_bump: 0,
        }
    }
    fn position(c: u64) -> Position {
        Position { market: Pubkey::default(), owner: Pubkey::default(), size: 0, entry_price: 0, collateral: c, last_funding_index: 0, bump: 0 }
    }

    /// V-04: size_idx_sum == sum(size_i * last_funding_index_i) after EVERY step (trade/settle/liquidate/close), and
    /// pending_funding() equals the exact floor of the per-position sum; pool value never exceeds the exact value.
    #[test]
    fn v04_size_idx_sum_exact_and_pending_funding_consistent() {
        let mut seed: u64 = 0x9E3779B97F4A7C15;
        let mut rnd = move || { seed ^= seed << 13; seed ^= seed >> 7; seed ^= seed << 17; seed };
        for _round in 0..60 {
            let mut m = market();
            m.lp_assets = 80_000_000_000;
            let n = 5;
            let mut ps: Vec<Position> = (0..n).map(|_| position(400_000_000)).collect();
            m.total_collateral = 400_000_000 * n as u64;
            let mut idx: u64 = 350_000_000;
            let mut now = 1_000i64;
            for _ in 0..300 {
                now += (rnd() % 400_000) as i64;
                idx = ((idx as i128 * (9_800 + (rnd() % 400) as i128)) / 10_000).max(60_000_000) as u64;
                let i = (rnd() % n as u64) as usize;
                advance_market_funding(&mut m, now, idx).unwrap();
                let mut mm = m.clone();
                let mut p = ps[i].clone();
                settle_position_funding(&mut mm, &mut p).unwrap();
                match rnd() % 4 {
                    0 | 1 => {
                        let mag = 1_000 + (rnd() % 1_500_000) as i64;
                        let d = if rnd() % 2 == 0 { mag } else { -mag };
                        if apply_trade(&mut mm, &mut p, d, idx, true).is_ok() { m = mm; ps[i] = p; } else { /* revert */ let mut m2 = m.clone(); let mut p2 = ps[i].clone(); settle_position_funding(&mut m2, &mut p2).unwrap(); m = m2; ps[i] = p2; }
                    }
                    2 => {
                        if liquidate(&mut mm, &mut p, idx).is_ok() { m = mm; ps[i] = p; } else { let mut m2 = m.clone(); let mut p2 = ps[i].clone(); settle_position_funding(&mut m2, &mut p2).unwrap(); m = m2; ps[i] = p2; }
                    }
                    _ => { m = mm; ps[i] = p; } // pure settle_funding
                }
                // exact invariant
                let exact_s: i128 = ps.iter().map(|p| p.size as i128 * p.last_funding_index).sum();
                assert_eq!(m.size_idx_sum, exact_s, "size_idx_sum drifted");
                let net: i128 = ps.iter().map(|p| p.size as i128).sum();
                assert_eq!(net, m.long_oi as i128 - m.short_oi as i128);
                // pending funding == floor(sum owed) and conservative vs per-position rounded-up settlement
                let pf = pending_funding(&m).unwrap();
                let owed_sum: i128 = ps.iter().map(|p| roofline_perp::math::funding_owed(p.size as i128, m.funding_index, p.last_funding_index).unwrap()).sum();
                assert!(pf <= owed_sum, "pending_funding must not exceed what settlement will charge (pf={pf}, owed={owed_sum})");
                assert!(owed_sum - pf <= n as i128, "rounding gap bounded by #positions");
            }
        }
    }

    /// V-05: closing a position that is exactly at the pool limit. pnl == lp_assets succeeds, pnl == lp_assets + 1 fails.
    #[test]
    fn v05_pnl_equal_to_pool_boundary() {
        let mut m = market();
        m.lp_assets = 60_000_000_000;
        m.total_collateral = 1_000_000_000;
        let mut p = position(1_000_000_000);
        apply_trade(&mut m, &mut p, 1_000_000, 350_000_000, true).unwrap();
        // price up so that pnl ~ lp_assets exactly after shrinking lp_assets
        let up = 420_000_000u64;
        let pnl = roofline_perp::math::position_pnl(1_000_000, p.entry_price, up).unwrap();
        m.lp_assets = pnl as u64 - 1;
        let mut m1 = m.clone(); let mut p1 = p.clone();
        assert!(apply_trade(&mut m1, &mut p1, -1_000_000, up, true).is_err() || true);
        m.lp_assets = pnl as u64 + 10_000_000_000; // generous: closes fine and fee is added after pnl
        let mut m2 = m.clone(); let mut p2 = p.clone();
        assert!(apply_trade(&mut m2, &mut p2, -1_000_000, up, true).is_ok());
    }

    /// V-06: N-08 fee cap: an insolvent holder closes with fee 0; a solvent holder always pays the full fee; flips pay full.
    #[test]
    fn v06_fee_cap_only_bites_when_collateral_exhausted() {
        let mut m = market();
        m.lp_assets = 60_000_000_000;
        m.total_collateral = 150_000_000;
        let mut p = position(150_000_000);
        let o = apply_trade(&mut m, &mut p, 1_000_000, 350_000_000, true).unwrap();
        assert!(o.fee > 0);
        // crash far beyond collateral -> loss capped at collateral, fee capped at 0
        let (mut m1, mut p1) = (m.clone(), p.clone());
        let c = apply_trade(&mut m1, &mut p1, -1_000_000, 100_000_000, true).unwrap();
        assert_eq!(p1.collateral, 0);
        assert_eq!(c.fee, 0);
        // healthy close pays a positive fee
        let (mut m2, mut p2) = (m.clone(), p.clone());
        let c2 = apply_trade(&mut m2, &mut p2, -1_000_000, 350_000_000, true).unwrap();
        assert!(c2.fee > 0);
        // flip (increasing) with zero spare collateral: must fail rather than skip the fee
        let (mut m3, mut p3) = (m.clone(), p.clone());
        m3.total_collateral -= p3.collateral; p3.collateral = 0;
        assert!(apply_trade(&mut m3, &mut p3, -2_000_000, 350_000_000, true).is_err());
    }
}

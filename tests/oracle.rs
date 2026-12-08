//! roofline_oracle integration tests (LiteSVM, runs the real SBF binary).
//! Build first: `anchor build -p roofline_oracle`.
use anchor_lang::{system_program, AccountDeserialize, InstructionData, ToAccountMetas};
use roofline_oracle::state::{FeedState, FeedStatus, OracleConfig, Round};
use roofline_oracle::InitParams;
use solana_sdk::{
    clock::Clock,
    instruction::Instruction,
    pubkey::Pubkey,
    signature::{Keypair, Signer},
    transaction::Transaction,
};

use litesvm::LiteSVM;

const DAY: i64 = 86_400;
const P1: u32 = 202401;
const P2: u32 = 202402;

fn feed_id(name: &str) -> [u8; 16] {
    let mut id = [0u8; 16];
    id[..name.len()].copy_from_slice(name.as_bytes());
    id
}

struct Env {
    svm: LiteSVM,
    admin: Keypair,
    pubs: Vec<Keypair>,
    config: Pubkey,
    feed: Pubkey,
    id: [u8; 16],
}

fn default_params(pubs: &[Keypair]) -> InitParams {
    InitParams {
        publishers: pubs.iter().map(|k| k.pubkey()).collect(),
        threshold: 2,
        max_round_deviation_bps: 50,
        max_period_change_bps: 500,
        max_staleness_secs: 75 * DAY,
        timelock_secs: 60,
    }
}

fn pdas(id: &[u8; 16]) -> (Pubkey, Pubkey) {
    let (c, _) = Pubkey::find_program_address(&[b"config", id], &roofline_oracle::ID);
    let (f, _) = Pubkey::find_program_address(&[b"feed", id], &roofline_oracle::ID);
    (c, f)
}

impl Env {
    fn new() -> Self {
        let mut svm = LiteSVM::new();
        svm.add_program_from_file(roofline_oracle::ID, "../target/deploy/roofline_oracle.so")
            .expect("build the program first: anchor build -p roofline_oracle");
        // Start the clock at a realistic timestamp.
        let mut clock: Clock = svm.get_sysvar();
        clock.unix_timestamp = 1_800_000_000;
        svm.set_sysvar(&clock);

        let admin = Keypair::new();
        svm.airdrop(&admin.pubkey(), 10_000_000_000).unwrap();
        let pubs: Vec<Keypair> = (0..3).map(|_| Keypair::new()).collect();
        for p in &pubs {
            svm.airdrop(&p.pubkey(), 10_000_000_000).unwrap();
        }
        let id = feed_id("NYXRSA");
        let (config, feed) = pdas(&id);
        let mut env = Env { svm, admin, pubs, config, feed, id };
        let params = default_params(&env.pubs);
        env.init_feed(env.id, params).unwrap();
        env
    }

    fn send(&mut self, ix: Instruction, payer: &Keypair, extra: &[&Keypair]) -> Result<(), String> {
        let mut signers: Vec<&Keypair> = vec![payer];
        for e in extra {
            if e.pubkey() != payer.pubkey() {
                signers.push(e);
            }
        }
        let tx = Transaction::new_signed_with_payer(
            &[ix],
            Some(&payer.pubkey()),
            &signers[..],
            self.svm.latest_blockhash(),
        );
        let res = self.svm.send_transaction(tx);
        self.svm.expire_blockhash();
        res.map(|_| ())
            .map_err(|e| format!("{:?}\n{}", e.err, e.meta.logs.join("\n")))
    }

    fn init_feed(&mut self, id: [u8; 16], params: InitParams) -> Result<(), String> {
        let (config, feed) = pdas(&id);
        let ix = Instruction {
            program_id: roofline_oracle::ID,
            accounts: roofline_oracle::accounts::InitializeFeed {
                payer: self.admin.pubkey(),
                admin: self.admin.pubkey(),
                config,
                feed,
                system_program: system_program::ID,
            }
            .to_account_metas(None),
            data: roofline_oracle::instruction::InitializeFeed { feed_id: id, params }.data(),
        };
        let admin = self.admin.insecure_clone();
        self.send(ix, &admin, &[])
    }

    fn round_pda(&self, period: u32) -> Pubkey {
        Pubkey::find_program_address(&[b"round", &self.id, &period.to_le_bytes()], &roofline_oracle::ID).0
    }

    fn open(&mut self, who: &Keypair, period: u32) -> Result<(), String> {
        let ix = Instruction {
            program_id: roofline_oracle::ID,
            accounts: roofline_oracle::accounts::OpenRound {
                publisher: who.pubkey(),
                config: self.config,
                feed: self.feed,
                round: self.round_pda(period),
                system_program: system_program::ID,
            }
            .to_account_metas(None),
            data: roofline_oracle::instruction::OpenRound { period }.data(),
        };
        self.send(ix, who, &[])
    }

    fn submit_ix(&self, who: &Pubkey, period: u32, value: u64) -> Instruction {
        Instruction {
            program_id: roofline_oracle::ID,
            accounts: roofline_oracle::accounts::Submit {
                publisher: *who,
                config: self.config,
                feed: self.feed,
                round: self.round_pda(period),
            }
            .to_account_metas(None),
            data: roofline_oracle::instruction::Submit { period, value }.data(),
        }
    }

    fn submit(&mut self, who: &Keypair, period: u32, value: u64) -> Result<(), String> {
        let ix = self.submit_ix(&who.pubkey(), period, value);
        self.send(ix, who, &[])
    }

    fn finalize(&mut self, period: u32) -> Result<(), String> {
        let caller = Keypair::new();
        self.svm.airdrop(&caller.pubkey(), 1_000_000_000).unwrap();
        let ix = Instruction {
            program_id: roofline_oracle::ID,
            accounts: roofline_oracle::accounts::Finalize {
                caller: caller.pubkey(),
                config: self.config,
                feed: self.feed,
                round: self.round_pda(period),
            }
            .to_account_metas(None),
            data: roofline_oracle::instruction::Finalize { period }.data(),
        };
        self.send(ix, &caller, &[])
    }

    /// open (by pub 0) + submissions from the first `vals.len()` publishers.
    fn fill(&mut self, period: u32, vals: &[u64]) {
        let p0 = self.pubs[0].insecure_clone();
        self.open(&p0, period).unwrap();
        for (i, v) in vals.iter().enumerate() {
            let k = self.pubs[i].insecure_clone();
            self.submit(&k, period, *v).unwrap();
        }
    }

    fn admin_ix(&self, admin: &Pubkey, data: Vec<u8>) -> Instruction {
        Instruction {
            program_id: roofline_oracle::ID,
            accounts: roofline_oracle::accounts::AdminConfig { admin: *admin, config: self.config }
                .to_account_metas(None),
            data,
        }
    }

    fn propose(&mut self, who: &Keypair, pubs: Vec<Pubkey>, thr: u8) -> Result<(), String> {
        let data = roofline_oracle::instruction::ProposeConfigChange {
            new_publishers: pubs,
            new_threshold: thr,
        }
        .data();
        let ix = self.admin_ix(&who.pubkey(), data);
        self.send(ix, who, &[])
    }

    fn execute(&mut self, who: &Keypair) -> Result<(), String> {
        let ix = self.admin_ix(&who.pubkey(), roofline_oracle::instruction::ExecuteConfigChange {}.data());
        self.send(ix, who, &[])
    }

    fn resume(&mut self, who: &Keypair) -> Result<(), String> {
        let ix = Instruction {
            program_id: roofline_oracle::ID,
            accounts: roofline_oracle::accounts::ResumeFeed {
                admin: who.pubkey(),
                config: self.config,
                feed: self.feed,
            }
            .to_account_metas(None),
            data: roofline_oracle::instruction::ResumeFeed {}.data(),
        };
        self.send(ix, who, &[])
    }

    fn warp(&mut self, secs: i64) {
        let mut c: Clock = self.svm.get_sysvar();
        c.unix_timestamp += secs;
        self.svm.set_sysvar(&c);
    }

    fn feed_state(&self) -> FeedState {
        let a = self.svm.get_account(&self.feed).unwrap();
        FeedState::try_deserialize(&mut &a.data[..]).unwrap()
    }
    fn config_state(&self) -> OracleConfig {
        let a = self.svm.get_account(&self.config).unwrap();
        OracleConfig::try_deserialize(&mut &a.data[..]).unwrap()
    }
    fn round_state(&self, period: u32) -> Round {
        let a = self.svm.get_account(&self.round_pda(period)).unwrap();
        Round::try_deserialize(&mut &a.data[..]).unwrap()
    }
    fn now(&self) -> i64 {
        self.svm.get_sysvar::<Clock>().unix_timestamp
    }
}

fn expect_err(r: Result<(), String>, needle: &str) {
    match r {
        Ok(()) => panic!("expected failure containing `{needle}`, but tx succeeded"),
        Err(s) => assert!(s.contains(needle), "expected `{needle}` in:\n{s}"),
    }
}

// ---------------------------------------------------------------- happy paths

#[test]
fn full_round_finalizes_with_median() {
    let mut e = Env::new();
    e.fill(P1, &[312_450_000, 312_400_000, 312_500_000]);
    e.finalize(P1).unwrap();
    let f = e.feed_state();
    assert_eq!(f.value, 312_450_000);
    assert_eq!(f.period, P1);
    assert_eq!(f.status, FeedStatus::Active);
    assert_eq!(f.published_ts, e.now());
    assert!(e.round_state(P1).finalized);
    let cfg = e.config_state();
    let v = f.view(cfg.max_staleness_secs, e.now());
    assert_eq!(v.status, FeedStatus::Active);
    assert_eq!(v.value, 312_450_000);
}

#[test]
fn two_of_three_is_enough() {
    let mut e = Env::new();
    e.fill(P1, &[300_000_000, 300_100_000]);
    e.finalize(P1).unwrap();
    assert_eq!(e.feed_state().value, 300_050_000);
}

#[test]
fn outlier_is_dropped_when_threshold_still_met() {
    let mut e = Env::new();
    // median 300.1; 400 is far outside 50 bps; the two near values remain.
    e.fill(P1, &[300_000_000, 300_100_000, 400_000_000]);
    e.finalize(P1).unwrap();
    assert_eq!(e.feed_state().value, 300_050_000);
}

#[test]
fn feed_reads_stale_before_first_round_and_after_timeout() {
    let mut e = Env::new();
    let cfg = e.config_state();
    assert_eq!(e.feed_state().view(cfg.max_staleness_secs, e.now()).status, FeedStatus::Stale);
    e.fill(P1, &[300_000_000, 300_000_000, 300_000_000]);
    e.finalize(P1).unwrap();
    assert_eq!(e.feed_state().view(cfg.max_staleness_secs, e.now()).status, FeedStatus::Active);
    e.warp(75 * DAY); // exactly at the limit: still fresh
    assert_eq!(e.feed_state().view(cfg.max_staleness_secs, e.now()).status, FeedStatus::Active);
    e.warp(1);
    assert_eq!(e.feed_state().view(cfg.max_staleness_secs, e.now()).status, FeedStatus::Stale);
}

#[test]
fn circuit_breaker_halts_and_only_admin_resumes() {
    let mut e = Env::new();
    e.fill(P1, &[300_000_000, 300_000_000, 300_000_000]);
    e.finalize(P1).unwrap();
    // +10% > 500 bps
    e.fill(P2, &[330_000_000, 330_000_000, 330_000_000]);
    e.finalize(P2).unwrap();
    let f = e.feed_state();
    assert_eq!(f.status, FeedStatus::Halted);
    assert_eq!(f.value, 330_000_000);
    let cfg = e.config_state();
    assert_eq!(f.view(cfg.max_staleness_secs, e.now()).status, FeedStatus::Halted);

    // not the admin
    let rando = e.pubs[0].insecure_clone();
    expect_err(e.resume(&rando), "ConstraintHasOne");
    let admin = e.admin.insecure_clone();
    e.resume(&admin).unwrap();
    assert_eq!(e.feed_state().status, FeedStatus::Active);
    // resuming a non-halted feed fails
    expect_err(e.resume(&admin), "FeedNotHalted");
}

#[test]
fn halt_persists_through_a_calm_round() {
    let mut e = Env::new();
    e.fill(P1, &[300_000_000, 300_000_000, 300_000_000]);
    e.finalize(P1).unwrap();
    e.fill(P2, &[330_000_000, 330_000_000, 330_000_000]);
    e.finalize(P2).unwrap();
    e.fill(202403, &[330_100_000, 330_100_000, 330_100_000]);
    e.finalize(202403).unwrap();
    assert_eq!(e.feed_state().status, FeedStatus::Halted);
}

#[test]
fn five_percent_move_exactly_does_not_halt() {
    let mut e = Env::new();
    e.fill(P1, &[300_000_000, 300_000_000, 300_000_000]);
    e.finalize(P1).unwrap();
    e.fill(P2, &[315_000_000, 315_000_000, 315_000_000]);
    e.finalize(P2).unwrap();
    assert_eq!(e.feed_state().status, FeedStatus::Active);
}

// ---------------------------------------------------------------- negative tests

#[test]
fn neg_non_publisher_cannot_submit() {
    let mut e = Env::new();
    let p0 = e.pubs[0].insecure_clone();
    e.open(&p0, P1).unwrap();
    let stranger = Keypair::new();
    e.svm.airdrop(&stranger.pubkey(), 1_000_000_000).unwrap();
    expect_err(e.submit(&stranger, P1, 300_000_000), "NotPublisher");
}

#[test]
fn neg_non_publisher_cannot_open_round() {
    let mut e = Env::new();
    let stranger = Keypair::new();
    e.svm.airdrop(&stranger.pubkey(), 1_000_000_000).unwrap();
    expect_err(e.open(&stranger, P1), "NotPublisher");
}

#[test]
fn neg_missing_publisher_signature() {
    let mut e = Env::new();
    let p0 = e.pubs[0].insecure_clone();
    e.open(&p0, P1).unwrap();
    // Instruction names pub1 as publisher, but only pub0 (fee payer) signs.
    let victim = e.pubs[1].pubkey();
    let ix = e.submit_ix(&victim, P1, 300_000_000);
    // Build the tx by hand: the client helper refuses to sign without all signers.
    let mut tx = Transaction::new_with_payer(&[ix], Some(&p0.pubkey()));
    tx.partial_sign(&[&p0], e.svm.latest_blockhash());
    let r = e.svm.send_transaction(tx);
    assert!(r.is_err(), "unsigned publisher must be rejected");
    assert_eq!(e.round_state(P1).submitters.len(), 0);
}

#[test]
fn neg_fake_feed_account() {
    let mut e = Env::new();
    let p0 = e.pubs[0].insecure_clone();
    e.open(&p0, P1).unwrap();
    // A system-owned account in place of the feed PDA.
    let fake = Keypair::new();
    e.svm.airdrop(&fake.pubkey(), 1_000_000_000).unwrap();
    let mut ix = e.submit_ix(&p0.pubkey(), P1, 300_000_000);
    ix.accounts[2].pubkey = fake.pubkey(); // feed
    expect_err(e.send(ix, &p0, &[]), "AccountOwnedByWrongProgram");
}

#[test]
fn neg_config_of_another_feed() {
    let mut e = Env::new();
    let p0 = e.pubs[0].insecure_clone();
    e.open(&p0, P1).unwrap();
    // Second, attacker-controlled feed with the attacker as sole publisher.
    let attacker = Keypair::new();
    e.svm.airdrop(&attacker.pubkey(), 1_000_000_000).unwrap();
    let other = feed_id("EVIL");
    let params = InitParams {
        publishers: vec![attacker.pubkey()],
        threshold: 1,
        max_round_deviation_bps: 50,
        max_period_change_bps: 500,
        max_staleness_secs: 75 * DAY,
        timelock_secs: 60,
    };
    e.init_feed(other, params).unwrap();
    let (evil_cfg, _) = pdas(&other);
    // Attacker submits to the real round while presenting their own config as the authority.
    let mut ix = e.submit_ix(&attacker.pubkey(), P1, 1_000_000);
    ix.accounts[1].pubkey = evil_cfg; // config
    let r = e.send(ix, &attacker, &[]);
    assert!(r.is_err(), "foreign config must not authorize a submission");
    assert_eq!(e.round_state(P1).submitters.len(), 0);
}

#[test]
fn neg_duplicate_submission() {
    let mut e = Env::new();
    let p0 = e.pubs[0].insecure_clone();
    e.open(&p0, P1).unwrap();
    e.submit(&p0, P1, 300_000_000).unwrap();
    expect_err(e.submit(&p0, P1, 301_000_000), "AlreadySubmitted");
    assert_eq!(e.round_state(P1).values, vec![300_000_000]);
}

#[test]
fn neg_finalize_below_threshold() {
    let mut e = Env::new();
    e.fill(P1, &[300_000_000]);
    expect_err(e.finalize(P1), "NotEnoughSubmissions");
    assert_eq!(e.feed_state().period, 0);
}

#[test]
fn neg_finalize_without_agreement() {
    let mut e = Env::new();
    e.fill(P1, &[300_000_000, 330_000_000, 360_000_000]);
    expect_err(e.finalize(P1), "NotEnoughAgreement");
    assert_eq!(e.feed_state().period, 0);
}

#[test]
fn neg_double_finalize() {
    let mut e = Env::new();
    e.fill(P1, &[300_000_000, 300_000_000, 300_000_000]);
    e.finalize(P1).unwrap();
    expect_err(e.finalize(P1), "RoundFinalized");
}

#[test]
fn neg_submit_after_finalize() {
    let mut e = Env::new();
    e.fill(P1, &[300_000_000, 300_000_000]);
    e.finalize(P1).unwrap();
    let p2 = e.pubs[2].insecure_clone();
    let r = e.submit(&p2, P1, 300_000_000);
    assert!(r.is_err());
}

#[test]
fn neg_period_not_newer() {
    let mut e = Env::new();
    e.fill(P2, &[300_000_000, 300_000_000, 300_000_000]);
    e.finalize(P2).unwrap();
    let p0 = e.pubs[0].insecure_clone();
    expect_err(e.open(&p0, P1), "PeriodNotNewer");
    expect_err(e.open(&p0, P2), "already in use");
}

#[test]
fn neg_invalid_period_and_value() {
    let mut e = Env::new();
    let p0 = e.pubs[0].insecure_clone();
    expect_err(e.open(&p0, 202413), "InvalidPeriod");
    expect_err(e.open(&p0, 0), "InvalidPeriod");
    e.open(&p0, P1).unwrap();
    expect_err(e.submit(&p0, P1, 0), "InvalidValue");
    expect_err(e.submit(&p0, P1, u64::MAX), "InvalidValue");
}

#[test]
fn neg_reinitialize_feed() {
    let mut e = Env::new();
    let params = default_params(&e.pubs);
    // second init of the same feed id must fail and must not change state
    let before = e.config_state().admin;
    let r = e.init_feed(e.id, params);
    assert!(r.is_err());
    assert_eq!(e.config_state().admin, before);
}

#[test]
fn neg_bad_init_params() {
    let mut e = Env::new();
    let mut p = default_params(&e.pubs);
    p.threshold = 1; // not a majority of 3
    expect_err(e.init_feed(feed_id("A"), p), "InvalidThreshold");
    let mut p = default_params(&e.pubs);
    p.timelock_secs = 10;
    expect_err(e.init_feed(feed_id("B"), p), "InvalidParam");
    let mut p = default_params(&e.pubs);
    p.publishers.push(p.publishers[0]);
    expect_err(e.init_feed(feed_id("C"), p), "InvalidPublisherSet");
}

// ---------------------------------------------------------------- config timelock

#[test]
fn timelock_blocks_early_execution_then_applies() {
    let mut e = Env::new();
    let admin = e.admin.insecure_clone();
    let newbie = Keypair::new();
    let new_set = vec![e.pubs[0].pubkey(), e.pubs[1].pubkey(), newbie.pubkey()];
    e.propose(&admin, new_set.clone(), 2).unwrap();
    expect_err(e.execute(&admin), "TimelockNotElapsed");
    e.warp(59);
    expect_err(e.execute(&admin), "TimelockNotElapsed");
    e.warp(1);
    e.execute(&admin).unwrap();
    let cfg = e.config_state();
    assert_eq!(cfg.publishers, new_set);
    assert!(cfg.pending.is_none());
    // old publisher 2 is out
    let p0 = e.pubs[0].insecure_clone();
    e.open(&p0, P1).unwrap();
    let removed = e.pubs[2].insecure_clone();
    expect_err(e.submit(&removed, P1, 300_000_000), "NotPublisher");
}

#[test]
fn neg_non_admin_cannot_propose_or_execute() {
    let mut e = Env::new();
    let rando = e.pubs[0].insecure_clone();
    let keys: Vec<Pubkey> = e.pubs.iter().map(|k| k.pubkey()).collect();
    expect_err(e.propose(&rando, keys, 2), "ConstraintHasOne");
    expect_err(e.execute(&rando), "ConstraintHasOne");
}

#[test]
fn neg_second_proposal_while_pending_and_execute_without_proposal() {
    let mut e = Env::new();
    let admin = e.admin.insecure_clone();
    expect_err(e.execute(&admin), "NoPendingChange");
    let keys: Vec<Pubkey> = e.pubs.iter().map(|k| k.pubkey()).collect();
    e.propose(&admin, keys.clone(), 3).unwrap();
    expect_err(e.propose(&admin, keys, 2), "ChangeAlreadyPending");
}

#[test]
fn neg_proposal_with_invalid_threshold() {
    let mut e = Env::new();
    let admin = e.admin.insecure_clone();
    let keys: Vec<Pubkey> = e.pubs.iter().map(|k| k.pubkey()).collect();
    expect_err(e.propose(&admin, keys.clone(), 1), "InvalidThreshold");
    expect_err(e.propose(&admin, keys, 4), "InvalidThreshold");
    assert!(e.config_state().pending.is_none());
}

#[test]
fn removed_publishers_pending_submission_does_not_count() {
    let mut e = Env::new();
    e.fill(P1, &[300_000_000, 300_000_000, 300_000_000]);
    // remove pubs[1] and pubs[2]; add a fresh one -> set {pub0, new}, threshold 2
    let admin = e.admin.insecure_clone();
    let newbie = Keypair::new();
    e.propose(&admin, vec![e.pubs[0].pubkey(), newbie.pubkey()], 2).unwrap();
    e.warp(60);
    e.execute(&admin).unwrap();
    // only pub0's submission still counts -> below threshold
    expect_err(e.finalize(P1), "NotEnoughSubmissions");
}

// ---------------------------------------------------------------- update lock (review R-02)

#[test]
fn open_round_sets_pending_and_finalize_clears_it() {
    let mut e = Env::new();
    let cfg = e.config_state();
    assert!(!e.feed_state().view(cfg.max_staleness_secs, e.now()).update_pending);
    let p0 = e.pubs[0].insecure_clone();
    e.open(&p0, P1).unwrap();
    let t0 = e.now();
    assert_eq!(e.feed_state().pending_since, t0);
    assert!(e.feed_state().view(cfg.max_staleness_secs, e.now()).update_pending);
    // lock expires by itself after UPDATE_LOCK_SECS without a finalize
    e.warp(roofline_oracle::state::UPDATE_LOCK_SECS);
    assert!(!e.feed_state().view(cfg.max_staleness_secs, e.now()).update_pending);
    e.warp(-roofline_oracle::state::UPDATE_LOCK_SECS + 10);
    e.submit(&p0, P1, 300_000_000).unwrap();
    let p1 = e.pubs[1].insecure_clone();
    e.submit(&p1, P1, 300_000_000).unwrap();
    e.finalize(P1).unwrap();
    assert_eq!(e.feed_state().pending_since, 0);
    assert!(!e.feed_state().view(cfg.max_staleness_secs, e.now()).update_pending);
}

// ------------------------------------------------- N-05 / N-06 (third review)

impl Env {
    fn update(&mut self, who: &Keypair, period: u32, value: u64) -> Result<(), String> {
        let ix = Instruction {
            program_id: roofline_oracle::ID,
            accounts: roofline_oracle::accounts::Submit {
                publisher: who.pubkey(),
                config: self.config,
                feed: self.feed,
                round: self.round_pda(period),
            }
            .to_account_metas(None),
            data: roofline_oracle::instruction::UpdateSubmission { period, value }.data(),
        };
        self.send(ix, who, &[])
    }
}

#[test]
fn n06_publisher_can_correct_submission_before_finalize() {
    let mut e = Env::new();
    e.fill(P1, &[300_000_000, 330_000_000, 360_000_000]);
    expect_err(e.finalize(P1), "NotEnoughAgreement");
    let p1 = e.pubs[1].insecure_clone();
    let p2 = e.pubs[2].insecure_clone();
    e.update(&p1, P1, 300_100_000).unwrap();
    e.update(&p2, P1, 300_200_000).unwrap();
    e.finalize(P1).unwrap();
    assert_eq!(e.feed_state().value, 300_100_000);
}

#[test]
fn n06_update_does_not_rearm_the_lock() {
    let mut e = Env::new();
    e.fill(P1, &[300_000_000, 300_000_000]);
    let before = e.feed_state().pending_since;
    e.warp(100);
    let p0 = e.pubs[0].insecure_clone();
    e.update(&p0, P1, 300_000_001).unwrap();
    assert_eq!(e.feed_state().pending_since, before);
}

#[test]
fn n06_neg_update_after_finalize_or_without_submission() {
    let mut e = Env::new();
    e.fill(P1, &[300_000_000, 300_000_000]);
    let p2 = e.pubs[2].insecure_clone();
    expect_err(e.update(&p2, P1, 300_000_000), "NoSubmission");
    e.finalize(P1).unwrap();
    let p0 = e.pubs[0].insecure_clone();
    expect_err(e.update(&p0, P1, 301_000_000), "RoundFinalized");
}

#[test]
fn n06_neg_outsider_cannot_update() {
    let mut e = Env::new();
    e.fill(P1, &[300_000_000, 300_000_000]);
    let outsider = Keypair::new();
    e.svm.airdrop(&outsider.pubkey(), 1_000_000_000).unwrap();
    expect_err(e.update(&outsider, P1, 1), "NotPublisher");
}

#[test]
fn n05_only_the_next_month_can_be_opened() {
    let mut e = Env::new();
    e.fill(P1, &[300_000_000, 300_000_000, 300_000_000]);
    e.finalize(P1).unwrap();
    let p0 = e.pubs[0].insecure_clone();
    // skipping a month (202403 after 202401) is rejected: no chaining locks across periods
    expect_err(e.open(&p0, 202403), "PeriodNotNext");
    e.open(&p0, P2).unwrap();
}

// ------------------------------------------------- V-01 / V-02 (fourth review)

#[test]
fn v01_stale_submissions_do_not_count_until_refreshed() {
    let mut e = Env::new();
    e.fill(P1, &[300_000_000, 300_000_000]);
    e.warp(roofline_oracle::state::UPDATE_LOCK_SECS + 1);
    // both submissions are older than the lock window: finalize must fail
    expect_err(e.finalize(P1), "NotEnoughSubmissions");
    // refreshing one is not enough, refreshing both is
    let (p0, p1) = (e.pubs[0].insecure_clone(), e.pubs[1].insecure_clone());
    e.update(&p0, P1, 300_000_000).unwrap();
    expect_err(e.finalize(P1), "NotEnoughSubmissions");
    e.update(&p1, P1, 300_000_000).unwrap();
    e.finalize(P1).unwrap();
}

#[test]
fn v01_fresh_submissions_inside_window_still_finalize() {
    let mut e = Env::new();
    e.fill(P1, &[300_000_000, 300_000_000]);
    e.warp(roofline_oracle::state::UPDATE_LOCK_SECS - 10);
    e.finalize(P1).unwrap();
}

#[test]
fn v02_finalize_cannot_skip_a_month() {
    let mut e = Env::new();
    e.fill(P1, &[300_000_000, 300_000_000, 300_000_000]);
    e.finalize(P1).unwrap();
    // bootstrap loophole check: a round for 202403 cannot be opened (N-05) and finalize also enforces it
    let p0 = e.pubs[0].insecure_clone();
    expect_err(e.open(&p0, 202403), "PeriodNotNext");
    e.fill(P2, &[301_000_000, 301_000_000, 301_000_000]);
    e.finalize(P2).unwrap();
}

// ------------------------------------------------- V-04 skip_period (fourth review)

impl Env {
    fn skip(&mut self, who: &Keypair, skip_to: u32) -> Result<(), String> {
        let ix = Instruction {
            program_id: roofline_oracle::ID,
            accounts: roofline_oracle::accounts::ResumeFeed {
                admin: who.pubkey(),
                config: self.config,
                feed: self.feed,
            }
            .to_account_metas(None),
            data: roofline_oracle::instruction::SkipPeriod { skip_to }.data(),
        };
        self.send(ix, who, &[])
    }
}

#[test]
fn v04_admin_can_skip_a_stuck_stale_feed() {
    let mut e = Env::new();
    e.fill(P1, &[300_000_000, 300_000_000, 300_000_000]);
    e.finalize(P1).unwrap();
    let admin = e.admin.insecure_clone();
    // fresh feed: not allowed
    expect_err(e.skip(&admin, 202612), "FeedNotStale");
    e.warp(75 * DAY + 1);
    // wrong caller, too-low target, future target
    let p0 = e.pubs[0].insecure_clone();
    expect_err(e.skip(&p0, 202612), "ConstraintHasOne");
    expect_err(e.skip(&admin, P1), "InvalidSkip");
    expect_err(e.skip(&admin, 209912), "PeriodInFuture");
    e.skip(&admin, 202612).unwrap();
    assert_eq!(e.feed_state().period, 202612);
    assert_eq!(e.feed_state().pending_since, 0);
    // old periods are dead, the month after the target is next
    expect_err(e.open(&p0, 202611), "PeriodNotNewer");
    e.open(&p0, 202701).unwrap();
    e.submit(&p0, 202701, 300_500_000).unwrap();
    let (p1, p2) = (e.pubs[1].insecure_clone(), e.pubs[2].insecure_clone());
    e.submit(&p1, 202701, 300_500_000).unwrap();
    e.submit(&p2, 202701, 300_500_000).unwrap();
    e.finalize(202701).unwrap();
    assert_eq!(e.feed_state().period, 202701);
}

#[test]
fn param_change_is_timelocked_and_validated() {
    let mut e = Env::new();
    let admin = e.admin.insecure_clone();
    let rando = e.pubs[0].insecure_clone();
    let mk = |e: &Env, who: &Pubkey, dev: u16, chg: u16, stale: i64| {
        e.admin_ix(
            who,
            roofline_oracle::instruction::ProposeParamChange {
                max_round_deviation_bps: dev,
                max_period_change_bps: chg,
                max_staleness_secs: stale,
            }
            .data(),
        )
    };
    let ix = mk(&e, &rando.pubkey(), 100, 800, 60 * DAY);
    expect_err(e.send(ix, &rando, &[]), "ConstraintHasOne");
    let ix = mk(&e, &admin.pubkey(), 10_001, 800, 60 * DAY);
    expect_err(e.send(ix, &admin, &[]), "InvalidParam");
    let ix = mk(&e, &admin.pubkey(), 100, 800, 0);
    expect_err(e.send(ix, &admin, &[]), "InvalidParam");

    let before = e.config_state();
    let ix = mk(&e, &admin.pubkey(), 100, 800, 60 * DAY);
    e.send(ix, &admin, &[]).unwrap();
    expect_err(e.execute(&admin), "TimelockNotElapsed");
    assert_eq!(e.config_state().max_period_change_bps, before.max_period_change_bps);
    e.warp(60);
    e.execute(&admin).unwrap();
    let after = e.config_state();
    assert_eq!(
        (after.max_round_deviation_bps, after.max_period_change_bps, after.max_staleness_secs),
        (100, 800, 60 * DAY)
    );
    assert_eq!(after.publishers, before.publishers);
    assert_eq!(after.threshold, before.threshold);
    assert!(after.pending.is_none());
}

#[test]
fn close_round_requires_finalized_and_registered_publisher() {
    let mut e = Env::new();
    let close = |e: &Env, who: &Pubkey, period: u32| Instruction {
        program_id: roofline_oracle::ID,
        accounts: roofline_oracle::accounts::CloseRound {
            publisher: *who,
            config: e.config,
            round: e.round_pda(period),
        }
        .to_account_metas(None),
        data: roofline_oracle::instruction::CloseRound { _period: period }.data(),
    };
    e.fill(P1, &[300_000_000, 300_000_000]);
    let p0 = e.pubs[0].insecure_clone();
    let ix = close(&e, &p0.pubkey(), P1);
    expect_err(e.send(ix, &p0, &[]), "RoundNotFinalized");
    e.finalize(P1).unwrap();
    let outsider = Keypair::new();
    e.svm.airdrop(&outsider.pubkey(), 1_000_000_000).unwrap();
    let ix = close(&e, &outsider.pubkey(), P1);
    expect_err(e.send(ix, &outsider, &[]), "NotPublisher");
    let ix = close(&e, &p0.pubkey(), P1);
    e.send(ix, &p0, &[]).unwrap();
    assert!(e.svm.get_account(&e.round_pda(P1)).map_or(true, |a| a.lamports == 0));
    // a closed period can never be reopened
    expect_err(e.open(&p0, P1), "PeriodNotNewer");
}

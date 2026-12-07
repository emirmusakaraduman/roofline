//! PoC tests from independent review (oracle).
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

// ================================================================ PoCs / regressions (independent review)

/// RV-O1 (fixed by R-03): periods are bounded by the calendar month (clock = Jan 2027), so once the feed is
/// current, no further finalize is possible in the same month and the breaker cannot be walked.
#[test]
fn poc_breaker_walk_limited_by_calendar() {
    let mut e = Env::new();
    let p0 = e.pubs[0].insecure_clone();
    e.fill(202701, &[300_000_000, 300_000_000]);
    e.finalize(202701).unwrap();
    expect_err(e.open(&p0, 202702), "PeriodInFuture");
    expect_err(e.open(&p0, 202801), "PeriodInFuture");
}

/// RV-O2 (fixed by R-03): a far-future period can no longer be opened or finalized, so the feed cannot be bricked.
#[test]
fn poc_future_period_rejected() {
    let mut e = Env::new();
    let p0 = e.pubs[0].insecure_clone();
    expect_err(e.open(&p0, 220012), "PeriodInFuture");
    e.fill(202612, &[300_000_000, 300_000_000]);
    e.finalize(202612).unwrap();
    assert_eq!(e.feed_state().period, 202612);
}

import { AnchorProvider, BN, Program, Wallet, Idl } from "@coral-xyz/anchor";
import { Connection, Keypair, PublicKey, SystemProgram } from "@solana/web3.js";
import idl from "./idl/roofline_oracle.json";
import { feedIdBytes } from "./env";
import { assertSubmittable } from "./fixed";

export const ORACLE_PROGRAM_ID = new PublicKey((idl as { address: string }).address);

export function pdas(feedName: string) {
  const id = Buffer.from(feedIdBytes(feedName));
  const [config] = PublicKey.findProgramAddressSync([Buffer.from("config"), id], ORACLE_PROGRAM_ID);
  const [feed] = PublicKey.findProgramAddressSync([Buffer.from("feed"), id], ORACLE_PROGRAM_ID);
  const round = (period: number) => {
    const p = Buffer.alloc(4);
    p.writeUInt32LE(period);
    return PublicKey.findProgramAddressSync([Buffer.from("round"), id, p], ORACLE_PROGRAM_ID)[0];
  };
  return { id, config, feed, round };
}

export function makeProgram(connection: Connection, signer: Keypair) {
  const provider = new AnchorProvider(connection, new Wallet(signer), { commitment: "confirmed" });
  // eslint-disable-next-line @typescript-eslint/no-explicit-any
  return new Program(idl as Idl, provider) as Program<Idl> & { account: any; methods: any };
}

export function nextPeriod(p: number): number {
  return p % 100 === 12 ? (Math.floor(p / 100) + 1) * 100 + 1 : p + 1;
}

export type PublishResult =
  | { kind: "already-finalized"; onchainPeriod: number }
  | { kind: "submitted"; period: number; finalized: boolean; submissions: number; threshold: number }
  | { kind: "already-submitted"; period: number; finalized: boolean; submissions: number; threshold: number };

/**
 * Mirrors programs/roofline_oracle `UPDATE_LOCK_SECS` (7 days, a program constant, not on-chain config):
 * submissions older than that are ignored by finalize, so refresh them 2 days earlier. Update both together.
 */
export const REFRESH_AFTER_SECS = 5 * 86_400;

export class OracleClient {
  readonly program: ReturnType<typeof makeProgram>;
  readonly keys: ReturnType<typeof pdas>;
  constructor(connection: Connection, readonly signer: Keypair, readonly feedName: string) {
    this.program = makeProgram(connection, signer);
    this.keys = pdas(feedName);
  }

  async publish(period: number, value: bigint): Promise<PublishResult> {
    assertSubmittable(value);
    const { config, feed, round } = this.keys;
    const cfg = await this.program.account.oracleConfig.fetch(config);
    const feedState = await this.program.account.feedState.fetch(feed);
    if (period <= feedState.period) {
      return { kind: "already-finalized", onchainPeriod: feedState.period };
    }
    // N-05: the program only opens the month right after the last finalized period.
    if (feedState.period !== 0 && nextPeriod(feedState.period) !== period) {
      throw new Error(
        `chain is at ${feedState.period}; period ${period} is not the next month (${nextPeriod(feedState.period)}). Backfill months in order.`,
      );
    }
    const roundPda = round(period);
    const me = this.signer.publicKey;

    let r = await this.program.account.round.fetchNullable(roundPda);
    if (!r) {
      await this.program.methods
        .openRound(period)
        .accounts({ publisher: me, config, feed, round: roundPda, systemProgram: SystemProgram.programId })
        .rpc();
      r = await this.program.account.round.fetch(roundPda);
    }

    const myIdx = (r.submitters as PublicKey[]).findIndex((k) => k.equals(me));
    const mine = myIdx >= 0;
    // V-01: finalize ignores submissions older than the lock window (7 days); refresh mine well before that.
    const STALE_AFTER_SECS = REFRESH_AFTER_SECS;
    const ageSecs = mine ? Math.floor(Date.now() / 1000) - ((r.times as BN[])[myIdx]?.toNumber() ?? 0) : 0;
    if (mine && !(r.finalized as boolean) && ((r.values as BN[])[myIdx].toString() !== value.toString() || ageSecs > STALE_AFTER_SECS)) {
      // N-06: correct (or refresh) my earlier submission (does not re-arm the lock).
      await this.program.methods
        .updateSubmission(period, new BN(value.toString()))
        .accounts({ publisher: me, config, feed, round: roundPda })
        .rpc();
      r = await this.program.account.round.fetch(roundPda);
    }
    if (!mine) {
      await this.program.methods
        .submit(period, new BN(value.toString()))
        .accounts({ publisher: me, config, feed, round: roundPda })
        .rpc();
      r = await this.program.account.round.fetch(roundPda);
    }

    let finalized = r.finalized as boolean;
    const submissions = (r.submitters as PublicKey[]).length;
    if (!finalized && submissions >= cfg.threshold) {
      try {
        await this.program.methods
          .finalize(period)
          .accounts({ caller: me, config, feed, round: roundPda })
          .rpc();
        finalized = true;
      } catch (e) {
        // Another publisher may have finalized first, or values disagree; both are non-fatal.
        const after = await this.program.account.round.fetch(roundPda);
        finalized = after.finalized as boolean;
        if (!finalized) console.warn(`finalize not possible yet: ${(e as Error).message.split("\n")[0]}`);
      }
    }
    const base = { period, finalized, submissions, threshold: cfg.threshold as number };
    return mine ? { kind: "already-submitted", ...base } : { kind: "submitted", ...base };
  }
}

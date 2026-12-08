import { AnchorProvider, Idl, Program, Wallet } from "@coral-xyz/anchor";
import { Connection, Keypair, PublicKey, Transaction } from "@solana/web3.js";
import {
  AccountLayout,
  createAssociatedTokenAccountIdempotentInstruction,
  getAssociatedTokenAddressSync,
  TOKEN_PROGRAM_ID,
} from "@solana/spl-token";
import perpIdl from "../../app/src/idl/roofline_perp.json";
import oracleIdl from "../../app/src/idl/roofline_oracle.json";
import { PositionView, worthChecking } from "./health";

/* eslint-disable @typescript-eslint/no-explicit-any */

export interface KeeperConfig {
  perpProgram: PublicKey;
  oracleProgram: PublicKey;
  market: PublicKey;
  /** Simulate positions whose equity <= maintenance * factor (default 2). Large value = simulate everything. */
  checkFactor: bigint;
  /** Never send; only report what would be liquidated. */
  dryRun: boolean;
}

export type Outcome =
  | { kind: "liquidated"; owner: string; signature: string; reward: bigint }
  | { kind: "not-liquidatable"; owner: string }
  | { kind: "skipped"; owner: string; reason: string }
  | { kind: "failed"; owner: string; error: string }
  | { kind: "would-liquidate"; owner: string };

export interface ScanReport {
  scanned: number; // open positions found
  checked: number; // positions simulated
  outcomes: Outcome[];
  oracle: { status: string; index: bigint } | null;
}

/** Anchor custom error names the keeper treats as "nothing to do right now" rather than a failure. */
const BENIGN = ["NotLiquidatable", "OracleNotActive", "UpdatePending", "Paused", "NoPosition", "OracleHalted"];

export function classifyError(logsOrMsg: string): { benign: boolean; name: string } {
  for (const n of BENIGN) if (logsOrMsg.includes(n)) return { benign: true, name: n };
  return { benign: false, name: logsOrMsg.slice(0, 160) };
}

const asBig = (x: any): bigint => BigInt(x.toString());

export class Keeper {
  readonly perp: Program;
  readonly oracle: Program;
  readonly keeperToken: PublicKey;
  private mint: PublicKey | null = null;

  constructor(
    private readonly conn: Connection,
    private readonly signer: Keypair,
    private readonly cfg: KeeperConfig,
  ) {
    const provider = new AnchorProvider(conn, new Wallet(signer), { commitment: "confirmed" });
    this.perp = new Program({ ...(perpIdl as any), address: cfg.perpProgram.toBase58() } as Idl, provider);
    this.oracle = new Program({ ...(oracleIdl as any), address: cfg.oracleProgram.toBase58() } as Idl, provider);
    this.keeperToken = PublicKey.default; // set in init()
  }

  async init(): Promise<void> {
    const m = await (this.perp.account as any).market.fetch(this.cfg.market);
    this.mint = m.collateralMint as PublicKey;
    (this as { keeperToken: PublicKey }).keeperToken = getAssociatedTokenAddressSync(this.mint, this.signer.publicKey);
  }

  private async tokenBalance(): Promise<bigint> {
    const info = await this.conn.getAccountInfo(this.keeperToken, "confirmed");
    return info ? AccountLayout.decode(info.data).amount : 0n;
  }

  /** One pass: find open positions, pre-filter locally, simulate on-chain, send only what would succeed. */
  async scan(): Promise<ScanReport> {
    if (!this.mint) await this.init();
    const market = await (this.perp.account as any).market.fetch(this.cfg.market);
    const feed = await (this.oracle.account as any).feedState.fetch(market.oracleFeed);
    const status = feed.status.halted ? "halted" : feed.status.stale ? "stale" : "active";
    const index = asBig(feed.value);
    const report: ScanReport = { scanned: 0, checked: 0, outcomes: [], oracle: { status, index } };

    // Positions of this market (Position.market is the first field, right after the 8-byte discriminator).
    const all = await (this.perp.account as any).position.all([
      { memcmp: { offset: 8, bytes: this.cfg.market.toBase58() } },
    ]);
    const maint = BigInt(market.maintMarginBps);
    for (const { publicKey, account } of all) {
      const view: PositionView = {
        size: asBig(account.size),
        entryPrice: asBig(account.entryPrice),
        collateral: asBig(account.collateral),
      };
      if (view.size === 0n) continue;
      report.scanned++;
      const owner = (account.owner as PublicKey).toBase58();
      if (!worthChecking(view, index, maint, this.cfg.checkFactor)) continue;
      report.checked++;
      report.outcomes.push(await this.tryLiquidate(publicKey, owner, market, status));
    }
    return report;
  }

  private async tryLiquidate(position: PublicKey, owner: string, market: any, oracleStatus: string): Promise<Outcome> {
    if (oracleStatus !== "active") return { kind: "skipped", owner, reason: `oracle ${oracleStatus}` };
    try {
      const ix = await (this.perp.methods as any)
        .liquidate()
        .accounts({
          keeper: this.signer.publicKey,
          market: this.cfg.market,
          oracleConfig: market.oracleConfig,
          oracleFeed: market.oracleFeed,
          position,
          keeperToken: this.keeperToken,
          vault: market.vault,
          tokenProgram: TOKEN_PROGRAM_ID,
        })
        .instruction();
      const tx = new Transaction().add(
        createAssociatedTokenAccountIdempotentInstruction(
          this.signer.publicKey,
          this.keeperToken,
          this.signer.publicKey,
          this.mint!,
        ),
        ix,
      );
      tx.feePayer = this.signer.publicKey;
      const { blockhash, lastValidBlockHeight } = await this.conn.getLatestBlockhash("confirmed");
      tx.recentBlockhash = blockhash;
      tx.sign(this.signer);

      // The program is the authority: simulate first, only send if it would succeed.
      const sim = await this.conn.simulateTransaction(tx);
      if (sim.value.err) {
        const text = `${JSON.stringify(sim.value.err)} ${(sim.value.logs ?? []).join("\n")}`;
        const c = classifyError(text);
        return c.benign ? { kind: "not-liquidatable", owner } : { kind: "failed", owner, error: c.name };
      }
      if (this.cfg.dryRun) return { kind: "would-liquidate", owner };

      const before = await this.tokenBalance();
      const signature = await this.conn.sendRawTransaction(tx.serialize());
      await this.conn.confirmTransaction({ signature, blockhash, lastValidBlockHeight }, "confirmed");
      const reward = (await this.tokenBalance()) - before;
      return { kind: "liquidated", owner, signature, reward };
    } catch (e) {
      return { kind: "failed", owner, error: classifyError(String((e as Error).message)).name };
    }
  }
}

import { AnchorProvider, BN, Idl, Program } from "@coral-xyz/anchor";
import { Connection, Keypair, PublicKey, SystemProgram, SYSVAR_CLOCK_PUBKEY, TransactionInstruction } from "@solana/web3.js";
import {
  createAssociatedTokenAccountIdempotentInstruction,
  AccountLayout,
  getAssociatedTokenAddressSync,
  MintLayout,
  TOKEN_PROGRAM_ID,
} from "@solana/spl-token";
import perpIdl from "@/idl/roofline_perp.json";
import oracleIdl from "@/idl/roofline_oracle.json";
import { KEYS } from "./config";
import { toBig } from "./format";
import type { MarketState, PositionState } from "./math";

// Okuma için sahte (imzasız) cüzdan: imzalama cüzdan adaptöründen gelir.
const readWallet = { publicKey: PublicKey.default, signTransaction: async <T,>(t: T) => t, signAllTransactions: async <T,>(t: T[]) => t };

/* eslint-disable @typescript-eslint/no-explicit-any */
export function programs(connection: Connection) {
  const provider = new AnchorProvider(connection, readWallet as any, { commitment: "confirmed" });
  return {
    perp: new Program(perpIdl as Idl, provider) as any,
    oracle: new Program(oracleIdl as Idl, provider) as any,
  };
}

export const pda = {
  position: (owner: PublicKey) =>
    PublicKey.findProgramAddressSync([Buffer.from("position"), KEYS.market.toBuffer(), owner.toBuffer()], KEYS.perpProgram)[0],
  lp: (owner: PublicKey) =>
    PublicKey.findProgramAddressSync([Buffer.from("lp"), KEYS.market.toBuffer(), owner.toBuffer()], KEYS.perpProgram)[0],
  round: (feedId: number[], period: number) => {
    const p = Buffer.alloc(4);
    p.writeUInt32LE(period);
    return PublicKey.findProgramAddressSync([Buffer.from("round"), Buffer.from(feedId), p], KEYS.oracleProgram)[0];
  },
};
export const ata = (mint: PublicKey, owner: PublicKey) => getAssociatedTokenAddressSync(mint, owner);

export type FeedStatus = "active" | "stale" | "halted";
export interface OracleData {
  value: bigint; period: number; publishedTs: number; statusRaw: FeedStatus;
  feedId: number[]; admin: string; publishers: string[]; threshold: number;
  maxRoundDeviationBps: number; maxPeriodChangeBps: number; maxStalenessSecs: number; timelockSecs: number;
  pending: any;
}
export interface Snapshot {
  fetchedAt: number; // unix sn (istemci)
  chainNow: number; // son blok zamanı yaklaşığı
  market: MarketState & { lpMint: string };
  oracle: OracleData;
  /** Staleness dahil etkin durum (zincir de aynı türetmeyi yapar: FeedState::view). */
  status: FeedStatus;
  /** Oracle güncelleme kilidi (24 sa): işlemler/LP/teminat çekme reddedilir. */
  updatePending: boolean;
  lpSupply: bigint;
  vaultBalance: bigint;
  user?: {
    position: (PositionState & { exists: boolean }) | null;
    lp: { exists: boolean; lastDepositTs: number } | null;
    usdc: bigint; lpShares: bigint; sol: number;
  };
}

const statusKey = (s: any): FeedStatus => (s.halted ? "halted" : s.stale ? "stale" : "active");

function mapMarket(m: any): Snapshot["market"] {
  const b = (x: any) => toBig(x);
  return {
    skewScale: b(m.skewScale), maxFundingVelocityDaily: b(m.maxFundingVelocityDaily), maxFundingRateDaily: b(m.maxFundingRateDaily),
    maxOi: b(m.maxOi), maxSkew: b(m.maxSkew), minSize: b(m.minSize),
    initMarginBps: BigInt(m.initMarginBps), maintMarginBps: BigInt(m.maintMarginBps), liqFeeBps: BigInt(m.liqFeeBps),
    tradeFeeBps: BigInt(m.tradeFeeBps), lpReserveBps: BigInt(m.lpReserveBps), lpCooldownSecs: b(m.lpCooldownSecs),
    longOi: b(m.longOi), shortOi: b(m.shortOi), longCost: b(m.longCost), shortCost: b(m.shortCost),
    fundingRate: b(m.fundingRate), fundingIndex: b(m.fundingIndex), lastFundingTs: b(m.lastFundingTs),
    totalCollateral: b(m.totalCollateral), lpAssets: b(m.lpAssets), sizeIdxSum: b(m.sizeIdxSum), paused: m.paused, lpMint: m.lpMint.toBase58(),
  };
}

export async function loadSnapshot(connection: Connection, owner: PublicKey | null): Promise<Snapshot> {
  const { perp, oracle } = programs(connection);
  // Tüm hesaplar TEK getMultipleAccounts çağrısında (genel devnet RPC'si hız sınırı uygular).
  const keys: PublicKey[] = [SYSVAR_CLOCK_PUBKEY, KEYS.market, KEYS.oracleConfig, KEYS.oracleFeed, KEYS.vault, KEYS.lpMint];
  if (owner) keys.push(pda.position(owner), pda.lp(owner), ata(KEYS.mint, owner), ata(KEYS.lpMint, owner));
  const [infos, lamports] = await Promise.all([
    connection.getMultipleAccountsInfo(keys, "confirmed"),
    owner ? connection.getBalance(owner, "confirmed") : Promise.resolve(0),
  ]);
  const need = (i: number, what: string) => {
    const x = infos[i];
    if (!x) throw new Error(what + " hesabı bulunamadı");
    return x.data;
  };
  const chainNow = Number(need(0, "clock").readBigInt64LE(32));
  const mkt = perp.coder.accounts.decode("market", need(1, "market"));
  const cfg = oracle.coder.accounts.decode("oracleConfig", need(2, "oracle config"));
  const feed = oracle.coder.accounts.decode("feedState", need(3, "oracle feed"));
  const vault = AccountLayout.decode(need(4, "vault"));
  const lpMintInfo = MintLayout.decode(need(5, "lp mint"));
  const published = (feed.publishedTs as BN).toNumber();
  const maxStale = (cfg.maxStalenessSecs as BN).toNumber();
  let status = statusKey(feed.status);
  // Hiç kesinleşmemiş veya süresi aşmış feed "Stale" okunur (oracle FeedState::view ile aynı).
  if (status === "active" && (feed.period === 0 || chainNow - published > maxStale)) status = "stale";
  const snap: Snapshot = {
    fetchedAt: Math.floor(Date.now() / 1000),
    chainNow,
    market: mapMarket(mkt),
    oracle: {
      value: toBig(feed.value), period: feed.period, publishedTs: published, statusRaw: statusKey(feed.status),
      feedId: Array.from(feed.feedId as number[]), admin: cfg.admin.toBase58(),
      publishers: (cfg.publishers as PublicKey[]).map((k) => k.toBase58()), threshold: cfg.threshold,
      maxRoundDeviationBps: cfg.maxRoundDeviationBps, maxPeriodChangeBps: cfg.maxPeriodChangeBps,
      maxStalenessSecs: maxStale, timelockSecs: (cfg.timelockSecs as BN).toNumber(), pending: cfg.pending,
    },
    status,
    updatePending: (feed.pendingSince as BN).toNumber() !== 0 && chainNow - (feed.pendingSince as BN).toNumber() < 86_400,
    lpSupply: lpMintInfo.supply,
    vaultBalance: vault.amount,
  };
  if (owner) {
    const posData = infos[6]?.data, lpData = infos[7]?.data;
    const posAcc = posData ? perp.coder.accounts.decode("position", posData) : null;
    const lpAcc = lpData ? perp.coder.accounts.decode("lpPosition", lpData) : null;
    snap.user = {
      position: posAcc
        ? { exists: true, size: toBig(posAcc.size), entryPrice: toBig(posAcc.entryPrice), collateral: toBig(posAcc.collateral), lastFundingIndex: toBig(posAcc.lastFundingIndex) }
        : null,
      lp: lpAcc ? { exists: true, lastDepositTs: (lpAcc.lastDepositTs as BN).toNumber() } : null,
      usdc: infos[8] ? AccountLayout.decode(infos[8].data).amount : 0n,
      lpShares: infos[9] ? AccountLayout.decode(infos[9].data).amount : 0n,
      sol: lamports / 1e9,
    };
  }
  return snap;
}

// ------------------------------------------------------------------ talimat kurucuları
const oracleAccts = { oracleConfig: KEYS.oracleConfig, oracleFeed: KEYS.oracleFeed };

export async function ixInitPosition(connection: Connection, owner: PublicKey): Promise<TransactionInstruction> {
  const { perp } = programs(connection);
  return perp.methods.initPosition().accounts({ owner, market: KEYS.market, position: pda.position(owner), systemProgram: SystemProgram.programId }).instruction();
}
export async function ixDeposit(connection: Connection, owner: PublicKey, amount: bigint) {
  const { perp } = programs(connection);
  return perp.methods.depositCollateral(new BN(amount.toString())).accounts({
    owner, market: KEYS.market, ...oracleAccts, position: pda.position(owner),
    ownerToken: ata(KEYS.mint, owner), vault: KEYS.vault, tokenProgram: TOKEN_PROGRAM_ID,
  }).instruction();
}
export async function ixWithdraw(connection: Connection, owner: PublicKey, amount: bigint) {
  const { perp } = programs(connection);
  return perp.methods.withdrawCollateral(new BN(amount.toString())).accounts({
    owner, market: KEYS.market, ...oracleAccts, position: pda.position(owner),
    ownerToken: ata(KEYS.mint, owner), vault: KEYS.vault, tokenProgram: TOKEN_PROGRAM_ID,
  }).instruction();
}
export async function ixTrade(connection: Connection, owner: PublicKey, sizeDelta: bigint) {
  const { perp } = programs(connection);
  return perp.methods.openOrModifyPosition(new BN(sizeDelta.toString())).accounts({
    owner, market: KEYS.market, ...oracleAccts, position: pda.position(owner),
  }).instruction();
}
export async function ixClose(connection: Connection, owner: PublicKey) {
  const { perp } = programs(connection);
  return perp.methods.closePosition().accounts({
    owner, market: KEYS.market, ...oracleAccts, position: pda.position(owner),
  }).instruction();
}
export async function ixClosePositionAccount(connection: Connection, owner: PublicKey) {
  const { perp } = programs(connection);
  return perp.methods.closePositionAccount().accounts({ owner, market: KEYS.market, position: pda.position(owner) }).instruction();
}
export async function ixInitLp(connection: Connection, owner: PublicKey) {
  const { perp } = programs(connection);
  return perp.methods.initLpPosition().accounts({ owner, market: KEYS.market, lpPosition: pda.lp(owner), systemProgram: SystemProgram.programId }).instruction();
}
const lpAccts = (owner: PublicKey) => ({
  owner, market: KEYS.market, ...oracleAccts, lpPosition: pda.lp(owner), lpMint: KEYS.lpMint,
  ownerLpToken: ata(KEYS.lpMint, owner), ownerToken: ata(KEYS.mint, owner), vault: KEYS.vault, tokenProgram: TOKEN_PROGRAM_ID,
});
export async function ixLpDeposit(connection: Connection, owner: PublicKey, amount: bigint) {
  const { perp } = programs(connection);
  return perp.methods.lpDeposit(new BN(amount.toString())).accounts(lpAccts(owner)).instruction();
}
export async function ixLpWithdraw(connection: Connection, owner: PublicKey, shares: bigint) {
  const { perp } = programs(connection);
  return perp.methods.lpWithdraw(new BN(shares.toString())).accounts(lpAccts(owner)).instruction();
}
export const ixCreateAta = (payer: PublicKey, owner: PublicKey, mint: PublicKey) =>
  createAssociatedTokenAccountIdempotentInstruction(payer, ata(mint, owner), owner, mint);

export function dummyKeypair() { return Keypair.generate(); }

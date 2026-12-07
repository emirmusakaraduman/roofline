/**
 * Devnet uçtan uca duman testi — arayüzün kullandığı AYNI talimat kurucularıyla (app/src/lib/chain.ts).
 * Geçici bir cüzdan üretir (keys/ dışında, repoya yazılmaz), deployer'dan SOL alır, faucet'ten USDC alır:
 *   faucet → teminat yatır + short aç → kapat → teminat çek → hesabı kapat; long aç/kapat; LP yatır (+cooldown) → çek.
 *
 *   npx tsx --tsconfig app/tsconfig.json scripts/e2e-devnet.ts
 */
import "dotenv/config";
import { Connection, Keypair, LAMPORTS_PER_SOL, SystemProgram, Transaction, TransactionInstruction } from "@solana/web3.js";
import { createAssociatedTokenAccountIdempotentInstruction, createMintToInstruction, getAssociatedTokenAddressSync } from "@solana/spl-token";
import { loadKeypair } from "../publisher/src/env";
import { KEYS } from "../app/src/lib/config";
import * as C from "../app/src/lib/chain";
import { previewTrade } from "../app/src/lib/math";

const conn = new Connection(process.env.SOLANA_RPC_URL ?? "https://api.devnet.solana.com", "confirmed");
const U = 1_000_000n;
const sleep = (ms: number) => new Promise((r) => setTimeout(r, ms));

async function send(label: string, payer: Keypair, ixs: TransactionInstruction[], extra: Keypair[] = []) {
  const tx = new Transaction().add(...ixs);
  tx.feePayer = payer.publicKey;
  const bh = await conn.getLatestBlockhash();
  tx.recentBlockhash = bh.blockhash;
  tx.sign(payer, ...extra);
  const sig = await conn.sendRawTransaction(tx.serialize());
  await conn.confirmTransaction({ signature: sig, ...bh }, "confirmed");
  console.log(`✓ ${label}  ${sig.slice(0, 12)}…`);
}
const check = (cond: boolean, msg: string) => { if (!cond) throw new Error("BAŞARISIZ: " + msg); };

async function main() {
  const deployer = loadKeypair("keys/deployer.json");
  const faucet = loadKeypair("keys/mint-authority.json");
  const user = Keypair.generate();
  console.log("test kullanıcısı:", user.publicKey.toBase58());
  await send("SOL aktar", deployer, [SystemProgram.transfer({ fromPubkey: deployer.publicKey, toPubkey: user.publicKey, lamports: 0.15 * LAMPORTS_PER_SOL })]);
  // faucet = /api/faucet ile aynı işlem
  const uAta = getAssociatedTokenAddressSync(KEYS.mint, user.publicKey);
  await send("faucet 1000 USDC", faucet, [
    createAssociatedTokenAccountIdempotentInstruction(faucet.publicKey, uAta, user.publicKey, KEYS.mint),
    createMintToInstruction(KEYS.mint, uAta, faucet.publicKey, 1000n * U),
  ]);

  const snap0 = await C.loadSnapshot(conn, user.publicKey);
  check(snap0.user!.usdc === 1000n * U, "faucet bakiyesi");
  console.log("oracle:", snap0.status, "endeks", Number(snap0.oracle.value) / 1e6);
  const pk = user.publicKey;

  // --- SHORT: 300 USDC teminat, ~2x
  const idx = snap0.oracle.value;
  const size = -((300n * U * 2n * U) / idx / 10_000n) * 10_000n;
  const pv = previewTrade(snap0.market, { size: 0n, entryPrice: 0n, collateral: 0n, lastFundingIndex: 0n }, size, 300n * U, idx, snap0.status === "active");
  console.log("önizleme:", pv.ok, pv.reason ?? "", "dolum", Number(pv.fill) / 1e6, "tasfiye", pv.liqPrice ? Number(pv.liqPrice) / 1e6 : null);
  check(pv.ok, "önizleme ok");
  await send("short aç (init + teminat + işlem)", user, [await C.ixInitPosition(conn, pk), await C.ixDeposit(conn, pk, 300n * U), await C.ixTrade(conn, pk, size)]);
  let s = await C.loadSnapshot(conn, pk);
  check(s.user!.position!.size === size, "short boyutu");
  check(s.market.shortOi >= -size, "short OI arttı");
  console.log("  pozisyon:", s.user!.position!.size.toString(), "giriş", Number(s.user!.position!.entryPrice) / 1e6, "teminat", Number(s.user!.position!.collateral) / 1e6);
  await send("pozisyonu kapat", user, [await C.ixClose(conn, pk)]);
  s = await C.loadSnapshot(conn, pk);
  check(s.user!.position!.size === 0n, "kapandı");
  const left = s.user!.position!.collateral;
  console.log("  kapanış sonrası teminat:", Number(left) / 1e6);
  await send("teminatı çek", user, [C.ixCreateAta(pk, pk, KEYS.mint), await C.ixWithdraw(conn, pk, left)]);
  await send("hesabı kapat", user, [await C.ixClosePositionAccount(conn, pk)]);
  s = await C.loadSnapshot(conn, pk);
  check(s.user!.position === null, "pozisyon hesabı kapandı");

  // --- LONG aç/kapat
  const lsize = (300n * U * 2n * U) / idx / 10_000n * 10_000n;
  await send("long aç", user, [await C.ixInitPosition(conn, pk), await C.ixDeposit(conn, pk, 300n * U), await C.ixTrade(conn, pk, lsize)]);
  await send("long kapat", user, [await C.ixClose(conn, pk)]);
  s = await C.loadSnapshot(conn, pk);
  await send("teminatı çek (2)", user, [await C.ixWithdraw(conn, pk, s.user!.position!.collateral)]);
  await send("hesabı kapat (2)", user, [await C.ixClosePositionAccount(conn, pk)]);

  // --- LP
  const before = (await C.loadSnapshot(conn, pk)).user!.usdc;
  await send("LP yatır 100 USDC", user, [C.ixCreateAta(pk, pk, KEYS.lpMint), await C.ixInitLp(conn, pk), await C.ixLpDeposit(conn, pk, 100n * U)]);
  s = await C.loadSnapshot(conn, pk);
  check(s.user!.lpShares > 0n, "LP payı alındı");
  console.log("  LP payı:", Number(s.user!.lpShares) / 1e6, "(cooldown", Number(s.market.lpCooldownSecs), "sn)");
  try {
    await send("LP çek (cooldown içinde — reddedilmeli)", user, [await C.ixLpWithdraw(conn, pk, s.user!.lpShares)]);
    check(false, "cooldown içinde çekim kabul edildi!");
  } catch (e) {
    if (String(e).startsWith("Error: BAŞARISIZ")) throw e;
    console.log("✓ cooldown içinde çekim reddedildi (beklenen)");
  }
  console.log(`  ${Number(s.market.lpCooldownSecs)} sn bekleniyor…`);
  await sleep((Number(s.market.lpCooldownSecs) + 15) * 1000);
  await send("LP çek", user, [await C.ixLpWithdraw(conn, pk, s.user!.lpShares)]);
  s = await C.loadSnapshot(conn, pk);
  console.log("  USDC önce/sonra:", Number(before) / 1e6, Number(s.user!.usdc) / 1e6, " kalan LP payı:", s.user!.lpShares.toString());
  check(s.user!.lpShares === 0n, "LP payı yakıldı");
  console.log("\nUÇTAN UCA DUMAN TESTİ: GEÇTİ");
}
main().catch((e) => { console.error(e); process.exit(1); });

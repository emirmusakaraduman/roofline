/**
 * Keeper demosu için hazırlık (devnet): keys/keeper.json (keeper cüzdanı) ve keys/demo-trader.json (açık pozisyonlu
 * test trader'ı) üretir/fonlar. Trader ~3x long açık bırakır: keeper bunu tarar; endeks ~%18 düşerse tasfiye edilir.
 *   npx tsx --tsconfig app/tsconfig.json scripts/keeper-demo-setup.ts
 */
import "dotenv/config";
import * as fs from "fs";
import { Connection, Keypair, LAMPORTS_PER_SOL, SystemProgram, Transaction, TransactionInstruction } from "@solana/web3.js";
import { createAssociatedTokenAccountIdempotentInstruction, createMintToInstruction, getAssociatedTokenAddressSync } from "@solana/spl-token";
import { assertDevnet, loadKeypair } from "../publisher/src/env";
import { KEYS } from "../app/src/lib/config";
import * as C from "../app/src/lib/chain";

const U = 1_000_000n;
const conn = new Connection(assertDevnet(process.env), "confirmed");

function keypairFile(path: string): Keypair {
  if (fs.existsSync(path)) return loadKeypair(path);
  const kp = Keypair.generate();
  fs.writeFileSync(path, JSON.stringify(Array.from(kp.secretKey)));
  return kp;
}
async function send(label: string, payer: Keypair, ixs: TransactionInstruction[]) {
  const tx = new Transaction().add(...ixs);
  tx.feePayer = payer.publicKey;
  const bh = await conn.getLatestBlockhash();
  tx.recentBlockhash = bh.blockhash;
  tx.sign(payer);
  const sig = await conn.sendRawTransaction(tx.serialize());
  await conn.confirmTransaction({ signature: sig, ...bh }, "confirmed");
  console.log(`✓ ${label}  ${sig.slice(0, 12)}…`);
}

async function main() {
  const deployer = loadKeypair("keys/deployer.json");
  const faucet = loadKeypair("keys/mint-authority.json");
  const keeper = keypairFile("keys/keeper.json");
  const trader = keypairFile("keys/demo-trader.json");
  console.log("keeper:", keeper.publicKey.toBase58(), " trader:", trader.publicKey.toBase58());
  for (const [name, kp, sol] of [["keeper", keeper, 0.2], ["trader", trader, 0.15]] as const) {
    const bal = await conn.getBalance(kp.publicKey);
    if (bal < sol * LAMPORTS_PER_SOL * 0.6)
      await send(`SOL → ${name}`, deployer, [SystemProgram.transfer({ fromPubkey: deployer.publicKey, toPubkey: kp.publicKey, lamports: Math.round(sol * LAMPORTS_PER_SOL) })]);
  }
  const snap = await C.loadSnapshot(conn, trader.publicKey);
  if (snap.user?.position && snap.user.position.size !== 0n) {
    console.log("trader zaten açık pozisyonda, boyut:", snap.user.position.size.toString());
    return;
  }
  const ata = getAssociatedTokenAddressSync(KEYS.mint, trader.publicKey);
  await send("faucet 400 USDC", faucet, [
    createAssociatedTokenAccountIdempotentInstruction(faucet.publicKey, ata, trader.publicKey, KEYS.mint),
    createMintToInstruction(KEYS.mint, ata, faucet.publicKey, 400n * U),
  ]);
  const idx = snap.oracle.value;
  const size = ((300n * U * 29n * U) / 10n) / idx / 10_000n * 10_000n; // ~2.9x
  const pk = trader.publicKey;
  const ixs = [await C.ixDeposit(conn, pk, 300n * U), await C.ixTrade(conn, pk, size)];
  if (!snap.user?.position) ixs.unshift(await C.ixInitPosition(conn, pk));
  await send("trader ~2.9x long açtı", trader, ixs);
  const s = await C.loadSnapshot(conn, pk);
  console.log("pozisyon:", s.user!.position!.size.toString(), "giriş", Number(s.user!.position!.entryPrice) / 1e6, "tasfiye fiyatı ≈", Number((await C.loadSnapshot(conn, pk)).market.skewScale) > 0 ? "bkz. arayüz" : "");
}
main().catch((e) => { console.error(e.message ?? e); process.exit(1); });

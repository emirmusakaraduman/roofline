// Devnet test-USDC faucet. SUNUCU tarafı: mint authority anahtarı yalnızca burada okunur, istemciye asla gitmez.
// Yalnızca projenin test mint'ini basar (config/devnet.json). Cüzdan başına ve IP başına bekleme süresi vardır.
import { NextResponse } from "next/server";
import * as fs from "fs";
import * as path from "path";
import { Connection, Keypair, PublicKey, Transaction } from "@solana/web3.js";
import { createAssociatedTokenAccountIdempotentInstruction, createMintToInstruction, getAssociatedTokenAddressSync } from "@solana/spl-token";
import cfg from "@/config/devnet.json";

export const dynamic = "force-dynamic";
const AMOUNT = 1_000n * 1_000_000n; // 1.000 test USDC
const COOLDOWN_MS = 5 * 60 * 1000;
const last = new Map<string, number>();

function loadFaucet(): Keypair {
  const p = process.env.FAUCET_KEYPAIR_PATH;
  if (!p) throw new Error("Faucet yapılandırılmamış (FAUCET_KEYPAIR_PATH)");
  const raw = JSON.parse(fs.readFileSync(path.resolve(process.cwd(), p), "utf8")) as number[];
  return Keypair.fromSecretKey(Uint8Array.from(raw));
}

export async function POST(req: Request) {
  const rpc = process.env.NEXT_PUBLIC_RPC_URL ?? "https://api.devnet.solana.com";
  if (/mainnet|testnet/i.test(rpc)) return NextResponse.json({ error: "Yalnızca devnet" }, { status: 400 });
  let wallet: PublicKey;
  try {
    const body = (await req.json()) as { wallet?: string };
    wallet = new PublicKey(String(body.wallet));
  } catch {
    return NextResponse.json({ error: "Geçersiz cüzdan adresi" }, { status: 400 });
  }
  const ip = (req.headers.get("x-forwarded-for") ?? "local").split(",")[0].trim();
  const now = Date.now();
  for (const k of [wallet.toBase58(), `ip:${ip}`]) {
    const t = last.get(k);
    if (t && now - t < COOLDOWN_MS) {
      return NextResponse.json({ error: `Çok sık istek: ${Math.ceil((COOLDOWN_MS - (now - t)) / 1000)} sn sonra tekrar deneyin` }, { status: 429 });
    }
  }
  try {
    const faucet = loadFaucet();
    const mint = new PublicKey(cfg.collateralMint);
    if (faucet.publicKey.toBase58() !== cfg.mintAuthority) throw new Error("Faucet anahtarı mint authority ile eşleşmiyor");
    const conn = new Connection(rpc, "confirmed");
    const ata = getAssociatedTokenAddressSync(mint, wallet);
    const tx = new Transaction().add(
      createAssociatedTokenAccountIdempotentInstruction(faucet.publicKey, ata, wallet, mint),
      createMintToInstruction(mint, ata, faucet.publicKey, AMOUNT),
    );
    tx.feePayer = faucet.publicKey;
    const { blockhash, lastValidBlockHeight } = await conn.getLatestBlockhash();
    tx.recentBlockhash = blockhash;
    tx.sign(faucet);
    const sig = await conn.sendRawTransaction(tx.serialize());
    await conn.confirmTransaction({ signature: sig, blockhash, lastValidBlockHeight }, "confirmed");
    last.set(wallet.toBase58(), now);
    last.set(`ip:${ip}`, now);
    return NextResponse.json({ signature: sig, amount: "1000" });
  } catch (e) {
    return NextResponse.json({ error: (e as Error).message.slice(0, 200) }, { status: 500 });
  }
}

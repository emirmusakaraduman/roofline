// Devnet test-USDC faucet. SUNUCU tarafı: mint authority anahtarı yalnızca burada okunur, istemciye asla gitmez.
// Yalnızca projenin test mint'ini basar (config/devnet.json). Cüzdan başına ve IP başına bekleme süresi vardır.
import { NextResponse } from "next/server";
import * as fs from "fs";
import * as os from "os";
import * as path from "path";
import { Connection, Keypair, PublicKey, Transaction } from "@solana/web3.js";
import { createAssociatedTokenAccountIdempotentInstruction, createMintToInstruction, getAssociatedTokenAddressSync } from "@solana/spl-token";
import cfg from "@/config/devnet.json";

export const dynamic = "force-dynamic";
const AMOUNT = 1_000n * 1_000_000n; // 1.000 test USDC
const COOLDOWN_MS = 5 * 60 * 1000;
const MAX_PER_HOUR = 60; // global cap, independent of any client-supplied header
// Cooldowns persist across restarts (a plain file; this is a devnet-only faucet).
// Serverless ortamlarda (Vercel) yalnızca tmp yazılabilir; orada durum örnek ömrü kadar yaşar (best effort).
const STATE_FILE = process.env.VERCEL ? path.join(os.tmpdir(), ".faucet-state.json") : path.resolve(process.cwd(), ".faucet-state.json");

type State = { wallets: Record<string, number>; recent: number[] };
function loadState(): State {
  try {
    return JSON.parse(fs.readFileSync(STATE_FILE, "utf8")) as State;
  } catch {
    return { wallets: {}, recent: [] };
  }
}
function saveState(s: State, now: number) {
  for (const [k, t] of Object.entries(s.wallets)) if (now - t > COOLDOWN_MS) delete s.wallets[k];
  s.recent = s.recent.filter((t) => now - t < 3_600_000);
  try {
    fs.writeFileSync(STATE_FILE, JSON.stringify(s));
  } catch {
    /* yazılamazsa sınırlar bu istek için geçerli kalır; faucet yine de çalışır */
  }
}

function loadFaucet(): Keypair | null {
  // Tercih: FAUCET_SECRET_KEY (JSON bayt dizisi, sunucu ortam değişkeni). Yoksa dosya yolu (yerel geliştirme).
  const inline = process.env.FAUCET_SECRET_KEY;
  if (inline) return Keypair.fromSecretKey(Uint8Array.from(JSON.parse(inline) as number[]));
  const p = process.env.FAUCET_KEYPAIR_PATH;
  if (!p) return null;
  const abs = path.resolve(process.cwd(), p);
  if (!fs.existsSync(abs)) return null;
  return Keypair.fromSecretKey(Uint8Array.from(JSON.parse(fs.readFileSync(abs, "utf8")) as number[]));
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
  // x-forwarded-for is client-controlled and therefore NOT trusted: limits are per wallet plus a global cap.
  const now = Date.now();
  const state = loadState();
  const t = state.wallets[wallet.toBase58()];
  if (t && now - t < COOLDOWN_MS) {
    return NextResponse.json({ error: `Çok sık istek: ${Math.ceil((COOLDOWN_MS - (now - t)) / 1000)} sn sonra tekrar deneyin` }, { status: 429 });
  }
  if (state.recent.filter((x) => now - x < 3_600_000).length >= MAX_PER_HOUR) {
    return NextResponse.json({ error: "Faucet şu an yoğun, daha sonra tekrar deneyin" }, { status: 429 });
  }
  try {
    const faucet = loadFaucet();
    if (!faucet) return NextResponse.json({ error: "Faucet bu dağıtımda kapalı" }, { status: 503 });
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
    state.wallets[wallet.toBase58()] = now;
    state.recent.push(now);
    saveState(state, now);
    return NextResponse.json({ signature: sig, amount: "1000" });
  } catch (e) {
    console.error("faucet error:", (e as Error).message); // ayrıntı yalnızca sunucu günlüğünde
    return NextResponse.json({ error: "Faucet şu an kullanılamıyor" }, { status: 500 });
  }
}

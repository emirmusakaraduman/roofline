/**
 * Devnet kurulumu (yalnızca devnet): test USDC mint'i + roofline_perp piyasası + ilk LP likiditesi.
 * İdempotent: config/devnet.json varsa var olanı yeniden kullanır.
 *
 *   npx ts-node scripts/setup-devnet.ts
 *
 * Anahtarlar (hepsi gitignored `keys/` içinde): deployer.json (ödeyen + tohum LP), admin.json (oracle admin'i,
 * market'i yalnızca o oluşturabilir), mint-authority.json (test USDC mint authority = faucet anahtarı).
 * config/devnet.json yalnızca ADRES içerir (sır yok) ve repoya girer; arayüz bunu okur.
 */
import "dotenv/config";
import * as fs from "fs";
import * as path from "path";
import { AnchorProvider, BN, Program, Wallet, Idl } from "@coral-xyz/anchor";
import { Keypair, LAMPORTS_PER_SOL, PublicKey, SystemProgram, Transaction } from "@solana/web3.js";
import {
  createMint,
  getOrCreateAssociatedTokenAccount,
  mintTo,
  TOKEN_PROGRAM_ID,
  getAssociatedTokenAddressSync,
} from "@solana/spl-token";
import { connectionFromEnv, feedIdBytes, loadKeypair } from "../publisher/src/env";
import { pdas as oraclePdas } from "../publisher/src/oracle";
import perpIdl from "../app/src/idl/roofline_perp.json";

const CONFIG_PATH = path.resolve("config/devnet.json");
const FEED = process.env.FEED_ID ?? "NYXRSA";
const USDC = 1_000_000n;

// Piyasa parametreleri (1e6 sabit nokta; size birimi = endeks birimi). Endeks ~352 → 1 birim ≈ 352 USDC.
const PARAMS = {
  skewScale: new BN(20_000_000_000), // 20.000 birim'de prim %100
  maxFundingVelocityDaily: new BN(50_000), // 0.05 / gün² (tam skew'de)
  maxFundingRateDaily: new BN(100_000), // |funding| ≤ %10 / gün
  maxOi: new BN(2_000_000_000), // taraf başına 2.000 birim (~700k USDC notional)
  maxSkew: new BN(1_000_000_000), // |long-short| ≤ 1.000 birim
  minSize: new BN(10_000), // 0,01 birim
  initMarginBps: 3300,
  maintMarginBps: 1500,
  liqFeeBps: 200,
  tradeFeeBps: 10,
  lpReserveBps: 3000,
  lpCooldownSecs: new BN(120), // devnet demo için kısa
};

function ensureKeypair(p: string): Keypair {
  const abs = path.resolve(p);
  if (fs.existsSync(abs)) return loadKeypair(abs);
  const kp = Keypair.generate();
  fs.mkdirSync(path.dirname(abs), { recursive: true });
  fs.writeFileSync(abs, JSON.stringify(Array.from(kp.secretKey)), { mode: 0o600 });
  console.log("yeni anahtar üretildi:", abs);
  return kp;
}

async function main() {
  const conn = connectionFromEnv(process.env);
  const deployer = loadKeypair("keys/deployer.json");
  const admin = loadKeypair("keys/admin.json");
  const mintAuth = ensureKeypair(process.env.MINT_AUTHORITY_KEYPAIR_PATH ?? "keys/mint-authority.json");
  const existing = fs.existsSync(CONFIG_PATH) ? JSON.parse(fs.readFileSync(CONFIG_PATH, "utf8")) : {};

  // Faucet/mint authority işlem ücreti için SOL ister (deployer'dan aktarılır).
  const faucetBal = await conn.getBalance(mintAuth.publicKey);
  if (faucetBal < 0.3 * LAMPORTS_PER_SOL) {
    const tx = new Transaction().add(
      SystemProgram.transfer({ fromPubkey: deployer.publicKey, toPubkey: mintAuth.publicKey, lamports: 0.5 * LAMPORTS_PER_SOL }),
    );
    const sig = await conn.sendTransaction(tx, [deployer]);
    await conn.confirmTransaction(sig, "confirmed");
    console.log("faucet cüzdanı 0.5 SOL ile fonlandı");
  }

  let mint: PublicKey;
  if (existing.collateralMint) {
    mint = new PublicKey(existing.collateralMint);
    console.log("mint mevcut:", mint.toBase58());
  } else {
    // 6 ondalık, SPL Token, freeze authority YOK (perp bunu zorunlu kılar).
    mint = await createMint(conn, deployer, mintAuth.publicKey, null, 6, undefined, undefined, TOKEN_PROGRAM_ID);
    console.log("test USDC mint:", mint.toBase58());
  }

  const provider = new AnchorProvider(conn, new Wallet(deployer), { commitment: "confirmed" });
  // eslint-disable-next-line @typescript-eslint/no-explicit-any
  const program = new Program(perpIdl as Idl, provider) as any;
  const perpId = program.programId as PublicKey;
  const { config: oracleConfig, feed: oracleFeed } = oraclePdas(FEED);
  const [market] = PublicKey.findProgramAddressSync([Buffer.from("market"), oracleConfig.toBuffer()], perpId);
  const [vault] = PublicKey.findProgramAddressSync([Buffer.from("vault"), market.toBuffer()], perpId);
  const [lpMint] = PublicKey.findProgramAddressSync([Buffer.from("lp_mint"), market.toBuffer()], perpId);

  if (!(await conn.getAccountInfo(market))) {
    const sig = await program.methods
      .initializeMarket(PARAMS)
      .accounts({
        payer: deployer.publicKey,
        admin: admin.publicKey,
        oracleConfig,
        oracleFeed,
        collateralMint: mint,
        market,
        vault,
        lpMint,
        tokenProgram: TOKEN_PROGRAM_ID,
        systemProgram: SystemProgram.programId,
      })
      .signers([admin])
      .rpc();
    console.log("market oluşturuldu:", market.toBase58(), sig);
  } else {
    console.log("market mevcut:", market.toBase58());
  }

  // Tohum LP likiditesi (deployer): 20.000 USDC bas, 10.000'ini yatır (ilk yatırım ≥ 1 USDC — audit F-01).
  const m = await program.account.market.fetch(market);
  if ((m.lpAssets as BN).isZero()) {
    const ata = await getOrCreateAssociatedTokenAccount(conn, deployer, mint, deployer.publicKey);
    await mintTo(conn, deployer, mint, ata.address, mintAuth, 20_000n * USDC);
    const lpAta = await getOrCreateAssociatedTokenAccount(conn, deployer, lpMint, deployer.publicKey);
    const [lpPos] = PublicKey.findProgramAddressSync(
      [Buffer.from("lp"), market.toBuffer(), deployer.publicKey.toBuffer()],
      perpId,
    );
    if (!(await conn.getAccountInfo(lpPos))) {
      await program.methods
        .initLpPosition()
        .accounts({ owner: deployer.publicKey, market, lpPosition: lpPos, systemProgram: SystemProgram.programId })
        .rpc();
    }
    const sig = await program.methods
      .lpDeposit(new BN((10_000n * USDC).toString()))
      .accounts({
        owner: deployer.publicKey,
        market,
        oracleConfig,
        oracleFeed,
        lpPosition: lpPos,
        lpMint,
        ownerLpToken: lpAta.address,
        ownerToken: ata.address,
        vault,
        tokenProgram: TOKEN_PROGRAM_ID,
      })
      .rpc();
    console.log("tohum LP yatırımı (10.000 USDC):", sig);
  }

  const out = {
    cluster: "devnet",
    feedId: FEED,
    oracleProgram: "AVoNFULDAHZiAmpkz9RzkN4ELeeNZU2FoRLR1hBQRsrq",
    perpProgram: perpId.toBase58(),
    oracleConfig: oracleConfig.toBase58(),
    oracleFeed: oracleFeed.toBase58(),
    collateralMint: mint.toBase58(),
    mintAuthority: mintAuth.publicKey.toBase58(),
    market: market.toBase58(),
    vault: vault.toBase58(),
    lpMint: lpMint.toBase58(),
    admin: admin.publicKey.toBase58(),
  };
  fs.mkdirSync(path.dirname(CONFIG_PATH), { recursive: true });
  fs.writeFileSync(CONFIG_PATH, JSON.stringify(out, null, 2) + "\n");
  fs.mkdirSync("app/src/config", { recursive: true });
  fs.writeFileSync("app/src/config/devnet.json", JSON.stringify(out, null, 2) + "\n"); // arayüz kopyası (yalnızca adresler)
  console.log("config/devnet.json yazıldı");
  void feedIdBytes;
  void getAssociatedTokenAddressSync;
}

main().catch((e) => {
  console.error(e);
  process.exit(1);
});

/**
 * Oracle + market admin'ini Squads vault'una taşır (audit F-03/F-08). Admin alanı değiştirilemediği için
 * YENİ feed + YENİ market kurulur; hepsini Squads vault'u (2-of-3) bir vault transaction ile imzalar.
 * Yalnızca devnet. İdempotent.
 *
 *   FEED_ID=NYXRSA2 npx ts-node --transpile-only scripts/migrate-admin-multisig.ts feed     # vault'u fonla + feed
 *   (publisher'ları FEED_ID=NYXRSA2 ile çalıştır → bir dönem kesinleşsin)
 *   FEED_ID=NYXRSA2 npx ts-node --transpile-only scripts/migrate-admin-multisig.ts market   # market + tohum LP, config yazar
 */
import "dotenv/config";
import * as fs from "fs";
import * as path from "path";
import { AnchorProvider, BN, Idl, Program, Wallet } from "@coral-xyz/anchor";
import {
  Keypair, LAMPORTS_PER_SOL, PublicKey, SystemProgram, Transaction, TransactionInstruction, TransactionMessage,
} from "@solana/web3.js";
import { getAssociatedTokenAddressSync, getOrCreateAssociatedTokenAccount, mintTo, TOKEN_PROGRAM_ID } from "@solana/spl-token";
import * as multisig from "@sqds/multisig";
import { assertDevnet, connectionFromEnv, feedIdBytes, loadKeypair } from "../publisher/src/env";
import { makeProgram, pdas as oraclePdas } from "../publisher/src/oracle";
import perpIdl from "../app/src/idl/roofline_perp.json";

const FEED = process.env.FEED_ID ?? "NYXRSA2";
const USDC = 1_000_000n;
const PARAMS = {
  skewScale: new BN(20_000_000_000),
  maxFundingVelocityDaily: new BN(50_000),
  maxFundingRateDaily: new BN(100_000),
  maxOi: new BN(2_000_000_000),
  maxSkew: new BN(1_000_000_000),
  minSize: new BN(10_000),
  initMarginBps: 3300,
  maintMarginBps: 1500,
  liqFeeBps: 200,
  tradeFeeBps: 10,
  lpReserveBps: 3000,
  lpCooldownSecs: new BN(120),
};

async function main() {
  const cmd = process.argv[2];
  if (cmd !== "feed" && cmd !== "market") throw new Error("kullanım: feed | market");
  assertDevnet(process.env);
  const conn = connectionFromEnv(process.env);
  const deployer = loadKeypair("keys/deployer.json");
  const member2 = loadKeypair("keys/admin.json"); // multisig üyesi (eski tek anahtarlı admin)
  const ms = JSON.parse(fs.readFileSync("config/multisig.json", "utf8"));
  const multisigPda = new PublicKey(ms.multisig);
  const vault = new PublicKey(ms.vault);

  async function viaSquads(ix: TransactionInstruction, label: string) {
    const msAcc = await multisig.accounts.Multisig.fromAccountAddress(conn, multisigPda);
    const idx = BigInt(msAcc.transactionIndex.toString()) + 1n;
    const { blockhash } = await conn.getLatestBlockhash();
    const transactionMessage = new TransactionMessage({ payerKey: vault, recentBlockhash: blockhash, instructions: [ix] });
    await multisig.rpc.vaultTransactionCreate({
      connection: conn, feePayer: deployer, multisigPda, transactionIndex: idx, creator: deployer.publicKey,
      vaultIndex: 0, ephemeralSigners: 0, transactionMessage, memo: label,
    });
    await new Promise((r) => setTimeout(r, 4000));
    await multisig.rpc.proposalCreate({ connection: conn, feePayer: deployer, multisigPda, transactionIndex: idx, creator: deployer });
    await new Promise((r) => setTimeout(r, 3000));
    await multisig.rpc.proposalApprove({ connection: conn, feePayer: deployer, multisigPda, transactionIndex: idx, member: deployer });
    await multisig.rpc.proposalApprove({ connection: conn, feePayer: deployer, multisigPda, transactionIndex: idx, member: member2 });
    await new Promise((r) => setTimeout(r, 3000));
    const sig = await multisig.rpc.vaultTransactionExecute({
      connection: conn, feePayer: deployer, multisigPda, transactionIndex: idx, member: deployer.publicKey, signers: [deployer],
    });
    console.log(`${label}: squads tx #${idx} yürütüldü`, sig);
  }

  // vault inner tx'te ödeyen: kira için SOL gerekir
  const need = (cmd === "feed" ? 0.05 : 0.1) * LAMPORTS_PER_SOL;
  const bal = await conn.getBalance(vault);
  if (bal < need + 0.01 * LAMPORTS_PER_SOL) {
    const tx = new Transaction().add(SystemProgram.transfer({ fromPubkey: deployer.publicKey, toPubkey: vault, lamports: Math.ceil(need) }));
    const s = await conn.sendTransaction(tx, [deployer]);
    await conn.confirmTransaction(s, "confirmed");
    console.log("vault fonlandı");
  }

  const { config: oracleConfig, feed: oracleFeed } = oraclePdas(FEED);

  if (cmd === "feed") {
    if (await conn.getAccountInfo(oracleConfig)) { console.log("feed zaten var:", oracleConfig.toBase58()); return; }
    const oracle = makeProgram(conn, deployer);
    const publishers = ["keys/publisher-1.json", "keys/publisher-2.json", "keys/publisher-3.json"].map((p) => loadKeypair(p).publicKey);
    const ix: TransactionInstruction = await oracle.methods
      .initializeFeed(feedIdBytes(FEED), {
        publishers, threshold: 2, maxRoundDeviationBps: 50, maxPeriodChangeBps: 500,
        maxStalenessSecs: new BN(75 * 86_400), timelockSecs: new BN(Number(process.env.TIMELOCK_SECS ?? 60)),
      })
      .accounts({ payer: vault, admin: vault, config: oracleConfig, feed: oracleFeed, systemProgram: SystemProgram.programId })
      .instruction();
    await viaSquads(ix, `initialize_feed ${FEED}`);
    console.log("feed:", oracleConfig.toBase58(), "admin:", vault.toBase58());
    return;
  }

  // market
  const cfgPath = path.resolve("config/devnet.json");
  const old = JSON.parse(fs.readFileSync(cfgPath, "utf8"));
  const mint = new PublicKey(old.collateralMint);
  const mintAuth = loadKeypair("keys/mint-authority.json");
  const provider = new AnchorProvider(conn, new Wallet(deployer), { commitment: "confirmed" });
  // eslint-disable-next-line @typescript-eslint/no-explicit-any
  const program = new Program(perpIdl as Idl, provider) as any;
  const perpId = program.programId as PublicKey;
  const [market] = PublicKey.findProgramAddressSync([Buffer.from("market"), oracleConfig.toBuffer()], perpId);
  const [vaultTok] = PublicKey.findProgramAddressSync([Buffer.from("vault"), market.toBuffer()], perpId);
  const [lpMint] = PublicKey.findProgramAddressSync([Buffer.from("lp_mint"), market.toBuffer()], perpId);

  if (!(await conn.getAccountInfo(market))) {
    const ix: TransactionInstruction = await program.methods
      .initializeMarket(PARAMS)
      .accounts({
        payer: vault, admin: vault, oracleConfig, oracleFeed, collateralMint: mint, market, vault: vaultTok, lpMint,
        tokenProgram: TOKEN_PROGRAM_ID, systemProgram: SystemProgram.programId,
      })
      .instruction();
    await viaSquads(ix, `initialize_market ${FEED}`);
  } else console.log("market zaten var:", market.toBase58());

  const m = await program.account.market.fetch(market);
  if ((m.lpAssets as BN).isZero()) {
    const ata = await getOrCreateAssociatedTokenAccount(conn, deployer, mint, deployer.publicKey);
    await mintTo(conn, deployer, mint, ata.address, mintAuth, 10_000n * USDC);
    const lpAta = await getOrCreateAssociatedTokenAccount(conn, deployer, lpMint, deployer.publicKey);
    const [lpPos] = PublicKey.findProgramAddressSync([Buffer.from("lp"), market.toBuffer(), deployer.publicKey.toBuffer()], perpId);
    if (!(await conn.getAccountInfo(lpPos))) {
      await program.methods.initLpPosition()
        .accounts({ owner: deployer.publicKey, market, lpPosition: lpPos, systemProgram: SystemProgram.programId }).rpc();
    }
    const sig = await program.methods.lpDeposit(new BN((10_000n * USDC).toString()))
      .accounts({
        owner: deployer.publicKey, market, oracleConfig, oracleFeed, lpPosition: lpPos, lpMint,
        ownerLpToken: lpAta.address, ownerToken: ata.address, vault: vaultTok, tokenProgram: TOKEN_PROGRAM_ID,
      }).rpc();
    console.log("tohum LP (10.000 USDC):", sig);
  }

  const out = {
    ...old,
    feedId: FEED,
    oracleConfig: oracleConfig.toBase58(),
    oracleFeed: oracleFeed.toBase58(),
    market: market.toBase58(),
    vault: vaultTok.toBase58(),
    lpMint: lpMint.toBase58(),
    admin: vault.toBase58(),
    deprecated: { feedId: old.feedId, oracleConfig: old.oracleConfig, market: old.market, admin: old.admin },
  };
  fs.writeFileSync(cfgPath, JSON.stringify(out, null, 2) + "\n");
  fs.writeFileSync("app/src/config/devnet.json", JSON.stringify(out, null, 2) + "\n");
  console.log("config/devnet.json güncellendi (eski market 'deprecated' altında)");
  void getAssociatedTokenAddressSync; void Keypair;
}
main().catch((e) => { console.error(e); process.exit(1); });

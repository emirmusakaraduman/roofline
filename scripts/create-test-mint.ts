/**
 * Creates the Roofline devnet test collateral mint (SPL Token, 6 decimals, NOT Token-2022).
 * Devnet only. The mint authority keypair is written to MINT_AUTHORITY_KEYPAIR_PATH
 * (keep it outside the repo; `keys/` is gitignored as a fallback).
 *
 * Usage: npx ts-node scripts/create-test-mint.ts
 */
import "dotenv/config";
import * as fs from "fs";
import * as path from "path";
import { Connection, Keypair, LAMPORTS_PER_SOL } from "@solana/web3.js";
import { createMint, TOKEN_PROGRAM_ID } from "@solana/spl-token";

const DECIMALS = 6;

async function main() {
  const cluster = process.env.SOLANA_CLUSTER ?? "devnet";
  if (cluster !== "devnet") {
    throw new Error(`Refusing to run on cluster "${cluster}": devnet only.`);
  }
  const rpc = process.env.SOLANA_RPC_URL ?? "https://api.devnet.solana.com";
  const conn = new Connection(rpc, "confirmed");

  const authPath = path.resolve(process.env.MINT_AUTHORITY_KEYPAIR_PATH ?? "keys/mint-authority.json");
  let authority: Keypair;
  if (fs.existsSync(authPath)) {
    authority = Keypair.fromSecretKey(Uint8Array.from(JSON.parse(fs.readFileSync(authPath, "utf8"))));
  } else {
    fs.mkdirSync(path.dirname(authPath), { recursive: true });
    authority = Keypair.generate();
    fs.writeFileSync(authPath, JSON.stringify(Array.from(authority.secretKey)), { mode: 0o600 });
    console.log("Generated mint authority keypair at", authPath);
  }

  const bal = await conn.getBalance(authority.publicKey);
  if (bal < 0.05 * LAMPORTS_PER_SOL) {
    console.log("Requesting devnet airdrop...");
    const sig = await conn.requestAirdrop(authority.publicKey, 1 * LAMPORTS_PER_SOL);
    await conn.confirmTransaction(sig, "confirmed");
  }

  const mint = await createMint(conn, authority, authority.publicKey, null, DECIMALS, undefined, undefined, TOKEN_PROGRAM_ID);
  console.log("Test USDC mint:", mint.toBase58());
  console.log("Set TEST_USDC_MINT=" + mint.toBase58() + " in your .env");
}

main().catch((e) => {
  console.error(e);
  process.exit(1);
});

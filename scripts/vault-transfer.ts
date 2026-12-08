/**
 * Squads vault'undan (2-of-3) SOL transferi. Yalnızca devnet. Tampon kirası geri dönüşleri vault'ta birikir;
 * deployer'ın yeni tampon yazması için gerekirse buradan geri aktarılır.
 *   npx ts-node --transpile-only scripts/vault-transfer.ts <HEDEF> <SOL>
 */
import "dotenv/config";
import * as fs from "fs";
import { LAMPORTS_PER_SOL, PublicKey, SystemProgram, TransactionMessage } from "@solana/web3.js";
import * as multisig from "@sqds/multisig";
import { assertDevnet, connectionFromEnv, loadKeypair } from "../publisher/src/env";

async function main() {
  const [to, sol] = process.argv.slice(2);
  if (!to || !sol) throw new Error("kullanım: <HEDEF> <SOL>");
  assertDevnet(process.env);
  const conn = connectionFromEnv(process.env);
  const deployer = loadKeypair("keys/deployer.json");
  const member2 = loadKeypair("keys/admin.json");
  const ms = JSON.parse(fs.readFileSync("config/multisig.json", "utf8"));
  const multisigPda = new PublicKey(ms.multisig);
  const vault = new PublicKey(ms.vault);
  const ix = SystemProgram.transfer({ fromPubkey: vault, toPubkey: new PublicKey(to), lamports: Math.round(Number(sol) * LAMPORTS_PER_SOL) });
  const msAcc = await multisig.accounts.Multisig.fromAccountAddress(conn, multisigPda);
  const idx = BigInt(msAcc.transactionIndex.toString()) + 1n;
  const { blockhash } = await conn.getLatestBlockhash();
  const transactionMessage = new TransactionMessage({ payerKey: vault, recentBlockhash: blockhash, instructions: [ix] });
  await multisig.rpc.vaultTransactionCreate({ connection: conn, feePayer: deployer, multisigPda, transactionIndex: idx, creator: deployer.publicKey, vaultIndex: 0, ephemeralSigners: 0, transactionMessage, memo: "transfer" });
  await new Promise((r) => setTimeout(r, 4000));
  await multisig.rpc.proposalCreate({ connection: conn, feePayer: deployer, multisigPda, transactionIndex: idx, creator: deployer });
  await new Promise((r) => setTimeout(r, 3000));
  await multisig.rpc.proposalApprove({ connection: conn, feePayer: deployer, multisigPda, transactionIndex: idx, member: deployer });
  await multisig.rpc.proposalApprove({ connection: conn, feePayer: deployer, multisigPda, transactionIndex: idx, member: member2 });
  await new Promise((r) => setTimeout(r, 3000));
  const sig = await multisig.rpc.vaultTransactionExecute({ connection: conn, feePayer: deployer, multisigPda, transactionIndex: idx, member: deployer.publicKey, signers: [deployer] });
  console.log(`vault → ${to}: ${sol} SOL, squads tx #${idx}`, sig);
}
main().catch((e) => { console.error(e.message ?? e); process.exit(1); });

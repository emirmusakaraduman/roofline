/**
 * Bir programı Squads vault'u (2-of-3) üzerinden yükseltir. Yalnızca devnet.
 * Önce tampon yazılıp tampon yetkisi vault'a verilmiş olmalı:
 *   solana program write-buffer target/deploy-v3/<p>.so --url devnet -k keys/deployer.json
 *   solana program set-buffer-authority <BUFFER> --new-buffer-authority <VAULT> --url devnet -k keys/deployer.json
 *
 *   npx ts-node --transpile-only scripts/upgrade-via-squads.ts <PROGRAM_ID> <BUFFER>
 */
import "dotenv/config";
import * as fs from "fs";
import {
  PublicKey, SYSVAR_CLOCK_PUBKEY, SYSVAR_RENT_PUBKEY, TransactionInstruction, TransactionMessage,
} from "@solana/web3.js";
import * as multisig from "@sqds/multisig";
import { assertDevnet, connectionFromEnv, loadKeypair } from "../publisher/src/env";

const LOADER = new PublicKey("BPFLoaderUpgradeab1e11111111111111111111111");

async function main() {
  const [programArg, bufferArg] = process.argv.slice(2);
  if (!programArg || !bufferArg) throw new Error("kullanım: <PROGRAM_ID> <BUFFER>");
  assertDevnet(process.env);
  const conn = connectionFromEnv(process.env);
  const deployer = loadKeypair("keys/deployer.json");
  const member2 = loadKeypair("keys/admin.json");
  const ms = JSON.parse(fs.readFileSync("config/multisig.json", "utf8"));
  const multisigPda = new PublicKey(ms.multisig);
  const vault = new PublicKey(ms.vault);
  const program = new PublicKey(programArg);
  const buffer = new PublicKey(bufferArg);
  const [programData] = PublicKey.findProgramAddressSync([program.toBuffer()], LOADER);

  // BPFLoaderUpgradeable::Upgrade = 3 (u32 LE)
  const ix = new TransactionInstruction({
    programId: LOADER,
    data: Buffer.from([3, 0, 0, 0]),
    keys: [
      { pubkey: programData, isSigner: false, isWritable: true },
      { pubkey: program, isSigner: false, isWritable: true },
      { pubkey: buffer, isSigner: false, isWritable: true },
      { pubkey: vault, isSigner: false, isWritable: true }, // spill: tampon kirası vault'a döner
      { pubkey: SYSVAR_RENT_PUBKEY, isSigner: false, isWritable: false },
      { pubkey: SYSVAR_CLOCK_PUBKEY, isSigner: false, isWritable: false },
      { pubkey: vault, isSigner: true, isWritable: false }, // upgrade authority
    ],
  });

  const msAcc = await multisig.accounts.Multisig.fromAccountAddress(conn, multisigPda);
  const idx = BigInt(msAcc.transactionIndex.toString()) + 1n;
  const { blockhash } = await conn.getLatestBlockhash();
  const transactionMessage = new TransactionMessage({ payerKey: vault, recentBlockhash: blockhash, instructions: [ix] });
  const label = `upgrade ${program.toBase58().slice(0, 6)}`;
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
main().catch((e) => { console.error(e.message ?? e); process.exit(1); });

/**
 * Creates the oracle feed on devnet. Admin must sign (single key on devnet; a multisig vault in
 * any serious deployment — see PROGRESS.md). Publishers are read from keypair files.
 *
 *   npx ts-node scripts/init-feed.ts
 * Env: SOLANA_RPC_URL, FEED_ID, ADMIN_KEYPAIR_PATH, PAYER_KEYPAIR_PATH,
 *      PUBLISHER_KEYPAIR_PATHS (comma separated), THRESHOLD, TIMELOCK_SECS
 */
import "dotenv/config";
import { BN } from "@coral-xyz/anchor";
import { SystemProgram } from "@solana/web3.js";
import { connectionFromEnv, feedIdBytes, loadKeypair } from "../publisher/src/env";
import { makeProgram, pdas } from "../publisher/src/oracle";

async function main() {
  const env = process.env;
  const conn = connectionFromEnv(env);
  const feedName = env.FEED_ID ?? "NYXRSA";
  const admin = loadKeypair(env.ADMIN_KEYPAIR_PATH ?? "keys/admin.json");
  const payer = loadKeypair(env.PAYER_KEYPAIR_PATH ?? "keys/deployer.json");
  const pubPaths = (env.PUBLISHER_KEYPAIR_PATHS ?? "keys/publisher-1.json,keys/publisher-2.json,keys/publisher-3.json")
    .split(",")
    .map((s) => s.trim());
  const publishers = pubPaths.map((p) => loadKeypair(p).publicKey);
  const threshold = Number(env.THRESHOLD ?? 2);

  const program = makeProgram(conn, payer);
  const { config, feed } = pdas(feedName);
  if (await conn.getAccountInfo(config)) {
    console.log("feed already initialized:", config.toBase58());
    return;
  }
  const sig = await program.methods
    .initializeFeed(feedIdBytes(feedName), {
      publishers,
      threshold,
      maxRoundDeviationBps: 50,
      maxPeriodChangeBps: 500,
      maxStalenessSecs: new BN(75 * 86_400),
      timelockSecs: new BN(Number(env.TIMELOCK_SECS ?? 60)),
    })
    .accounts({ payer: payer.publicKey, admin: admin.publicKey, config, feed, systemProgram: SystemProgram.programId })
    .signers([admin])
    .rpc();
  console.log("initialized feed", feedName, "config", config.toBase58(), "feed", feed.toBase58(), "tx", sig);
}

main().catch((e) => {
  console.error(e);
  process.exit(1);
});

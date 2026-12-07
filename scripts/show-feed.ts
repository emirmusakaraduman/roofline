/** Prints the on-chain oracle feed + config (read-only). npx ts-node scripts/show-feed.ts */
import "dotenv/config";
import { Keypair } from "@solana/web3.js";
import { connectionFromEnv } from "../publisher/src/env";
import { formatFixed } from "../publisher/src/fixed";
import { makeProgram, pdas } from "../publisher/src/oracle";

async function main() {
  const feedName = process.env.FEED_ID ?? "NYXRSA";
  const program = makeProgram(connectionFromEnv(process.env), Keypair.generate()); // read-only
  const { config, feed } = pdas(feedName);
  const f = await program.account.feedState.fetch(feed);
  const c = await program.account.oracleConfig.fetch(config);
  const now = Math.floor(Date.now() / 1000);
  console.log({
    feed: feed.toBase58(),
    config: config.toBase58(),
    period: f.period,
    value: formatFixed(BigInt(f.value.toString())),
    status: Object.keys(f.status)[0],
    publishedAt: new Date(f.publishedTs.toNumber() * 1000).toISOString(),
    ageSecs: now - f.publishedTs.toNumber(),
    threshold: c.threshold,
    publishers: c.publishers.map((p: { toBase58(): string }) => p.toBase58()),
    admin: c.admin.toBase58(),
    pending: c.pending,
  });
}
main().catch((e) => {
  console.error(e);
  process.exit(1);
});

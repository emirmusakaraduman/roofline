/**
 * Roofline oracle publisher. One process = one independent publisher with its own
 * API key and keypair. Run three of them (three env files) for the 2-of-3 demo.
 *
 *   ENV_FILE=.env.publisher1 npx ts-node publisher/src/index.ts [--loop]
 */
import * as dotenv from "dotenv";
import { assertDevnet, connectionFromEnv, loadKeypair } from "./env";
import { formatFixed } from "./fixed";
import { OracleClient } from "./oracle";
import { makeSource } from "./source";

async function runOnce(): Promise<void> {
  const env = process.env;
  assertDevnet(env);
  const keypairPath = env.PUBLISHER_KEYPAIR_PATH;
  if (!keypairPath) throw new Error("PUBLISHER_KEYPAIR_PATH is not set");
  const signer = loadKeypair(keypairPath);
  const feedName = env.FEED_ID ?? "NYXRSA";
  const source = makeSource(env.INDEX_SOURCE ?? "fred", env);

  const obs = await source.fetchLatest();
  console.log(`[${signer.publicKey.toBase58().slice(0, 6)}] ${source.name} ${feedName}: period ${obs.period} (${obs.date}) value ${formatFixed(obs.value)}`);

  const client = new OracleClient(connectionFromEnv(env), signer, feedName);
  const res = await client.publish(obs.period, obs.value);
  console.log(`[${signer.publicKey.toBase58().slice(0, 6)}] result:`, JSON.stringify(res));
}

async function main() {
  dotenv.config({ path: process.env.ENV_FILE ?? ".env" });
  const loop = process.argv.includes("--loop");
  const intervalMs = Number(process.env.POLL_INTERVAL_SECS ?? 3600) * 1000;
  let failures = 0;
  do {
    try {
      await runOnce();
      failures = 0;
    } catch (e) {
      failures += 1;
      console.error("publish failed:", (e as Error).message);
      if (!loop) process.exitCode = 1;
    }
    // Exponential backoff after consecutive failures (capped at 6x the normal interval).
    const wait = intervalMs * Math.min(2 ** Math.max(failures - 1, 0), 6);
    if (loop) await new Promise((r) => setTimeout(r, wait));
  } while (loop);
}

void main();

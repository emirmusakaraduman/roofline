// Roofline keeper: watches open positions and calls `liquidate` on those below maintenance margin.
// Devnet only. Usage:
//   npx ts-node --transpile-only keeper/src/index.ts [--once] [--dry-run] [--aggressive]
// Env: SOLANA_RPC_URL, KEEPER_KEYPAIR_PATH (default keys/keeper.json), POLL_INTERVAL_SECS (default 15)
import "dotenv/config";
import * as fs from "fs";
import { PublicKey } from "@solana/web3.js";
import { connectionFromEnv, loadKeypair } from "../../publisher/src/env";
import { Keeper, ScanReport } from "./keeper";

function log(msg: string) {
  console.log(`${new Date().toISOString()} ${msg}`);
}

function summarize(r: ScanReport): string {
  const c = (k: string) => r.outcomes.filter((o) => o.kind === k).length;
  return (
    `oracle=${r.oracle?.status} index=${r.oracle?.index} open=${r.scanned} simulated=${r.checked} ` +
    `liquidated=${c("liquidated")} would=${c("would-liquidate")} healthy=${c("not-liquidatable")} ` +
    `skipped=${c("skipped")} failed=${c("failed")}`
  );
}

async function main() {
  const args = new Set(process.argv.slice(2));
  const conn = connectionFromEnv(process.env); // refuses anything but devnet
  const signer = loadKeypair(process.env.KEEPER_KEYPAIR_PATH ?? "keys/keeper.json");
  const cfgJson = JSON.parse(fs.readFileSync("config/devnet.json", "utf8"));
  const keeper = new Keeper(conn, signer, {
    perpProgram: new PublicKey(cfgJson.perpProgram),
    oracleProgram: new PublicKey(cfgJson.oracleProgram),
    market: new PublicKey(cfgJson.market),
    checkFactor: args.has("--aggressive") ? 1_000_000n : 2n,
    dryRun: args.has("--dry-run"),
  });
  await keeper.init();
  log(`keeper ${signer.publicKey.toBase58()} market ${cfgJson.market}${args.has("--dry-run") ? " (dry-run)" : ""}`);

  const intervalMs = Number(process.env.POLL_INTERVAL_SECS ?? 15) * 1000;
  let failures = 0;
  do {
    try {
      const r = await keeper.scan();
      failures = 0;
      log(summarize(r));
      for (const o of r.outcomes) {
        if (o.kind === "liquidated") log(`LIQUIDATED ${o.owner} reward=${o.reward} sig=${o.signature}`);
        else if (o.kind === "would-liquidate") log(`WOULD LIQUIDATE ${o.owner}`);
        else if (o.kind === "failed") log(`failed ${o.owner}: ${o.error}`);
      }
    } catch (e) {
      failures++;
      log(`scan failed: ${(e as Error).message.slice(0, 160)}`);
    }
    if (args.has("--once")) break;
    await new Promise((r) => setTimeout(r, intervalMs * Math.min(2 ** Math.max(failures - 1, 0), 6)));
  } while (true);
}

void main();

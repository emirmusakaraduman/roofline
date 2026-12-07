import * as fs from "fs";
import * as path from "path";
import { Connection, Keypair } from "@solana/web3.js";

/** Hard guard: this project talks to devnet only. */
export function assertDevnet(env: NodeJS.ProcessEnv): string {
  const cluster = env.SOLANA_CLUSTER ?? "devnet";
  const rpc = env.SOLANA_RPC_URL ?? "https://api.devnet.solana.com";
  if (cluster !== "devnet") throw new Error(`refusing cluster "${cluster}": devnet only`);
  if (/mainnet|testnet/i.test(rpc)) throw new Error(`refusing RPC "${rpc}": devnet only`);
  return rpc;
}

export function connectionFromEnv(env: NodeJS.ProcessEnv): Connection {
  return new Connection(assertDevnet(env), "confirmed");
}

export function loadKeypair(p: string): Keypair {
  const abs = path.resolve(p);
  const raw = JSON.parse(fs.readFileSync(abs, "utf8")) as number[];
  return Keypair.fromSecretKey(Uint8Array.from(raw));
}

/** feed id = utf8 bytes padded with zeros to 16. */
export function feedIdBytes(name: string): number[] {
  const b = Buffer.from(name, "utf8");
  if (b.length === 0 || b.length > 16) throw new Error("FEED_ID must be 1..16 bytes");
  const out = Buffer.alloc(16);
  b.copy(out);
  return [...out];
}

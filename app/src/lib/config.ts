import { PublicKey } from "@solana/web3.js";
import cfg from "@/config/devnet.json";

export const CONFIG = cfg;
export const RPC_URL = process.env.NEXT_PUBLIC_RPC_URL ?? "https://api.devnet.solana.com";
if (/mainnet|testnet/i.test(RPC_URL)) throw new Error("Yalnızca devnet RPC'si desteklenir");

export const KEYS = {
  oracleProgram: new PublicKey(cfg.oracleProgram),
  perpProgram: new PublicKey(cfg.perpProgram),
  oracleConfig: new PublicKey(cfg.oracleConfig),
  oracleFeed: new PublicKey(cfg.oracleFeed),
  mint: new PublicKey(cfg.collateralMint),
  market: new PublicKey(cfg.market),
  vault: new PublicKey(cfg.vault),
  lpMint: new PublicKey(cfg.lpMint),
};
export const FAUCET_AMOUNT_USDC = 1000;
export const explorerTx = (sig: string) => `https://explorer.solana.com/tx/${sig}?cluster=devnet`;
export const explorerAddr = (a: string) => `https://explorer.solana.com/address/${a}?cluster=devnet`;

"use client";
import { createContext, ReactNode, useCallback, useContext, useEffect, useRef, useState } from "react";
import { useConnection, useWallet } from "@solana/wallet-adapter-react";
import { Transaction, TransactionInstruction } from "@solana/web3.js";
import { loadSnapshot, Snapshot } from "./chain";
import { explorerTx } from "./config";

interface Ctx {
  snap: Snapshot | null;
  error: string | null;
  refresh: () => Promise<void>;
  send: (label: string, build: () => Promise<TransactionInstruction[]>) => Promise<string | null>;
  busy: boolean;
  toast: { kind: "ok" | "err"; text: string; href?: string } | null;
  clearToast: () => void;
}
const C = createContext<Ctx>(null as unknown as Ctx);
export const useRoofline = () => useContext(C);

export function RooflineProvider({ children }: { children: ReactNode }) {
  const { connection } = useConnection();
  const { publicKey, sendTransaction } = useWallet();
  const [snap, setSnap] = useState<Snapshot | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);
  const [toast, setToast] = useState<Ctx["toast"]>(null);
  const alive = useRef(true);

  const refresh = useCallback(async () => {
    try {
      const s = await loadSnapshot(connection, publicKey);
      if (alive.current) { setSnap(s); setError(null); }
    } catch (e) {
      if (alive.current) setError((e as Error).message);
    }
  }, [connection, publicKey]);

  useEffect(() => {
    alive.current = true;
    refresh();
    const t = setInterval(() => { if (!document.hidden) refresh(); }, 15000);
    return () => { alive.current = false; clearInterval(t); };
  }, [refresh]);

  const send = useCallback(
    async (label: string, build: () => Promise<TransactionInstruction[]>) => {
      if (!publicKey) { setToast({ kind: "err", text: "Önce cüzdanı bağlayın" }); return null; }
      setBusy(true);
      setToast(null);
      try {
        const ixs = await build();
        const tx = new Transaction().add(...ixs);
        const sig = await sendTransaction(tx, connection);
        const bh = await connection.getLatestBlockhash();
        await connection.confirmTransaction({ signature: sig, ...bh }, "confirmed");
        setToast({ kind: "ok", text: `${label} tamamlandı`, href: explorerTx(sig) });
        await refresh();
        return sig;
      } catch (e) {
        setToast({ kind: "err", text: `${label} başarısız: ${friendly(e)}` });
        return null;
      } finally {
        setBusy(false);
      }
    },
    [connection, publicKey, sendTransaction, refresh],
  );

  return <C.Provider value={{ snap, error, refresh, send, busy, toast, clearToast: () => setToast(null) }}>{children}</C.Provider>;
}

const ERR: Record<string, string> = {
  Paused: "Piyasa duraklatıldı", OracleNotActive: "Oracle aktif değil", InitialMarginViolated: "Başlangıç teminatı yetersiz",
  MaintenanceMarginViolated: "Bakım teminatı yetersiz", MaxOiExceeded: "Açık pozisyon limiti aşıldı", MaxSkewExceeded: "Skew limiti aşıldı",
  CooldownActive: "LP bekleme süresi dolmadı", LpReserveViolated: "Havuz rezervi yetersiz", InsufficientCollateral: "Teminat yetersiz",
  BelowMinSize: "İşlem boyutu çok küçük", FirstDepositTooSmall: "İlk LP yatırımı en az 1 USDC olmalı", NotLiquidatable: "Pozisyon tasfiye edilebilir değil",
};
function friendly(e: unknown): string {
  const msg = (e as Error)?.message ?? String(e);
  for (const k of Object.keys(ERR)) if (msg.includes(k)) return ERR[k];
  if (/reject|denied|cancel/i.test(msg)) return "İşlem cüzdanda reddedildi";
  if (/insufficient funds|0x1\b/i.test(msg)) return "Bakiye yetersiz (SOL ücreti veya USDC)";
  return msg.slice(0, 160);
}

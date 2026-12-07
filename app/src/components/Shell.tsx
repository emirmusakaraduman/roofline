"use client";
import Link from "next/link";
import { usePathname } from "next/navigation";
import { ReactNode, useState } from "react";
import { useWallet } from "@solana/wallet-adapter-react";
import WalletButton from "@/components/WalletButton";
import { useRoofline } from "@/lib/useRoofline";
import { FAUCET_AMOUNT_USDC, explorerTx } from "@/lib/config";

const NAV = [
  { href: "/", label: "İşlem" },
  { href: "/liquidity", label: "Likidite" },
  { href: "/oracle", label: "Oracle" },
];
const STATUS: Record<string, string> = { active: "Oracle aktif", stale: "Oracle bayat", halted: "Oracle durduruldu" };

export default function Shell({ children }: { children: ReactNode }) {
  const path = usePathname();
  const { publicKey } = useWallet();
  const { snap, toast, clearToast, refresh } = useRoofline();
  const [faucetBusy, setFaucetBusy] = useState(false);
  const [faucetMsg, setFaucetMsg] = useState<string | null>(null);

  async function faucet() {
    if (!publicKey) return;
    setFaucetBusy(true);
    setFaucetMsg(null);
    try {
      const r = await fetch("/api/faucet", { method: "POST", headers: { "content-type": "application/json" }, body: JSON.stringify({ wallet: publicKey.toBase58() }) });
      const j = await r.json();
      if (!r.ok) throw new Error(j.error ?? "Faucet hatası");
      setFaucetMsg(`+${FAUCET_AMOUNT_USDC} test USDC`);
      await refresh();
      setTimeout(() => setFaucetMsg(null), 6000);
      void explorerTx;
    } catch (e) {
      setFaucetMsg((e as Error).message);
    } finally {
      setFaucetBusy(false);
    }
  }

  return (
    <>
      <div className="warn" role="note">
        <b>Denetlenmemiş — yalnızca devnet, gerçek para değil.</b> Bu yazılım bağımsız denetimden geçmedi; test USDC&apos;nin değeri yoktur.
      </div>
      <header className="top">
        <Link href="/" className="brand" aria-label="Roofline ana sayfa">
          <svg width="26" height="22" viewBox="0 0 26 22" aria-hidden="true">
            <path d="M1 20 V11 L7 11 V6 L13 6 V2 L19 2 V8 L25 8 V20 Z" fill="none" stroke="#f3b94e" strokeWidth="1.8" strokeLinejoin="round" />
            <path d="M9 14h2M15 11h2M20 14h2M9 17h2M15 15h2" stroke="#f3b94e" strokeWidth="1.6" strokeLinecap="round" opacity=".7" />
          </svg>
          roofline
        </Link>
        <nav className="nav" aria-label="Sayfalar">
          {NAV.map((n) => (
            <Link key={n.href} href={n.href} className={path === n.href ? "on" : ""}>{n.label}</Link>
          ))}
        </nav>
        <div className="spacer" />
        {snap && (
          <span className="pill" title="Zincirdeki endeks beslemesinin durumu">
            <span className={`dot ${snap.status}`} />{STATUS[snap.status]}
          </span>
        )}
        {publicKey && (
          <button className="btn ghost sm" onClick={faucet} disabled={faucetBusy} title="Yalnızca projenin devnet test USDC mint'i">
            {faucetBusy ? "Basılıyor…" : `Test USDC al (${FAUCET_AMOUNT_USDC})`}
          </button>
        )}
        {faucetMsg && <span className="hint" role="status">{faucetMsg}</span>}
        <WalletButton>{publicKey ? undefined : "Cüzdan bağla"}</WalletButton>
      </header>
      <main>{children}</main>
      {toast && (
        <div className={`toast ${toast.kind}`} role="status">
          <div>{toast.text}{toast.href && <> · <a href={toast.href} target="_blank" rel="noreferrer">Explorer&apos;da gör</a></>}</div>
          <button onClick={clearToast} aria-label="Kapat">×</button>
        </div>
      )}
    </>
  );
}

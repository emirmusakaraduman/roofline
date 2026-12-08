"use client";
import Link from "next/link";
import { usePathname } from "next/navigation";
import { ReactNode, useState } from "react";
import { Activity, BarChart3, Info, Landmark, Menu } from "lucide-react";
import { useWallet } from "@solana/wallet-adapter-react";
import WalletButton from "@/components/WalletButton";
import { useRoofline } from "@/lib/useRoofline";
import { FAUCET_AMOUNT_USDC, explorerTx } from "@/lib/config";
import { dur, periodLabel } from "@/lib/format";

const NAV = [
  { href: "/", label: "İşlem", Icon: BarChart3 },
  { href: "/liquidity", label: "Likidite", Icon: Landmark },
  { href: "/oracle", label: "Oracle", Icon: Activity },
];
const STATUS: Record<string, string> = { active: "Oracle aktif", stale: "Oracle bayat", halted: "Oracle durduruldu" };

export default function Shell({ children }: { children: ReactNode }) {
  const path = usePathname();
  const { publicKey } = useWallet();
  const { snap, toast, clearToast, refresh } = useRoofline();
  const [faucetBusy, setFaucetBusy] = useState(false);
  const [faucetMsg, setFaucetMsg] = useState<string | null>(null);
  const [menu, setMenu] = useState(false);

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
      <header className="top">
        <button className="mobile-menu" onClick={() => setMenu(!menu)} aria-label="Menüyü aç/kapat"><Menu size={20} /></button>
        <Link href="/" className="brand" aria-label="Roofline ana sayfa">
          <svg viewBox="0 0 42 32" aria-hidden="true"><path d="M3 27 20.5 6 39 27M11 27h20M17 18l4-5 5 6M26 27v-7" /></svg>
          Roofline
        </Link>
        <div className="top-divider" />
        <nav className={`nav ${menu ? "open" : ""}`} aria-label="Sayfalar">
          {NAV.map(({ href, label, Icon }) => (
            <Link key={href} href={href} className={path === href ? "on" : ""} onClick={() => setMenu(false)}><Icon size={16} />{label}</Link>
          ))}
        </nav>
        <div className="spacer" />
        <div className="top-actions">
          {publicKey && (
            <button className="btn ghost sm" onClick={faucet} disabled={faucetBusy} title="Yalnızca projenin devnet test USDC mint'i">
              {faucetBusy ? "Basılıyor…" : `Test USDC al (${FAUCET_AMOUNT_USDC})`}
            </button>
          )}
          {faucetMsg && <span className="hint" role="status">{faucetMsg}</span>}
          <span className="network-pill"><i />YALNIZCA DEVNET</span>
          <WalletButton>{publicKey ? undefined : "Cüzdan bağla"}</WalletButton>
        </div>
      </header>
      <main>
        {children}
        <section className="oracle-status panel" aria-label="Oracle durumu">
          <div className="status-left"><span className={`dot ${snap?.status ?? ""}`} /><span>Oracle durumu: <strong className={snap?.status === "active" ? "positive" : snap ? "negative" : ""}>{snap ? STATUS[snap.status].replace("Oracle ", "").toUpperCase() : "…"}</strong></span></div>
          <div><span className="muted">Son dönem:</span> <strong>{snap ? periodLabel(snap.oracle.period) : "—"}</strong></div>
          <div><span className="muted">Yayınlandı:</span> <strong>{snap ? `${dur(Math.max(0, snap.chainNow - snap.oracle.publishedTs))} önce` : "—"}</strong></div>
          <div><span className="muted">Yayıncı eşiği:</span> <strong>{snap ? `${snap.oracle.threshold} / ${snap.oracle.publishers.length}` : "—"}</strong></div>
          <div className="warning-text"><Info size={15} /> Denetlenmemiş — yalnızca devnet, gerçek para değil</div>
        </section>
      </main>
      <footer className="footer">
        <span>© 2026 ROOFLINE</span>
        <span><span className="footer-dot" /> Solana Devnet</span>
        <span><Info size={13} /> Denetlenmemiş · Yalnızca devnet · Gerçek para yok. Test USDC&apos;nin değeri yoktur.</span>
      </footer>
      {toast && (
        <div className={`toast ${toast.kind}`} role="status">
          <div>{toast.text}{toast.href && <> · <a href={toast.href} target="_blank" rel="noreferrer">Explorer&apos;da gör</a></>}</div>
          <button onClick={clearToast} aria-label="Kapat">×</button>
        </div>
      )}
    </>
  );
}

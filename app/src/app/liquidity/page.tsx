"use client";
import { useEffect, useState } from "react";
import { useConnection, useWallet } from "@solana/wallet-adapter-react";
import { Landmark, Zap } from "lucide-react";
import WalletButton from "@/components/WalletButton";
import Skeleton from "@/components/Skeleton";
import { useRoofline } from "@/lib/useRoofline";
import { ixCreateAta, ixInitLp, ixLpDeposit, ixLpWithdraw } from "@/lib/chain";
import { KEYS } from "@/lib/config";
import { dur, fmt6, parse6, pct, usdc } from "@/lib/format";
import { lpMinReserve, mulDiv, notionalUp, poolValueForWithdraw, skewOf, traderUpnlScaled, SIZE_SCALE } from "@/lib/math";

export default function LiquidityPage() {
  const { connection } = useConnection();
  const { publicKey } = useWallet();
  const { snap, send, busy } = useRoofline();
  const [dep, setDep] = useState("");
  const [wd, setWd] = useState("");
  const [tick, setTick] = useState(0);
  const [tab, setTab] = useState<"dep" | "wd">("dep");
  useEffect(() => { const t = setInterval(() => setTick((x) => x + 1), 1000); return () => clearInterval(t); }, []);
  if (!snap) return <Skeleton label="Havuz yükleniyor…" />;

  const m = snap.market, idx = snap.oracle.value, active = snap.status === "active";
  void tick;
  const value = poolValueForWithdraw(m, idx);
  const sharePrice = snap.lpSupply > 0n ? (value * 1_000_000n) / snap.lpSupply : 1_000_000n; // atom/pay ×1e6
  const longN = notionalUp(m.longOi, idx), shortN = notionalUp(m.shortOi, idx);
  const net = notionalUp(skewOf(m) < 0n ? -skewOf(m) : skewOf(m), idx);
  const gross = longN + shortN;
  const upnl = traderUpnlScaled(m, idx) / SIZE_SCALE; // + = trader'lar önde (havuz geride)
  const reserve = lpMinReserve(m, idx);
  const util = m.lpAssets > 0n ? Number((net * 10_000n) / m.lpAssets) / 100 : 0;

  const u = snap.user;
  const myValue = u && snap.lpSupply > 0n ? mulDiv(u.lpShares, value, snap.lpSupply, false) : 0n;
  const nowTs = snap.chainNow + (Math.floor(Date.now() / 1000) - snap.fetchedAt);
  const unlock = u?.lp ? u.lp.lastDepositTs + Number(m.lpCooldownSecs) : 0;
  const wait = Math.max(0, unlock - nowTs);
  const depA = parse6(dep), wdA = parse6(wd);
  const firstDeposit = snap.lpSupply === 0n;
  const depErr = depA === null ? "" : snap.updatePending && (m.longOi !== 0n || m.shortOi !== 0n) ? "Oracle güncellemesi bekleniyor: LP işlemleri en çok 24 saat kilitli" : depA > (u?.usdc ?? 0n) ? "Cüzdandaki USDC yetersiz" : firstDeposit && depA < 1_000_000n ? "İlk LP yatırımı en az 1 USDC olmalı" : !active && (m.longOi !== 0n || m.shortOi !== 0n) ? "Oracle aktif değilken (açık pozisyon varken) yatırım yapılamaz" : "";
  const wdAmount = wdA !== null && snap.lpSupply > 0n ? mulDiv(wdA, value, snap.lpSupply, false) : 0n;
  const wdErr = wdA === null ? "" : snap.updatePending && (m.longOi !== 0n || m.shortOi !== 0n) ? "Oracle güncellemesi bekleniyor: LP işlemleri en çok 24 saat kilitli" : wdA > (u?.lpShares ?? 0n) ? "Payınızdan fazlasını çekemezsiniz" : wait > 0 ? `Bekleme süresi: ${dur(wait)}` : m.lpAssets - wdAmount < reserve ? "Havuz rezervi korunmalı: bu tutar çekilemez" : "";

  return (
    <>
      <span className="eyebrow">Roofline piyasaları</span>
      <h1>Likidite havuzu</h1>
      <p className="sub">Havuz, tüm long ve short pozisyonların karşı tarafıdır. Trader&apos;lar toplamda kaybederse havuz kazanır; kazanırsa havuz öder. Net skew arttıkça havuzun maruziyeti büyür.</p>

      <div className="ribbon">
        <div><div className="k">Havuz değeri</div><div className="v num amber">{usdc(value, 0)}</div></div>
        <div><div className="k">Pay fiyatı</div><div className="v num">{fmt6(sharePrice, 4)}<small>USDC</small></div></div>
        <div><div className="k">Net maruziyet</div><div className="v num">{usdc(net, 0)}</div></div>
        <div><div className="k">Kullanım (net / havuz)</div><div className="v num">{util.toFixed(1)}%</div></div>
        <div><div className="k">Trader K/Z (gerçekleşmemiş)</div><div className={`v num ${upnl > 0n ? "short" : upnl < 0n ? "long" : ""}`}>{usdc(upnl, 0)}</div></div>
      </div>

      <div className="grid g-2">
        <div className="panel">
          <div className="section-heading"><div className="heading-title"><span className="heading-icon"><Landmark size={19} /></span><h2>Havuz kullanımı</h2></div></div>
          <div className="k">Net maruziyet / havuz ({util.toFixed(1)}%)</div>
          <div className="gauge" style={{ margin: "6px 0 14px" }}><div style={{ width: `${Math.min(100, util)}%`, background: util > 60 ? "var(--warn)" : "var(--long)" }} /></div>
          <div className="rows num">
            <div><span>Long notional</span><span className="long">{usdc(longN, 0)}</span></div>
            <div><span>Short notional</span><span className="short">{usdc(shortN, 0)}</span></div>
            <div><span>Toplam notional</span><span>{usdc(gross, 0)}</span></div>
            <div><span>Trader teminatı (havuza ait değil)</span><span>{usdc(m.totalCollateral, 0)}</span></div>
            <div><span>Kasadaki toplam bakiye</span><span>{usdc(snap.vaultBalance, 0)}</span></div>
            <div><span>Çekimde korunan rezerv (%{Number(m.lpReserveBps) / 100})</span><span>{usdc(reserve, 0)}</span></div>
            <div><span>Çekim bekleme süresi</span><span>{dur(Number(m.lpCooldownSecs))}</span></div>
          </div>
          <p className="hint">Çekimler net skew notional&apos;inin %{Number(m.lpReserveBps) / 100}&apos;i kadar rezervi ve trader kârlarını karşılayacak şekilde sınırlanır. Havuz değeri, trader&apos;ların gerçekleşmemiş kârları düşülerek hesaplanır.</p>
        </div>

        <div className="panel">
          <div className="section-heading"><div className="heading-title"><span className="heading-icon"><Zap size={18} /></span><h2>Payım</h2></div></div>
          {!publicKey ? (
            <div className="empty">Likidite sağlamak için cüzdanı bağlayın.<div style={{ marginTop: 12 }}><WalletButton>Cüzdan bağla</WalletButton></div></div>
          ) : (
            <>
              <div className="kv" style={{ gridTemplateColumns: "repeat(3,1fr)" }}>
                <div><div className="k">LP payı</div><div className="v num">{fmt6(u?.lpShares ?? 0n, 2)}</div></div>
                <div><div className="k">Değeri</div><div className="v num">{usdc(myValue)}</div></div>
                <div><div className="k">Havuz payım</div><div className="v num">{snap.lpSupply > 0n ? pct((u?.lpShares ?? 0n), snap.lpSupply) : "—"}</div></div>
              </div>
              <div className="action-tabs" role="tablist" aria-label="İşlem türü">
                <button role="tab" aria-selected={tab === "dep"} className={tab === "dep" ? "selected" : ""} onClick={() => setTab("dep")}>Yatır</button>
                <button role="tab" aria-selected={tab === "wd"} className={tab === "wd" ? "selected" : ""} onClick={() => setTab("wd")}>Çek</button>
              </div>
              {tab === "dep" && <>
              <label className="f">
                <span>Yatır <span className="hint num">Cüzdan: {usdc(u?.usdc ?? 0n)}</span></span>
                <div className="inp"><input inputMode="decimal" placeholder="0,00" value={dep} onChange={(e) => setDep(e.target.value)} /><i>USDC</i></div>
              </label>
              <div className="err" role="alert">{depErr}</div>
              <button className="btn" disabled={busy || depA === null || depA === 0n || !!depErr} onClick={async () => {
                await send("LP yatırımı", async () => {
                  const ixs = [ixCreateAta(publicKey, publicKey, KEYS.lpMint)];
                  if (!u?.lp) ixs.push(await ixInitLp(connection, publicKey));
                  ixs.push(await ixLpDeposit(connection, publicKey, depA!));
                  return ixs;
                });
                setDep("");
              }}>{busy ? "Gönderiliyor…" : "Likidite yatır"}</button>
              </>}
              {tab === "wd" && <>
              <label className="f">
                <span>Çek (LP payı) <span className="hint num">≈ {usdc(wdAmount)}</span></span>
                <div className="inp"><input inputMode="decimal" placeholder="0,00" value={wd} onChange={(e) => setWd(e.target.value)} /><button className="chip" onClick={() => setWd(fmt6(u?.lpShares ?? 0n, 6).replace(/\./g, "").replace(",", "."))}>Tümü</button><i>pay</i></div>
              </label>
              <div className="err" role="alert">{wdErr || (u?.lp && wait > 0 ? `Yatırımdan sonra bekleme: ${dur(wait)} kaldı` : "")}</div>
              <button className="btn ghost" disabled={busy || wdA === null || wdA === 0n || !!wdErr || !u?.lp} onClick={async () => {
                await send("LP çekimi", async () => [ixCreateAta(publicKey, publicKey, KEYS.mint), await ixLpWithdraw(connection, publicKey, wdA!)]);
                setWd("");
              }}>{busy ? "Gönderiliyor…" : "Likidite çek"}</button>
              </>}
            </>
          )}
        </div>
      </div>
    </>
  );
}

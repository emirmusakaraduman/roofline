"use client";
import { useMemo, useState } from "react";
import { useWallet } from "@solana/wallet-adapter-react";
import { useConnection } from "@solana/wallet-adapter-react";
import { Activity, ArrowDownRight, ArrowUpRight, House, Wallet } from "lucide-react";
import WalletButton from "@/components/WalletButton";
import IndexChart from "@/components/IndexChart";
import Skeleton from "@/components/Skeleton";
import { useRoofline } from "@/lib/useRoofline";
import { ixClose, ixClosePositionAccount, ixCreateAta, ixDeposit, ixInitPosition, ixTrade, ixWithdraw } from "@/lib/chain";
import { KEYS } from "@/lib/config";
import { dur, fmt6, parse6, periodLabel, price, usdc, E6 } from "@/lib/format";
import { dailyRate6, equity, fundingOwed, liquidationPrice, markPrice, maintRequired, maxWithdrawable, notionalUp, pnl, previewTrade, projectFunding, skewOf } from "@/lib/math";

type Dir = "long" | "short";

export default function TradePage() {
  const { connection } = useConnection();
  const { publicKey } = useWallet();
  const { snap, error, send, busy } = useRoofline();
  const [dir, setDir] = useState<Dir>("short");
  const [sizeS, setSizeS] = useState("");
  const [collS, setCollS] = useState("");
  const [wdS, setWdS] = useState("");

  const view = useMemo(() => {
    if (!snap) return null;
    const m = snap.market;
    const index = snap.oracle.value;
    const now = BigInt(snap.chainNow + (Math.floor(Date.now() / 1000) - snap.fetchedAt));
    const f = projectFunding(m, snap.status === "active" ? now : m.lastFundingTs, index);
    const mark = index > 0n ? markPrice(index, m) : 0n;
    const pos = snap.user?.position ?? null;
    let owed = 0n;
    if (pos && pos.size !== 0n) owed = fundingOwed(pos.size, f.index, pos.lastFundingIndex);
    return { m, index, mark, rate: f.rate, owed, pos, active: snap.status === "active" };
  }, [snap]);

  if (error && !snap) return <div className="panel empty">Zincir verisi okunamadı: {error}</div>;
  if (!snap || !view) return <Skeleton label="Piyasa yükleniyor…" />;
  const { m, index, mark, rate, owed, pos, active } = view;
  const user = snap.user;
  const cur = pos ?? { size: 0n, entryPrice: 0n, collateral: 0n, lastFundingIndex: 0n };

  const sizeAbs = parse6(sizeS) ?? 0n;
  const coll = parse6(collS) ?? 0n;
  const delta = dir === "long" ? sizeAbs : -sizeAbs;
  const pv = previewTrade(m, { ...cur, collateral: cur.collateral - owed }, delta, coll, index, active, snap.updatePending);
  const walletShort = coll > (user?.usdc ?? 0n);
  const liqNow = pos && pos.size !== 0n ? liquidationPrice(m, { size: pos.size, entryPrice: pos.entryPrice, collateral: pos.collateral - owed }) : null;
  const upnl = pos && pos.size !== 0n ? pnl(pos.size, pos.entryPrice, index) : 0n;
  const eq = pos ? equity({ ...pos, collateral: pos.collateral - owed }, index) : 0n;
  const maint = pos && pos.size !== 0n ? maintRequired(pos, index, m) : 0n;
  const healthPct = pos && pos.size !== 0n && eq > 0n ? Math.min(100, Number((maint * 1000n) / (eq === 0n ? 1n : eq)) / 10) : 0;
  const maxWd = pos ? maxWithdrawable(m, { ...pos, collateral: pos.collateral - owed }, index) : 0n;

  function scenario(d: Dir) {
    setDir(d);
    const c = 300n * E6;
    setCollS("300");
    const target = (c * 2n * E6) / (index || 1n); // ~2x kaldıraç
    setSizeS(fmt6((target / 10_000n) * 10_000n, 2).replace(/\./g, "").replace(",", "."));
  }
  function setLev(l: bigint) {
    const total = (cur.collateral - owed + coll) > 0n ? cur.collateral - owed + coll : 0n;
    const target = (total * l * E6) / (index || 1n);
    const t = (target / 10_000n) * 10_000n;
    setSizeS(fmt6(t, 2).replace(/\./g, "").replace(",", "."));
  }

  async function openTrade() {
    if (!publicKey) return;
    await send("İşlem", async () => {
      const ixs = [];
      if (!pos) ixs.push(await ixInitPosition(connection, publicKey));
      if (coll > 0n) ixs.push(await ixDeposit(connection, publicKey, coll));
      ixs.push(await ixTrade(connection, publicKey, delta));
      return ixs;
    });
    setSizeS(""); setCollS("");
  }
  const noUsdcAta = user && user.usdc === 0n;

  return (
    <>
      <section className="market-strip panel">
        <div className="market-name"><div className="city-icon"><House size={29} /></div><div><h1>New York konut perpetual</h1><p>NY Metro · Case-Shiller, aylık endeks · ~2 ay gecikmeli</p></div></div>
        <div className="stat"><span>Endeks · {periodLabel(snap.oracle.period)}</span><strong>{price(index, 2)}</strong><small>Zincirdeki son dönem</small></div>
        <div className="stat"><span>Mark fiyat</span><strong>{price(mark, 2)}</strong><small className={mark >= index ? "positive" : "negative"}>{index > 0n ? `${mark >= index ? "+" : ""}${fmt6(((mark - index) * 10_000n) / index * 100n, 2)}% skew primi` : ""}</small></div>
        <div className="stat"><span>Funding / gün</span><strong className={rate > 0n ? "positive" : rate < 0n ? "negative" : ""}>{fmt6(dailyRate6(rate) * 100n, 3)}%</strong><small>{rate > 0n ? "long öder" : rate < 0n ? "short öder" : "—"}</small></div>
        <div className="stat"><span>Long / Short OI</span><strong>{fmt6(m.longOi, 0)} / {fmt6(m.shortOi, 0)}</strong><small>endeks birimi</small></div>
        <div className="stat"><span>Skew</span><strong className={skewOf(m) > 0n ? "positive" : skewOf(m) < 0n ? "negative" : ""}>{fmt6(skewOf(m), 1)}</strong><small>birim</small></div>
      </section>

      <div className="grid g-2" style={{ marginBottom: 16 }}>
        <button className={`scen s ${dir === "short" ? "on" : ""}`} onClick={() => scenario("short")}>
          <strong>Ev sahibiyim, korunmak istiyorum</strong>
          <span>Bölgede fiyatlar düşerse evinizin değer kaybını short pozisyonun kazancı dengeler.</span>
          <em className="short">Öneri: Short · ~2x kaldıraç, 300 USDC teminat</em>
        </button>
        <button className={`scen l ${dir === "long" ? "on" : ""}`} onClick={() => scenario("long")}>
          <strong>Ev için biriktiriyorum</strong>
          <span>Henüz giremediğiniz piyasada fiyatlar yükselirse long pozisyonun kazancı birikiminizi destekler.</span>
          <em className="long">Öneri: Long · ~2x kaldıraç, 300 USDC teminat</em>
        </button>
      </div>

      <div className="grid g-trade">
        <div className="grid">
          <div className="panel">
            <div className="section-heading"><div className="heading-title"><span className="heading-icon"><Activity size={19} /></span><h2>Endeks geçmişi ve mark fiyat</h2></div></div>
            <IndexChart onchain={Number(index) / 1e6} mark={Number(mark) / 1e6} periodLabelText={periodLabel(snap.oracle.period)} />
          </div>

          <div className="panel">
            <div className="section-heading"><div className="heading-title"><span className="heading-icon neutral"><Wallet size={18} /></span><h2>Pozisyonum</h2></div></div>
            {!publicKey ? (
              <div className="empty">Pozisyonunuzu görmek için cüzdanı bağlayın. <div style={{ marginTop: 12 }}><WalletButton>Cüzdan bağla</WalletButton></div></div>
            ) : !pos ? (
              <div className="empty">Henüz pozisyon yok. Sağdaki formdan teminat yatırıp pozisyon açın; ilk işlemde hesabınız otomatik oluşturulur.</div>
            ) : (
              <>
                <div className="kv">
                  <div><div className="k">Yön / büyüklük</div><div className={`v num ${pos.size > 0n ? "long" : pos.size < 0n ? "short" : ""}`}>{pos.size === 0n ? "Kapalı" : `${pos.size > 0n ? "Long" : "Short"} ${fmt6(pos.size < 0n ? -pos.size : pos.size, 2)}`}</div></div>
                  <div><div className="k">Giriş fiyatı</div><div className="v num">{pos.size === 0n ? "—" : price(pos.entryPrice)}</div></div>
                  <div><div className="k">Gerçekleşmemiş K/Z</div><div className={`v num ${upnl > 0n ? "long" : upnl < 0n ? "short" : ""}`}>{usdc(upnl)}</div></div>
                  <div><div className="k">Tasfiye fiyatı</div><div className="v num short">{liqNow ? price(liqNow) : "—"}</div></div>
                  <div><div className="k">Teminat</div><div className="v num">{usdc(pos.collateral)}</div></div>
                  <div><div className="k">Birikmiş funding</div><div className={`v num ${owed > 0n ? "short" : owed < 0n ? "long" : ""}`}>{fmt6(owed < 0n ? -owed : owed, 4) === "0,0000" ? "0,00" : `${owed > 0n ? "−" : "+"}${fmt6(owed < 0n ? -owed : owed, 4)}`}</div></div>
                  <div><div className="k">Özkaynak</div><div className="v num">{usdc(eq)}</div></div>
                  <div><div className="k">Notional</div><div className="v num">{pos.size === 0n ? "—" : usdc(notionalUp(pos.size < 0n ? -pos.size : pos.size, index))}</div></div>
                </div>
                {pos.size !== 0n && (
                  <div style={{ marginBottom: 16 }}>
                    <div className="k">Tasfiyeye yakınlık (özkaynak / bakım teminatı)</div>
                    <div className="health"><div style={{ width: `${Math.max(4, 100 - healthPct)}%` }} /></div>
                    <div className="hint num">Özkaynak {usdc(eq)} · bakım teminatı {usdc(maint)}</div>
                  </div>
                )}
                <div className="row-actions">
                  {pos.size !== 0n && <button className="btn sm short" disabled={busy} onClick={() => send("Pozisyon kapatma", async () => [await ixClose(connection, publicKey)])}>Pozisyonu kapat</button>}
                  <label className="f" style={{ margin: 0 }}>
                    <span>Teminat çek <span className="hint">en çok {usdc(maxWd, 2)}</span></span>
                    <div className="inp"><input inputMode="decimal" placeholder="0,00" value={wdS} onChange={(e) => setWdS(e.target.value)} aria-label="Çekilecek teminat" /><button className="chip" onClick={() => setWdS(fmt6(maxWd, 6).replace(/\./g, "").replace(",", "."))}>Maks</button></div>
                  </label>
                  <button className="btn sm ghost" disabled={busy || !parse6(wdS) || (parse6(wdS) ?? 0n) > maxWd} onClick={async () => { const a = parse6(wdS)!; await send("Teminat çekme", async () => [ixCreateAta(publicKey, publicKey, KEYS.mint), await ixWithdraw(connection, publicKey, a)]); setWdS(""); }}>Çek</button>
                  {pos.size === 0n && pos.collateral === 0n && <button className="btn sm ghost" disabled={busy} onClick={() => send("Hesap kapatma", async () => [await ixClosePositionAccount(connection, publicKey)])}>Hesabı kapat (kira iadesi)</button>}
                </div>
                {!active && <p className="err" style={{ marginTop: 10 }}>Oracle aktif değil: yalnızca pozisyon azaltma/kapatma ve teminat (pozisyon yokken) çekimi mümkün.</p>}
              </>
            )}
          </div>
        </div>

        <aside className="panel" aria-label="Emir formu">
          
          <div className="seg" role="group" aria-label="Yön">
            <button className={`l ${dir === "long" ? "on" : ""}`} onClick={() => setDir("long")}><ArrowUpRight size={20} /> Long</button>
            <button className={`s ${dir === "short" ? "on" : ""}`} onClick={() => setDir("short")}><ArrowDownRight size={20} /> Short</button>
          </div>
          <label className="f">
            <span>Teminat ekle <span className="hint num">Cüzdan: {usdc(user?.usdc ?? 0n)}</span></span>
            <div className="inp"><input inputMode="decimal" placeholder="0,00" value={collS} onChange={(e) => setCollS(e.target.value)} /><i>USDC</i></div>
          </label>
          <label className="f">
            <span>Büyüklük <span className="hint">en az {fmt6(m.minSize, 2)}</span></span>
            <div className="inp"><input inputMode="decimal" placeholder="0,00" value={sizeS} onChange={(e) => setSizeS(e.target.value)} /><i>endeks birimi</i></div>
          </label>
          <div className="chips" aria-label="Kaldıraç kısayolu">
            {[1n, 2n, 3n].map((l) => <button key={String(l)} className="chip" onClick={() => setLev(l)}>{String(l)}x</button>)}
            <span className="hint" style={{ alignSelf: "center" }}>toplam teminata göre</span>
          </div>
          <div className="rows num">
            <div><span>Tahmini dolum fiyatı</span><span>{pv.fill > 0n ? price(pv.fill) : "—"}</span></div>
            <div><span>İşlem ücreti ({Number(m.tradeFeeBps) / 100}%)</span><span>{pv.fee > 0n ? usdc(pv.fee, 4) : "—"}</span></div>
            <div><span>Notional</span><span>{pv.notional > 0n ? usdc(pv.notional) : "—"}</span></div>
            <div><span>Kaldıraç</span><span>{pv.leverage > 0 ? `${pv.leverage.toFixed(2)}x` : "—"}</span></div>
            <div><span>Tasfiye fiyatı</span><span className="short">{pv.liqPrice ? price(pv.liqPrice) : "—"}</span></div>
          </div>
          <div className="err" role="alert">{!publicKey ? "" : sizeAbs > 0n && !pv.ok ? pv.reason : walletShort ? "Cüzdandaki USDC yetersiz — yukarıdan test USDC alın" : noUsdcAta && coll > 0n ? "Önce test USDC alın" : ""}</div>
          {publicKey ? (
            <button className={`btn ${dir}`} disabled={busy || !pv.ok || walletShort} onClick={openTrade}>
              {busy ? "Gönderiliyor…" : dir === "long" ? "Long aç" : "Short aç"}
            </button>
          ) : <WalletButton style={{ width: "100%", justifyContent: "center" }}>Cüzdan bağla</WalletButton>}
          <p className="hint" style={{ marginTop: 10 }}>
            Başlangıç teminatı %{Number(m.initMarginBps) / 100}, bakım %{Number(m.maintMarginBps) / 100} (≈3x azami kaldıraç). Tasfiye ücreti %{Number(m.liqFeeBps) / 100}, yarısı tasfiyeyi yapana gider. Fiyat endekse göre skew primi içerir; ek olarak son güncelleme {dur(snap.chainNow - snap.oracle.publishedTs)} önce.
          </p>
        </aside>
      </div>
    </>
  );
}

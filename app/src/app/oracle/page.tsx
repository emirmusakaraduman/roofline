"use client";
import { useEffect, useState } from "react";
import { useConnection } from "@solana/wallet-adapter-react";
import { Activity, ShieldCheck } from "lucide-react";
import Skeleton from "@/components/Skeleton";
import { useRoofline } from "@/lib/useRoofline";
import { pda, programs } from "@/lib/chain";
import { explorerAddr, KEYS } from "@/lib/config";
import { dur, fmt6, periodLabel, shortKey, toBig } from "@/lib/format";

interface RoundView { submitters: string[]; values: bigint[]; finalized: boolean; median: bigint }
const STATUS: Record<string, string> = { active: "Aktif", stale: "Bayat", halted: "Durduruldu (devre kesici)" };

export default function OraclePage() {
  const { connection } = useConnection();
  const { snap } = useRoofline();
  const [round, setRound] = useState<RoundView | null>(null);
  const [now, setNow] = useState(() => Math.floor(Date.now() / 1000));
  useEffect(() => { const t = setInterval(() => setNow(Math.floor(Date.now() / 1000)), 1000); return () => clearInterval(t); }, []);
  const period = snap?.oracle.period ?? 0;
  const feedId = snap?.oracle.feedId;
  useEffect(() => {
    if (!feedId || !period) return;
    programs(connection).oracle.account.round.fetchNullable(pda.round(feedId, period)).then((r: any) => // eslint-disable-line @typescript-eslint/no-explicit-any
      setRound(r ? { submitters: r.submitters.map((k: { toBase58(): string }) => k.toBase58()), values: r.values.map(toBig), finalized: r.finalized, median: toBig(r.median) } : null),
    ).catch(() => setRound(null));
  }, [connection, feedId, period]);
  if (!snap) return <Skeleton label="Oracle okunuyor…" />;

  const o = snap.oracle;
  const age = Math.max(0, snap.chainNow + (now - snap.fetchedAt) - o.publishedTs);
  const frac = Math.min(1, age / o.maxStalenessSecs);
  const sub = (k: string) => round?.submitters.indexOf(k) ?? -1;

  return (
    <>
      <span className="eyebrow">Veri bütünlüğü</span>
      <h1>Oracle izleme</h1>
      <p className="sub">Endeks değeri tek bir kaynağa güvenmez: bağımsız yayıncılar ayrı anahtarlarla değer gönderir; yeterli sayıda (M-of-N) yayıncı uyuşunca medyan kesinleşir. Piyasa yalnızca bu kesinleşmiş değeri okur.</p>

      <div className="ribbon">
        <div><div className="k">Son dönem</div><div className="v num">{periodLabel(o.period)}<small>{o.period}</small></div></div>
        <div><div className="k">Kesinleşmiş değer</div><div className="v num amber">{fmt6(o.value, 6)}</div></div>
        <div><div className="k">Durum</div><div className="v"><span className={`dot ${snap.status}`} style={{ display: "inline-block", marginRight: 8 }} />{STATUS[snap.status]}</div></div>
        <div><div className="k">Eşik (M-of-N)</div><div className="v num">{o.threshold} / {o.publishers.length}</div></div>
        <div><div className="k">Son yayın</div><div className="v num">{dur(age)}<small>önce</small></div></div>
      </div>

      <div className="grid g-2">
        <div className="panel">
          <div className="section-heading"><div className="heading-title"><span className="heading-icon"><Activity size={19} /></span><h2>Bayatlık (staleness)</h2></div></div>
          <div className="k">Son güncellemeden bu yana {dur(age)} · sınır {dur(o.maxStalenessSecs)}</div>
          <div className="gauge" style={{ margin: "8px 0 12px" }}><div style={{ width: `${frac * 100}%`, background: frac > 0.8 ? "var(--warn)" : "var(--long)" }} /></div>
          <p className="hint">Sınır aşılırsa feed &quot;Bayat&quot; okunur: piyasada yeni pozisyon açılamaz ve büyütülemez; yalnızca azaltma ve kapatma çalışır. Tek dönemde değişim %{o.maxPeriodChangeBps / 100}&apos;i aşarsa devre kesici feed&apos;i durdurur ve yalnızca admin (çoklu imza) açabilir.</p>
          <div className="rows num" style={{ marginTop: 12 }}>
            <div><span>Yayıncılar arası izinli sapma</span><span>%{o.maxRoundDeviationBps / 100}</span></div>
            <div><span>Dönemler arası azami değişim</span><span>%{o.maxPeriodChangeBps / 100}</span></div>
            <div><span>Config değişikliği bekleme (timelock)</span><span>{dur(o.timelockSecs)}</span></div>
            <div><span>Bekleyen config değişikliği</span><span>{o.pending ? "Var" : "Yok"}</span></div>
            <div><span>Admin</span><span><a href={explorerAddr(o.admin)} target="_blank" rel="noreferrer">{shortKey(o.admin, 6)}</a></span></div>
          </div>
        </div>

        <div className="panel">
          <div className="section-heading"><div className="heading-title"><span className="heading-icon"><ShieldCheck size={19} /></span><h2>Yayıncılar ve gönderimler · {periodLabel(o.period)}</h2></div></div>
          <table>
            <thead><tr><th>Yayıncı</th><th>Gönderim</th><th>Durum</th></tr></thead>
            <tbody>
              {o.publishers.map((p) => {
                const i = sub(p);
                return (
                  <tr key={p}>
                    <td className="num"><a href={explorerAddr(p)} target="_blank" rel="noreferrer">{shortKey(p, 5)}</a></td>
                    <td className="num">{i >= 0 && round ? fmt6(round.values[i], 6) : "—"}</td>
                    <td>{i >= 0 ? <span className="long">gönderdi</span> : <span className="mute">{round ? "göndermedi" : "—"}</span>}</td>
                  </tr>
                );
              })}
            </tbody>
          </table>
          <div className="rows num" style={{ marginTop: 12 }}>
            <div><span>Dönem durumu</span><span>{round ? (round.finalized ? "Kesinleşti" : "Beklemede") : "—"}</span></div>
            <div><span>Medyan</span><span className="amber">{round?.finalized ? fmt6(round.median, 6) : "—"}</span></div>
          </div>
          <p className="hint">Kaynak: S&amp;P CoreLogic Case-Shiller New York (FRED <span className="num">NYXRSA</span>). Endeks aylık yayınlanır ve ~2 ay gecikmelidir.</p>
        </div>
      </div>
      <p className="hint" style={{ marginTop: 14 }}>Program: <a href={explorerAddr(KEYS.oracleProgram.toBase58())} target="_blank" rel="noreferrer" className="num">{KEYS.oracleProgram.toBase58()}</a></p>
    </>
  );
}

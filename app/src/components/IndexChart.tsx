"use client";
import { useEffect, useMemo, useState } from "react";

interface Pt { date: string; value: number }
/** Aylık endeks, basamaklı "çatı silüeti" olarak çizilir. Amber nokta = zincirdeki değer, kesikli çizgi = mark fiyatı. */
export default function IndexChart({ onchain, mark, periodLabelText }: { onchain: number | null; mark: number | null; periodLabelText: string }) {
  const [pts, setPts] = useState<Pt[] | null>(null);
  const [hover, setHover] = useState<number | null>(null);
  const [range, setRange] = useState<"5Y" | "10Y" | "ALL">("10Y");
  useEffect(() => {
    fetch("/api/history").then((r) => r.json()).then((j) => setPts(j.points ?? [])).catch(() => setPts([]));
  }, []);
  const data = useMemo(() => (pts ?? []).slice(range === "5Y" ? -60 : range === "10Y" ? -120 : 0), [pts, range]);
  const W = 800, H = 300, L = 8, R = 58, T = 16, B = 26;

  if (pts === null) return <div className="skeleton">Endeks geçmişi yükleniyor…</div>;
  if (data.length < 2) return <div className="empty">Endeks geçmişi alınamadı (FRED). Zincirdeki değer: <span className="num">{onchain?.toFixed(2) ?? "—"}</span></div>;

  const vals = data.map((d) => d.value).concat(onchain ? [onchain] : [], mark ? [mark] : []);
  const lo = Math.min(...vals), hi = Math.max(...vals);
  const pad = (hi - lo) * 0.08 || 1;
  const y0 = lo - pad, y1 = hi + pad;
  const x = (i: number) => L + (i / (data.length - 1)) * (W - L - R);
  const y = (v: number) => T + (1 - (v - y0) / (y1 - y0)) * (H - T - B);
  const step = (i: number) => (i === 0 ? "" : `H${x(i).toFixed(1)}`);
  let line = `M${x(0).toFixed(1)},${y(data[0].value).toFixed(1)}`;
  for (let i = 1; i < data.length; i++) line += `${step(i)}V${y(data[i].value).toFixed(1)}`;
  const area = `${line}V${H - B}H${x(0)}Z`;
  const ticks = [0, 0.25, 0.5, 0.75, 1].map((t) => y0 + (y1 - y0) * t);
  const hp = hover !== null ? data[hover] : null;

  return (
    <div>
      <div className="section-heading" style={{ margin: "-6px 0 8px" }}>
        <div className="chart-legend"><span><i className="legend-line" />Oracle endeksi</span><span><i className="legend-line dashed" />Mark fiyat</span></div>
        <div className="range-tabs" role="group" aria-label="Aralık">{(["5Y", "10Y", "ALL"] as const).map((r) => <button key={r} className={range === r ? "selected" : ""} onClick={() => setRange(r)}>{r === "ALL" ? "Tümü" : r}</button>)}</div>
      </div>
      <svg className="chart" viewBox={`0 0 ${W} ${H}`} role="img" aria-label="Case-Shiller New York konut endeksi geçmişi"
        onMouseMove={(e) => {
          const r = (e.currentTarget as SVGSVGElement).getBoundingClientRect();
          const px = ((e.clientX - r.left) / r.width) * W;
          setHover(Math.min(data.length - 1, Math.max(0, Math.round(((px - L) / (W - L - R)) * (data.length - 1)))));
        }}
        onMouseLeave={() => setHover(null)}>
        <defs>
          <pattern id="shingle" width="6" height="6" patternUnits="userSpaceOnUse" patternTransform="rotate(35)">
            <line x1="0" y1="0" x2="0" y2="6" stroke="#20c88a" strokeOpacity=".16" strokeWidth="1.2" />
          </pattern>
          <linearGradient id="fade" x1="0" y1="0" x2="0" y2="1"><stop offset="0" stopColor="#20c88a" stopOpacity=".16" /><stop offset="1" stopColor="#20c88a" stopOpacity="0" /></linearGradient>
        </defs>
        {ticks.map((t, i) => (
          <g key={i}><line x1={L} x2={W - R} y1={y(t)} y2={y(t)} stroke="#293238" strokeDasharray="2 4" /><text x={W - R + 6} y={y(t) + 4}>{t.toFixed(0)}</text></g>
        ))}
        <path d={area} fill="url(#fade)" /><path d={area} fill="url(#shingle)" />
        <path d={line} fill="none" stroke="#20c88a" strokeWidth="1.8" strokeLinejoin="miter" />
        {mark !== null && <g><line x1={L} x2={W - R} y1={y(mark)} y2={y(mark)} stroke="#dbe5f0" strokeOpacity=".5" strokeDasharray="5 4" /><text x={W - R + 6} y={y(mark) + 4} style={{ fill: "#dbe5f0" }}>mark</text></g>}
        {onchain !== null && <g><circle cx={x(data.length - 1)} cy={y(onchain)} r="5" fill="#090d10" stroke="#20c88a" strokeWidth="2" /></g>}
        <text x={L} y={H - 8}>{data[0].date.slice(0, 7)}</text>
        <text x={W - R} y={H - 8} textAnchor="end">{data[data.length - 1].date.slice(0, 7)}</text>
        {hp && hover !== null && <g><line x1={x(hover)} x2={x(hover)} y1={T} y2={H - B} stroke="#89949e" strokeOpacity=".5" /><circle cx={x(hover)} cy={y(hp.value)} r="4.5" fill="#20c88a" stroke="#090d10" strokeWidth="2" /></g>}
      </svg>
      <div className="chart-tip num">
        <span>{hp ? <><b>{hp.date.slice(0, 7)}</b> · endeks <b>{hp.value.toFixed(2)}</b></> : "Geçmiş: FRED NYXRSA (bilgi amaçlı) · imleci grafiğin üstüne getirin"}</span>
        <span>Zincirde son dönem: <b>{periodLabelText} {onchain?.toFixed(2)}</b></span>
      </div>
    </div>
  );
}

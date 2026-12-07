// Sabit nokta yardımcıları: endeks/size 1e6, USDC 6 ondalık. Para tutarlarında float yalnızca GÖSTERİM için.
export const E6 = 1_000_000n;

export function toBig(x: { toString(): string } | bigint | number): bigint {
  return typeof x === "bigint" ? x : BigInt(x.toString());
}

/** bigint (1e6 ölçekli) → "1.234,56" biçimli metin (tr-TR). */
export function fmt6(v: bigint, digits = 2): string {
  const neg = v < 0n;
  const a = neg ? -v : v;
  const scale = 10n ** BigInt(6 - Math.min(digits, 6));
  const rounded = (a + scale / 2n) / scale;
  const unit = 10n ** BigInt(Math.min(digits, 6));
  const whole = rounded / unit;
  const frac = rounded % unit;
  const w = whole.toString().replace(/\B(?=(\d{3})+(?!\d))/g, ".");
  const s = digits > 0 ? `${w},${frac.toString().padStart(Math.min(digits, 6), "0")}` : w;
  return (neg && rounded !== 0n ? "-" : "") + s;
}
export const usdc = (v: bigint, d = 2) => `${fmt6(v, d)} USDC`;
export const price = (v: bigint, d = 2) => fmt6(v, d);

/** Kullanıcı girdisi ("12,5" veya "12.5") → 1e6 ölçekli bigint; geçersizse null. */
export function parse6(s: string): bigint | null {
  const t = s.trim().replace(",", ".");
  if (!/^\d*\.?\d*$/.test(t) || t === "" || t === ".") return null;
  const [w, f = ""] = t.split(".");
  if (f.length > 6) return null;
  return BigInt(w || "0") * E6 + BigInt(f.padEnd(6, "0") || "0");
}

export function pct(numer: bigint, denom: bigint, digits = 2): string {
  if (denom === 0n) return "0,00%";
  const bps = (numer * 10_000n) / denom;
  return `${fmt6(bps * 100n, digits)}%`;
}
export function bpsPct(bps: bigint | number, digits = 2): string {
  return `${fmt6(BigInt(bps) * 10_000n, digits)}%`;
}

export function shortKey(k: string, n = 4): string {
  return `${k.slice(0, n)}…${k.slice(-n)}`;
}
export function dur(secs: number): string {
  const s = Math.max(0, Math.floor(secs));
  const d = Math.floor(s / 86400), h = Math.floor((s % 86400) / 3600), m = Math.floor((s % 3600) / 60);
  if (d > 0) return `${d} gün ${h} sa`;
  if (h > 0) return `${h} sa ${m} dk`;
  if (m > 0) return `${m} dk ${s % 60} sn`;
  return `${s} sn`;
}
export function periodLabel(p: number): string {
  const y = Math.floor(p / 100), m = p % 100;
  const names = ["Oca", "Şub", "Mar", "Nis", "May", "Haz", "Tem", "Ağu", "Eyl", "Eki", "Kas", "Ara"];
  return `${names[m - 1] ?? "?"} ${y}`;
}

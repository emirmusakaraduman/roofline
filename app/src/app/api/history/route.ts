// Endeks geçmişi: FRED'in herkese açık CSV uç noktası (API anahtarı gerekmez). Yalnızca bilgi amaçlı grafik içindir;
// işlem fiyatı DAİMA zincirdeki oracle değerinden gelir.
import { NextResponse } from "next/server";

export const revalidate = 21600;

export async function GET() {
  try {
    const r = await fetch("https://fred.stlouisfed.org/graph/fredgraph.csv?id=NYXRSA", { next: { revalidate: 6 * 3600 } });
    if (!r.ok) throw new Error(`FRED ${r.status}`);
    const text = await r.text();
    const points = text
      .trim()
      .split("\n")
      .slice(1)
      .map((l) => l.split(","))
      .filter(([d, v]) => d && v && v !== ".")
      .map(([d, v]) => ({ date: d, value: Number(v) }))
      .filter((p) => Number.isFinite(p.value));
    return NextResponse.json({ points });
  } catch (e) {
    return NextResponse.json({ points: [], error: String((e as Error).message) }, { status: 200 });
  }
}

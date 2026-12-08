import { parseFixed, periodFromDate, assertSubmittable } from "./fixed";

export interface Observation {
  /** YYYYMM */
  period: number;
  /** 1e6 fixed point */
  value: bigint;
  /** Source observation date, for logs */
  date: string;
}

export interface IndexSource {
  readonly name: string;
  fetchLatest(): Promise<Observation>;
}

/** FRED series observations (default series NYXRSA, S&P CoreLogic Case-Shiller New York). */
export class FredSource implements IndexSource {
  readonly name = "fred";
  constructor(
    private readonly apiKey: string,
    private readonly seriesId: string,
    private readonly fetchImpl: typeof fetch = fetch,
  ) {
    if (!apiKey) throw new Error("FRED_API_KEY is empty");
  }

  async fetchLatest(): Promise<Observation> {
    const url = new URL("https://api.stlouisfed.org/fred/series/observations");
    url.searchParams.set("series_id", this.seriesId);
    url.searchParams.set("api_key", this.apiKey);
    url.searchParams.set("file_type", "json");
    url.searchParams.set("sort_order", "desc");
    url.searchParams.set("limit", "12");

    let res: Response;
    try {
      res = await this.fetchImpl(url, { signal: AbortSignal.timeout(15_000) });
    } catch (e) {
      // Never include the URL (it carries the API key) in errors/logs.
      throw new Error(`FRED request failed: ${(e as Error).name}`);
    }
    if (!res.ok) throw new Error(`FRED responded HTTP ${res.status}`);
    const body = (await res.json()) as { observations?: { date: string; value: string }[] };
    return pickLatest(body.observations ?? []);
  }
}

/** Newest observation whose value is a valid number ("." marks a missing FRED value). */
export function pickLatest(obs: { date: string; value: string }[]): Observation {
  for (const o of obs) {
    if (o.value === "." || o.value === "" || o.value == null) continue;
    const value = parseFixed(o.value);
    assertSubmittable(value);
    return { period: periodFromDate(o.date), value, date: o.date };
  }
  throw new Error("no valid observation in FRED response");
}

/**
 * TCMB EVDS Konut Fiyat Endeksi. Varsayılan seri TP.KFE.TR10 (İstanbul); TCMB_SERIES ile değiştirilebilir.
 * Yanıt: {"items":[{"Tarih":"2025-9","TP_KFE_TR10":"123,4"}]}. Not: canlı EVDS'ye karşı denenmedi, yalnızca
 * sabit yanıtla test edildi (bkz. publisher testi).
 */
export class TcmbSource implements IndexSource {
  readonly name = "tcmb";
  constructor(
    private readonly apiKey: string,
    private readonly series: string,
    private readonly fetchImpl: typeof fetch = fetch,
    private readonly now: () => Date = () => new Date(),
  ) {
    if (!apiKey) throw new Error("TCMB_EVDS_API_KEY is empty");
    if (!/^[A-Za-z0-9._]+$/.test(series)) throw new Error("invalid TCMB series code");
  }

  async fetchLatest(): Promise<Observation> {
    const end = this.now();
    const start = new Date(Date.UTC(end.getUTCFullYear() - 1, end.getUTCMonth(), 1));
    const fmt = (d: Date) =>
      `${String(d.getUTCDate()).padStart(2, "0")}-${String(d.getUTCMonth() + 1).padStart(2, "0")}-${d.getUTCFullYear()}`;
    const url = new URL("https://evds2.tcmb.gov.tr/service/evds/");
    url.searchParams.set("series", this.series);
    url.searchParams.set("startDate", fmt(start));
    url.searchParams.set("endDate", fmt(end));
    url.searchParams.set("type", "json");
    let res: Response;
    try {
      // The key goes in a header, never in the URL, so it cannot leak through logs.
      res = await this.fetchImpl(url, { headers: { key: this.apiKey }, signal: AbortSignal.timeout(15_000) });
    } catch (e) {
      throw new Error(`TCMB request failed: ${(e as Error).name}`);
    }
    if (!res.ok) throw new Error(`TCMB responded HTTP ${res.status}`);
    const body = (await res.json()) as { items?: Record<string, string>[] };
    return pickLatestTcmb(body.items ?? [], this.series);
  }
}

/** Newest valid monthly observation from an EVDS response (items are oldest first). */
export function pickLatestTcmb(items: Record<string, string>[], series: string): Observation {
  const field = series.replace(/\./g, "_");
  for (const it of [...items].reverse()) {
    const raw = it[field];
    const tarih = it["Tarih"];
    if (raw == null || raw === "" || tarih == null) continue;
    const m = /^(\d{4})-(\d{1,2})$/.exec(tarih);
    if (!m) throw new Error(`unexpected TCMB date "${tarih}"`);
    const value = parseFixed(raw.replace(",", "."));
    assertSubmittable(value);
    const month = Number(m[2]);
    if (month < 1 || month > 12) throw new Error(`invalid TCMB month "${tarih}"`);
    return { period: Number(m[1]) * 100 + month, value, date: tarih };
  }
  throw new Error("no valid observation in TCMB response");
}

export function makeSource(kind: string, env: NodeJS.ProcessEnv): IndexSource {
  switch (kind) {
    case "fred":
      return new FredSource(env.FRED_API_KEY ?? "", env.FRED_SERIES_ID ?? "NYXRSA");
    case "tcmb":
      return new TcmbSource(env.TCMB_EVDS_API_KEY ?? "", env.TCMB_SERIES ?? "TP.KFE.TR10");
    default:
      throw new Error(`unknown INDEX_SOURCE "${kind}"`);
  }
}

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

export function makeSource(kind: string, env: NodeJS.ProcessEnv): IndexSource {
  switch (kind) {
    case "fred":
      return new FredSource(env.FRED_API_KEY ?? "", env.FRED_SERIES_ID ?? "NYXRSA");
    case "tcmb":
      throw new Error("tcmb source is not implemented yet (cut-list item)");
    default:
      throw new Error(`unknown INDEX_SOURCE "${kind}"`);
  }
}

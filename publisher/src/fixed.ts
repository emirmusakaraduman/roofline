/** Fixed-point helpers: on-chain values are u64 scaled by 1e6. No floating point anywhere. */
export const SCALE_DIGITS = 6;
export const SCALE = 1_000_000n;
/** Mirrors programs/roofline_oracle MAX_VALUE. */
export const MAX_VALUE = 1_000_000_000_000_000n;

/**
 * Parses a plain decimal string ("312.45") to 1e6 fixed point (312_450_000n).
 * Rejects empty, ".", NaN, negative, exponent notation, and thousands separators.
 * Extra decimals are truncated (rounded down).
 */
export function parseFixed(input: string): bigint {
  const t = (input ?? "").trim();
  if (!/^\d+(\.\d+)?$/.test(t)) {
    throw new Error(`invalid index value: "${input}"`);
  }
  const [int, frac = ""] = t.split(".");
  const fracPadded = (frac + "0".repeat(SCALE_DIGITS)).slice(0, SCALE_DIGITS);
  return BigInt(int) * SCALE + BigInt(fracPadded);
}

/** Final gate before anything is signed: positive and within the program's sanity bound. */
export function assertSubmittable(value: bigint): void {
  if (value <= 0n) throw new Error("value must be positive");
  if (value > MAX_VALUE) throw new Error("value exceeds sanity bound");
}

export function formatFixed(v: bigint): string {
  const int = v / SCALE;
  const frac = (v % SCALE).toString().padStart(SCALE_DIGITS, "0");
  return `${int}.${frac}`;
}

/** "YYYY-MM-DD" -> YYYYMM (u32). */
export function periodFromDate(date: string): number {
  const m = /^(\d{4})-(\d{2})-\d{2}$/.exec(date);
  if (!m) throw new Error(`invalid observation date: "${date}"`);
  const year = Number(m[1]);
  const month = Number(m[2]);
  if (year < 1900 || year > 2200 || month < 1 || month > 12) {
    throw new Error(`observation date out of range: "${date}"`);
  }
  return year * 100 + month;
}

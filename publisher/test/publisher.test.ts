import { test } from "node:test";
import assert from "node:assert/strict";
import { parseFixed, periodFromDate, assertSubmittable, formatFixed } from "../src/fixed";
import { pickLatest, FredSource, pickLatestTcmb, TcmbSource, makeSource } from "../src/source";
import { assertDevnet, feedIdBytes } from "../src/env";

test("parseFixed exact decimals", () => {
  assert.equal(parseFixed("312.45"), 312_450_000n);
  assert.equal(parseFixed("312"), 312_000_000n);
  assert.equal(parseFixed("0.000001"), 1n);
  assert.equal(parseFixed("312.4567899"), 312_456_789n); // truncates
  assert.equal(parseFixed(" 1.5 "), 1_500_000n);
});

test("parseFixed rejects junk", () => {
  for (const bad of ["", ".", "NaN", "-1", "-0.5", "1e3", "1,000.5", "abc", "Infinity", "1.", ".5", "0x10"]) {
    assert.throws(() => parseFixed(bad), Error, `should reject "${bad}"`);
  }
});

test("assertSubmittable bounds", () => {
  assert.throws(() => assertSubmittable(0n));
  assert.throws(() => assertSubmittable(-1n));
  assert.throws(() => assertSubmittable(1_000_000_000_000_001n));
  assertSubmittable(1n);
  assertSubmittable(1_000_000_000_000_000n);
});

test("periodFromDate", () => {
  assert.equal(periodFromDate("2025-09-01"), 202509);
  assert.throws(() => periodFromDate("2025-13-01"));
  assert.throws(() => periodFromDate("garbage"));
  assert.throws(() => periodFromDate("1800-01-01"));
});

test("pickLatest skips FRED missing values", () => {
  const o = pickLatest([
    { date: "2025-10-01", value: "." },
    { date: "2025-09-01", value: "312.45" },
    { date: "2025-08-01", value: "311.0" },
  ]);
  assert.deepEqual(o, { period: 202509, value: 312_450_000n, date: "2025-09-01" });
  assert.throws(() => pickLatest([{ date: "2025-10-01", value: "." }]));
  assert.throws(() => pickLatest([]));
  assert.throws(() => pickLatest([{ date: "2025-10-01", value: "-3" }]));
});

test("FredSource never leaks the api key in errors", async () => {
  const failing = (async () => {
    throw new TypeError("connect ECONNREFUSED https://x?api_key=SECRETKEY");
  }) as unknown as typeof fetch;
  const src = new FredSource("SECRETKEY", "NYXRSA", failing);
  await assert.rejects(src.fetchLatest(), (e: Error) => !e.message.includes("SECRETKEY"));
  const http500 = (async () => ({ ok: false, status: 500 })) as unknown as typeof fetch;
  await assert.rejects(new FredSource("SECRETKEY", "NYXRSA", http500).fetchLatest(), /HTTP 500/);
  assert.throws(() => new FredSource("", "NYXRSA"));
});

test("devnet guard", () => {
  assert.equal(assertDevnet({}), "https://api.devnet.solana.com");
  assert.throws(() => assertDevnet({ SOLANA_CLUSTER: "mainnet-beta" }));
  assert.throws(() => assertDevnet({ SOLANA_RPC_URL: "https://api.mainnet-beta.solana.com" }));
});

test("feedIdBytes", () => {
  const b = feedIdBytes("NYXRSA");
  assert.equal(b.length, 16);
  assert.equal(Buffer.from(b).toString().replace(/\0+$/, ""), "NYXRSA");
  assert.throws(() => feedIdBytes(""));
  assert.throws(() => feedIdBytes("x".repeat(17)));
  assert.equal(formatFixed(312_450_000n), "312.450000");
});

test("TCMB: picks newest valid month, accepts decimal comma, skips blanks", () => {
  const items = [
    { Tarih: "2025-8", TP_KFE_TR10: "120,5" },
    { Tarih: "2025-9", TP_KFE_TR10: "123,25" },
    { Tarih: "2025-10", TP_KFE_TR10: "" },
  ];
  const o = pickLatestTcmb(items, "TP.KFE.TR10");
  assert.equal(o.period, 202509);
  assert.equal(o.value, 123_250_000n);
});

test("TCMB: rejects junk values, bad dates and empty responses", () => {
  assert.throws(() => pickLatestTcmb([{ Tarih: "2025-9", TP_KFE_TR10: "-5" }], "TP.KFE.TR10"));
  assert.throws(() => pickLatestTcmb([{ Tarih: "2025-13", TP_KFE_TR10: "5" }], "TP.KFE.TR10"));
  assert.throws(() => pickLatestTcmb([{ Tarih: "x", TP_KFE_TR10: "5" }], "TP.KFE.TR10"));
  assert.throws(() => pickLatestTcmb([], "TP.KFE.TR10"));
});

test("TCMB: key goes in a header, not the URL, and is not leaked in errors", async () => {
  let seen: { url: string; key?: string } = { url: "" };
  const ok = (async (u: URL, init?: RequestInit) => {
    seen = { url: String(u), key: (init?.headers as Record<string, string>).key };
    return new Response(JSON.stringify({ items: [{ Tarih: "2025-9", TP_KFE_TR10: "100" }] }), { status: 200 });
  }) as unknown as typeof fetch;
  const o = await new TcmbSource("SECRET", "TP.KFE.TR10", ok).fetchLatest();
  assert.equal(o.period, 202509);
  assert.equal(seen.key, "SECRET");
  assert.ok(!seen.url.includes("SECRET"));
  const bad = (async () => new Response("x", { status: 403 })) as unknown as typeof fetch;
  await assert.rejects(new TcmbSource("SECRET", "TP.KFE.TR10", bad).fetchLatest(), /HTTP 403/);
  assert.throws(() => makeSource("tcmb", {}), /TCMB_EVDS_API_KEY/);
});

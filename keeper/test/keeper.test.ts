import { test } from "node:test";
import assert from "node:assert/strict";
import { equityAt, isLiquidatableByPrice, maintenanceAt, worthChecking } from "../src/health";
import { classifyError } from "../src/keeper";

const E6 = 1_000_000n;
const MAINT = 1_500n; // 15%
// 1 index unit long entered at 350, 3x: collateral ~ 33% of notional
const long = { size: 1n * E6, entryPrice: 350n * E6, collateral: 117n * E6 };
const short = { size: -1n * E6, entryPrice: 350n * E6, collateral: 117n * E6 };

test("healthy at entry, long liquidatable after a ~19% drop", () => {
  assert.equal(isLiquidatableByPrice(long, 350n * E6, MAINT), false);
  // equity = 117 + (p - 350); maint = 15% of p -> boundary near p = 273.9
  assert.equal(isLiquidatableByPrice(long, 280n * E6, MAINT), false);
  assert.equal(isLiquidatableByPrice(long, 270n * E6, MAINT), true);
});

test("short liquidatable after a rise, mirrored", () => {
  assert.equal(isLiquidatableByPrice(short, 400n * E6, MAINT), false);
  assert.equal(isLiquidatableByPrice(short, 420n * E6, MAINT), true);
});

test("equity and maintenance values", () => {
  assert.equal(equityAt(long, 300n * E6), 67n * E6);
  assert.equal(maintenanceAt(long, 300n * E6, MAINT), 45n * E6);
});

test("empty positions are never checked; filter window is wider than the strict line", () => {
  assert.equal(worthChecking({ size: 0n, entryPrice: 0n, collateral: 5n * E6 }, 300n * E6, MAINT), false);
  // at 285: not strictly liquidatable, but within 2x maintenance -> worth a simulation
  assert.equal(isLiquidatableByPrice(long, 285n * E6, MAINT), false);
  assert.equal(worthChecking(long, 285n * E6, MAINT, 2n), true);
  // far from the line: skipped (equity 117 vs maint 52.5 * 2 = 105)
  assert.equal(worthChecking(long, 350n * E6, MAINT, 2n), false);
  assert.equal(worthChecking(long, 350n * E6, MAINT, 1_000_000n), true); // --aggressive
});

test("error classification", () => {
  assert.equal(classifyError("Error Code: NotLiquidatable. Error Number: 6013").benign, true);
  assert.equal(classifyError("custom program error: UpdatePending").benign, true);
  assert.equal(classifyError("insufficient funds for fee").benign, false);
});

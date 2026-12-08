// Pure position-health math for the keeper pre-filter. The on-chain `liquidate` is the authority (the keeper
// simulates it before sending); this only decides which positions are worth a simulation.
import { bpsUp, notionalUp, pnl } from "../../app/src/lib/math";

export interface PositionView {
  size: bigint; // signed, 1e6 fixed point (+ long / - short)
  entryPrice: bigint;
  collateral: bigint; // USDC atoms
}

/** Equity (collateral + unrealized PnL) at `index`, ignoring unsettled funding. */
export function equityAt(p: PositionView, index: bigint): bigint {
  return p.collateral + (p.size === 0n ? 0n : pnl(p.size, p.entryPrice, index));
}

/** Maintenance margin requirement at `index`. */
export function maintenanceAt(p: PositionView, index: bigint, maintMarginBps: bigint): bigint {
  const abs = p.size < 0n ? -p.size : p.size;
  return bpsUp(notionalUp(abs, index), maintMarginBps);
}

/**
 * True if a position is close enough to (or past) the liquidation line to justify a simulation.
 * `factor` widens the window so unsettled funding / a stale local view cannot hide a liquidatable position
 * (equity <= maintenance * factor). `factor = 0` means "strictly liquidatable by price only".
 */
export function worthChecking(p: PositionView, index: bigint, maintMarginBps: bigint, factor = 2n): boolean {
  if (p.size === 0n) return false;
  return equityAt(p, index) <= maintenanceAt(p, index, maintMarginBps) * factor;
}

/** Strict price-only liquidation test (matches the program when no funding is pending). */
export function isLiquidatableByPrice(p: PositionView, index: bigint, maintMarginBps: bigint): boolean {
  return p.size !== 0n && equityAt(p, index) < maintenanceAt(p, index, maintMarginBps);
}

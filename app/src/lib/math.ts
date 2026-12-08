// programs/roofline_perp/src/{math,engine}.rs'in BigInt portu (yalnızca ÖNİZLEME; asıl hesap zincirdedir).
// Yuvarlama yönleri programla aynı: kullanıcıdan alınan yukarı, kullanıcıya ödenen aşağı.
export const SIZE_SCALE = 1_000_000n;
export const BPS = 10_000n;
export const RATE_SCALE = 1_000_000_000_000_000n;
export const INDEX_DIV = 1_000n;
export const INDEX_SCALE = 1_000_000_000_000n;
export const RATIO_SCALE = 1_000_000_000n;
const DAY = 86_400n;
/** Havuz örtüsü: büyük tarafın notional'ının %10'u (engine.rs POOL_COVER_BPS, N-03). */
export const POOL_COVER_BPS = 1_000n;

export interface MarketState {
  skewScale: bigint; maxFundingVelocityDaily: bigint; maxFundingRateDaily: bigint;
  maxOi: bigint; maxSkew: bigint; minSize: bigint;
  initMarginBps: bigint; maintMarginBps: bigint; liqFeeBps: bigint; tradeFeeBps: bigint; lpReserveBps: bigint;
  lpCooldownSecs: bigint;
  longOi: bigint; shortOi: bigint; longCost: bigint; shortCost: bigint;
  fundingRate: bigint; fundingIndex: bigint; lastFundingTs: bigint;
  totalCollateral: bigint; lpAssets: bigint; sizeIdxSum: bigint; paused: boolean;
}
export interface PositionState { size: bigint; entryPrice: bigint; collateral: bigint; lastFundingIndex: bigint }

export function mulDiv(a: bigint, b: bigint, c: bigint, up: boolean): bigint {
  const p = a * b;
  let q = p / c; // BigInt bölme sıfıra doğru keser
  const r = p % c;
  if (r !== 0n) {
    if (up && p > 0n) q += 1n;
    if (!up && p < 0n) q -= 1n;
  }
  return q;
}
const clamp = (x: bigint, lo: bigint, hi: bigint) => (x < lo ? lo : x > hi ? hi : x);
const abs = (x: bigint) => (x < 0n ? -x : x);

export const skewOf = (m: MarketState) => m.longOi - m.shortOi;
export const notionalUp = (sizeAbs: bigint, price: bigint) => mulDiv(sizeAbs, price, SIZE_SCALE, true);
export const bpsUp = (amt: bigint, bps: bigint) => mulDiv(amt, bps, BPS, true);
export const pnl = (size: bigint, entry: bigint, price: bigint) => mulDiv(size, price - entry, SIZE_SCALE, false);

/** mark = index * (1 + skew/skew_scale) */
export function markPrice(index: bigint, m: MarketState): bigint {
  return mulDiv(index, 2n * m.skewScale + 2n * skewOf(m), 2n * m.skewScale, false);
}
export function fillPrice(index: bigint, skewBefore: bigint, skewAfter: bigint, scale: bigint, up: boolean): bigint {
  const s2 = scale * 2n;
  const num = s2 + skewBefore + skewAfter;
  return mulDiv(index, num, s2, up);
}

/** Funding'i `nowTs`'e ilerletir (zincirdeki advance_funding). */
export function projectFunding(m: MarketState, nowTs: bigint, price: bigint) {
  const dt = nowTs - m.lastFundingTs;
  if (dt <= 0n) return { rate: m.fundingRate, index: m.fundingIndex };
  const ratio9 = clamp((skewOf(m) * RATIO_SCALE) / m.skewScale, -RATIO_SCALE, RATIO_SCALE);
  const cap = (m.maxFundingRateDaily * (RATE_SCALE / 1_000_000n)) / DAY;
  const drate = (ratio9 * m.maxFundingVelocityDaily * dt) / (DAY * DAY);
  const newRate = clamp(m.fundingRate + drate, -cap, cap);
  const avg = (m.fundingRate + newRate) / 2n;
  return { rate: newRate, index: m.fundingIndex + (avg * price * dt) / INDEX_DIV };
}
/** Günlük funding oranı (kesir, 1e6 ölçekli): pozitif = long short'a öder. */
export const dailyRate6 = (rate: bigint) => (rate * DAY * 1_000_000n) / RATE_SCALE;

export function fundingOwed(size: bigint, idxNow: bigint, idxLast: bigint): bigint {
  return mulDiv(size, idxNow - idxLast, SIZE_SCALE * INDEX_SCALE, true);
}

export function equity(p: { size: bigint; entryPrice: bigint; collateral: bigint }, index: bigint): bigint {
  return p.collateral + (p.size === 0n ? 0n : pnl(p.size, p.entryPrice, index));
}
export function maintRequired(p: { size: bigint }, index: bigint, m: MarketState): bigint {
  return bpsUp(notionalUp(abs(p.size), index), m.maintMarginBps);
}
export function liquidationPrice(m: MarketState, p: { size: bigint; entryPrice: bigint; collateral: bigint }): bigint | null {
  if (p.size === 0n) return null;
  const e = p.entryPrice, c = p.collateral, mb = m.maintMarginBps;
  let num: bigint, den: bigint;
  if (p.size > 0n) { num = (e * p.size - c * SIZE_SCALE) * BPS; den = p.size * (BPS - mb); }
  else { num = (e * abs(p.size) + c * SIZE_SCALE) * BPS; den = abs(p.size) * (BPS + mb); }
  if (den <= 0n || num < 0n) return null;
  return num / den;
}

export interface TradePreview {
  ok: boolean; reason?: string;
  fill: bigint; fee: bigint; newSize: bigint; newEntry: bigint; newCollateral: bigint;
  notional: bigint; leverage: number; liqPrice: bigint | null;
}
/** open_or_modify_position'ın istemci önizlemesi. extraCollateral: aynı işlemde yatırılacak teminat. */
export function previewTrade(m: MarketState, p: PositionState, delta: bigint, extraCollateral: bigint, index: bigint, oracleActive: boolean, updatePending = false): TradePreview {
  const empty: TradePreview = { ok: false, fill: 0n, fee: 0n, newSize: p.size, newEntry: p.entryPrice, newCollateral: p.collateral, notional: 0n, leverage: 0, liqPrice: null };
  if (delta === 0n) return { ...empty, reason: "Büyüklük girin" };
  if (index <= 0n) return { ...empty, reason: "Oracle fiyatı yok" };
  const old = p.size, nw = old + delta;
  const flips = old !== 0n && nw !== 0n && (old > 0n) !== (nw > 0n);
  const increasing = abs(nw) > abs(old) || flips;
  if (increasing && !oracleActive) return { ...empty, reason: "Oracle aktif değil: yalnızca azaltma/kapatma" };
  if (updatePending) return { ...empty, reason: "Oracle güncellemesi bekleniyor: işlemler en çok 24 saat kilitli" };
  if (m.paused) return { ...empty, reason: "Piyasa duraklatıldı" };
  if (abs(delta) < m.minSize) return { ...empty, reason: `En küçük işlem ${Number(m.minSize) / 1e6} birim` };
  if (nw !== 0n && abs(nw) < m.minSize) return { ...empty, reason: "Kalan pozisyon çok küçük" };
  const skewBefore = skewOf(m);
  const longAfter = m.longOi - (old > 0n ? old : 0n) + (nw > 0n ? nw : 0n);
  const shortAfter = m.shortOi - (old < 0n ? -old : 0n) + (nw < 0n ? -nw : 0n);
  const skewAfter = longAfter - shortAfter;
  if (increasing) {
    if (longAfter > m.maxOi || shortAfter > m.maxOi) return { ...empty, reason: "Açık pozisyon (OI) limiti aşılır" };
    if (abs(skewAfter) > m.maxSkew) return { ...empty, reason: "Piyasa dengesizliği (skew) limiti aşılır" };
    const cover = bpsUp(notionalUp(longAfter > shortAfter ? longAfter : shortAfter, index), POOL_COVER_BPS);
    if (m.lpAssets < cover) return { ...empty, reason: "Havuz bu büyüklüğü karşılamıyor (likidite yetersiz)" };
  }
  const fill = fillPrice(index, skewBefore, skewAfter, m.skewScale, delta > 0n);
  const closing = old !== 0n && (old > 0n) !== (delta > 0n);
  const closedSigned = closing ? (old > 0n ? 1n : -1n) * (abs(old) < abs(delta) ? abs(old) : abs(delta)) : 0n;
  const realized = closedSigned !== 0n ? pnl(closedSigned, p.entryPrice, fill) : 0n;
  if (realized > m.lpAssets) return { ...empty, fill, reason: "Havuz bu kârı şu an ödeyemez" };
  let newEntry: bigint;
  if (nw === 0n) newEntry = 0n;
  else if (old !== 0n && (old > 0n) === (nw > 0n)) {
    newEntry = abs(nw) > abs(old) ? mulDiv(abs(old) * p.entryPrice + (abs(nw) - abs(old)) * fill, 1n, abs(nw), nw > 0n) : p.entryPrice;
  } else newEntry = fill;
  let fee = bpsUp(notionalUp(abs(delta), fill), m.tradeFeeBps);
  let coll = p.collateral + extraCollateral;
  // kâr havuzla sınırlı; kayıp teminatla sınırlı (önizleme: tam kâr varsay)
  coll = coll + (realized >= 0n ? (realized < m.lpAssets ? realized : m.lpAssets) : (-realized < coll ? realized : -coll));
  if (!increasing && fee > coll) fee = coll; // N-08: azaltma/kapatmada ücret kalan teminatla sınırlı
  if (coll < fee) return { ...empty, fill, fee, reason: "Teminat işlem ücretini karşılamıyor" };
  coll -= fee;
  const notional = nw === 0n ? 0n : notionalUp(abs(nw), index);
  let reason: string | undefined;
  if (nw !== 0n) {
    const req = bpsUp(notional, increasing ? m.initMarginBps : m.maintMarginBps);
    const eq = coll + pnl(nw, newEntry, index);
    if (eq < req) reason = increasing ? "Başlangıç teminatı yetersiz (maks. kaldıraç ~3x)" : "Bakım teminatı yetersiz";
  }
  const lev = nw === 0n || coll === 0n ? 0 : Number((notional * 100n) / coll) / 100;
  const liq = nw === 0n ? null : liquidationPrice(m, { size: nw, entryPrice: newEntry, collateral: coll });
  return { ok: !reason, reason, fill, fee, newSize: nw, newEntry, newCollateral: coll, notional, leverage: lev, liqPrice: liq };
}

/** Pozisyon açıkken çekilebilecek azami teminat (başlangıç teminatı korunarak). */
export function maxWithdrawable(m: MarketState, p: PositionState, index: bigint): bigint {
  if (p.size === 0n) return p.collateral;
  const req = bpsUp(notionalUp(abs(p.size), index), m.initMarginBps);
  const eq = equity(p, index);
  const free = eq - req;
  if (free <= 0n) return 0n;
  return free < p.collateral ? free : p.collateral;
}

export function traderUpnlScaled(m: MarketState, price: bigint): bigint {
  return m.longOi * price - m.longCost + (m.shortCost - m.shortOi * price);
}
/** Settle edilmemiş funding (+ = trader'lar havuza borçlu), aşağı yuvarlı (engine.rs pending_funding). */
export function pendingFunding(m: MarketState): bigint {
  return mulDiv(m.fundingIndex * skewOf(m) - m.sizeIdxSum, 1n, SIZE_SCALE * INDEX_SCALE, false);
}
export function poolValueForWithdraw(m: MarketState, price: bigint): bigint {
  const owed = traderUpnlScaled(m, price);
  const o = owed > 0n ? mulDiv(owed, 1n, SIZE_SCALE, true) : 0n;
  const pf = pendingFunding(m);
  const payable = pf < 0n ? -pf : 0n;
  const v = m.lpAssets - o - payable;
  return v > 0n ? v : 0n;
}
/** LP çıkışında korunması gereken asgari havuz: skew rezervi ile %10 brüt örtünün büyüğü. */
export function lpMinReserve(m: MarketState, price: bigint): bigint {
  const reserve = bpsUp(notionalUp(abs(skewOf(m)), price), m.lpReserveBps);
  const cover = bpsUp(notionalUp(m.longOi > m.shortOi ? m.longOi : m.shortOi, price), POOL_COVER_BPS);
  return reserve > cover ? reserve : cover;
}

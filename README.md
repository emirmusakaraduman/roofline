# Roofline

**Onchain housing-index perpetuals on Solana.** Hedge a falling local housing market, or get exposure to one you can't afford to enter yet, against a liquidity pool, with no order book and no off-chain matching.

![Network](https://img.shields.io/badge/network-Solana%20devnet-9945FF)
![Anchor](https://img.shields.io/badge/Anchor-0.32-blue)
![Status](https://img.shields.io/badge/status-unaudited-red)
![License](https://img.shields.io/badge/license-MIT-green)

> **Unaudited. Devnet only. Not real money.**
> The code passed several rounds of *internal* review (see [`audit/AUDIT.md`](audit/AUDIT.md)). It has **not** been reviewed by an independent security firm. Do not deploy to mainnet or use real funds.

**Live demo:** <https://roofline-gold.vercel.app>. Set Phantom or Solflare to devnet and use the faucet button (top right) to get test USDC.
**Demo script:** [`DEMO.md`](DEMO.md) · **Progress log:** [`PROGRESS.md`](PROGRESS.md)

---

## Contents

1. [Why Roofline](#why-roofline)
2. [How it works](#how-it-works)
3. [Architecture](#architecture)
4. [Programs and instructions](#programs-and-instructions)
5. [Pricing, funding and risk parameters](#pricing-funding-and-risk-parameters)
6. [Oracle design](#oracle-design)
7. [Security model](#security-model)
8. [Deployed addresses (devnet)](#deployed-addresses-devnet)
9. [Quick start](#quick-start)
10. [Testing](#testing)
11. [Full devnet deployment](#full-devnet-deployment-your-own-keys)
12. [Repository layout](#repository-layout)
13. [Known limitations](#known-limitations)

---

## Why Roofline

For most households, a home is the largest asset they own, or the largest one they are trying to buy. Yet there is almost no way to take a position on local housing prices without buying property.

| You are… | You want… | Position |
|---|---|---|
| A homeowner worried about a local price decline | Protection against losing equity | **Short** |
| A saver who is priced out for now | Exposure to the market you plan to enter | **Long** |

Roofline tracks the **S&P CoreLogic Case-Shiller New York metro index** (FRED series `NYXRSA`) with a perpetual contract. The counterparty to every trade is a liquidity pool (LP vault); traders never need a matching counterparty.

Collateral is a project-owned devnet test USDC (SPL Token, 6 decimals, no freeze authority).

## How it works

1. **An index arrives monthly.** Case-Shiller is published once a month with roughly a two-month lag. Three independent publishers fetch it and submit it to an on-chain oracle; a 2-of-3 median is finalized for that period.
2. **The perp price moves intraday.** Between index prints, the price is set by **market imbalance (skew)**, not by the index alone. If longs outweigh shorts, the mark trades at a premium; funding pushes it back toward the index.
3. **Traders deposit collateral and open positions** up to ~3x leverage, against the LP vault.
4. **Liquidity providers** deposit USDC, earn trading fees and funding, and bear net trader PnL.
5. **Keepers** liquidate under-collateralized positions and earn half of the liquidation fee.

## Architecture

```mermaid
flowchart LR
  FRED[(FRED NYXRSA<br/>monthly, ~2 month lag)] --> P1[Publisher 1]
  FRED --> P2[Publisher 2]
  FRED --> P3[Publisher 3]
  P1 & P2 & P3 -->|submit / finalize<br/>2-of-3 median| O[roofline_oracle<br/>FeedState: value, period, status]
  O -->|OracleView: value, period, ts, status| M[roofline_perp<br/>Market · Position · LP vault]
  U[Trader / LP<br/>Phantom · Solflare] --> UI[app/ Next.js]
  UI -->|instructions| M
  UI -->|reads| O
  UI -->|/api/faucet| F[Faucet<br/>mint authority server-side]
  F -->|mint_to| MINT[(Test USDC mint)]
  K[Keeper bot] -->|liquidate| M
  M --- V[(Vault + LP share mint)]
```

The perp program depends on the oracle only through a narrow interface, `OracleView { value, period, published_ts, status }`. Swapping the oracle for Pyth, RedStone or any other source later is a single-module change.

## Programs and instructions

### `roofline_oracle`: M-of-N index oracle

| Instruction | Who can call | Purpose |
|---|---|---|
| `initialize_feed` | Anyone (first caller becomes feed admin) | Create config and feed PDAs |
| `open_round` | Registered publisher | Open the next period's round |
| `submit` / `update_submission` | Registered publisher | Submit, or correct before finalization, one value per period |
| `finalize` | Anyone | Take the median of ≥ M agreeing submissions; trip the circuit breaker on large jumps |
| `propose_config_change` / `execute_config_change` / `cancel_config_change` | Admin (multisig) | Change publishers and threshold, behind a timelock |
| `propose_param_change` | Admin (multisig) | Change deviation / staleness limits, behind a timelock |
| `resume_feed` | Admin (multisig) | Clear a `Halted` state |
| `skip_period` | Admin (multisig), only if the feed is stale | Recover a feed stuck on an unfinalizable period |
| `close_round` | Registered publisher | Reclaim rent of a finalized round |

### `roofline_perp`: perpetual market and LP vault

| Instruction | Who can call | Purpose |
|---|---|---|
| `initialize_market` / `set_paused` | Admin (multisig) | Create a market; emergency pause |
| `init_position` / `close_position_account` | Owner | Open / close a position account |
| `deposit_collateral` / `withdraw_collateral` | Owner | Move margin in and out |
| `open_or_modify_position` / `close_position` | Owner | Trade at the skew-adjusted fill price |
| `liquidate` | Anyone (keeper) | Liquidate positions below maintenance margin |
| `settle_funding` | Anyone | Realize accrued funding |
| `init_lp_position` / `lp_deposit` / `lp_withdraw` | LP | Provide and withdraw liquidity (with cooldown) |

## Pricing, funding and risk parameters

**Pricing** is oracle-anchored with a skew premium (Synthetix v2 style):

```
skew  = long_OI − short_OI                      (in index units)
mark  = index × (1 + skew / skew_scale)
fill  = index × (1 + avg(skew_before, skew_after) / skew_scale)
```

**Funding** accrues at a rate proportional to skew, capped, and is tracked per position through `last_funding_index`:

```
funding_rate += (skew / skew_scale) × max_funding_velocity × dt
```

**Default market parameters**

| Parameter | Value |
|---|---|
| Max leverage | ≈ 3x (initial margin 33%, maintenance margin 15%) |
| Trading fee | 0.1% |
| Liquidation fee | 2% (half to the liquidator) |
| Max open interest | 2,000 index units per side |
| Max skew | 1,000 index units (`max_oi × 2 ≤ skew_scale` enforced) |
| LP withdrawal cooldown | 120 s (devnet demo value) |
| Pool cover | LP assets must cover 20% of the larger side's notional |

**Math rules:** all arithmetic is `checked_*` or widened to `i128`; there is no `unwrap()` in program code; rounding always favors the protocol (payouts round down, charges round up). `overflow-checks = true` is set in the release profile.

## Oracle design

Why a custom oracle: no mainstream oracle network offers a housing-index feed, and Switchboard has been shut down. The oracle is intentionally small and sits behind an interface.

- **M-of-N finalization.** Each period (`YYYYMM`) holds one finalized value. Submissions that deviate from the median by more than `max_round_deviation_bps` (default 50 bps) are discarded; if fewer than M remain, the round does not finalize.
- **Circuit breaker.** A period-over-period change above `max_period_change_bps` (default 500 bps) sets the feed to `Halted`. Only the admin multisig can resume it.
- **Staleness.** If no value is finalized within `max_staleness_secs` (default 75 days), the feed reads as `Stale`.
- **Timelocked governance.** Publisher-set, threshold and limit changes require a proposal and a waiting period (48 h with the `production` feature; 60 s on the devnet demo).
- **Update-pending lock.** To defend against trading ahead of a known update, the market blocks trades, withdrawals and liquidations while a new value is pending (max 7 days; a publisher cannot extend it by reopening).
- **Reduce-only on bad data.** When the feed is `Stale`, positions can only be reduced or closed. `Halted` is stricter still, see [spec deviations](#deviations-from-the-original-spec).

## Security model

Roofline was built security-first and reviewed internally over five rounds. Highlights:

- **Account validation:** Anchor constraints everywhere (`has_one`, `seeds` + stored `bump`, `Signer`, `token::mint`, `token::authority`, `Program<'info, Token>`). No `init_if_needed`; no arbitrary CPI; hard-wired program IDs. `UncheckedAccount` only with justification.
- **Mint and vault binding:** market, vault and LP mint are bound to each other, so collateral cannot be deposited in another mint. The vault uses internal accounting, so direct token donations cannot inflate LP share price.
- **LP protections:** minimum first deposit (1 USDC) against share-inflation attacks; share-based cooldown that cannot be bypassed by transferring LP tokens; settled-funding valuation.
- **Governance:** the market admin, oracle admin and the upgrade authority of both programs are a **Squads v4 2-of-3 multisig** vault on devnet.
- **Secrets:** no private keys, seed phrases or API keys in the repo. `.env*` and `keys/` are gitignored; the faucet's mint authority stays server-side.

**Internal audit status** (details, severity, file:line and fix status in [`audit/AUDIT.md`](audit/AUDIT.md)):

- Open Critical / High / Medium: **0** at the time of writing.
- Findings across rounds included two High-severity oracle-latency and exit-ordering issues (front-running a known update; exiting at a stale price during the lock). Both were fixed with the update-pending lock and verified with proof-of-concept regression tests.
- Accepted risks are documented, not hidden. For example, a trader can still try to exploit the lag between FRED publishing a value and the publishers finalizing it on chain (F-02), mitigated by skew pricing, OI/skew caps, pool cover and the lock.

> **Independence caveat.** Per the project plan, review should be done by a clean session separate from the one that wrote the code. Some rounds were run by the authoring session and are explicitly labeled as not independent. A real independent re-verification and a professional audit are **mandatory before any mainnet use.**

### Deviations from the original spec

These are deliberate and justified in `AUDIT.md`:

1. `Halted` oracle blocks reduce-only trades too (not just increases), so a trader cannot cash out at the suspicious price that tripped the breaker. `Stale` still allows reduce-only.
2. The update-pending lock (≤ 7 days) pauses trades, withdrawals and liquidations to prevent exits at a soon-to-be-outdated price. Cost: bad debt risk during the lock is accepted.
3. `paused` stops withdrawals, closes, LP withdrawals and liquidations. This is an emergency tool controlled by the multisig; mainnet would need a timelock or exit path.
4. The collateral mint is validated (6 decimals, no freeze authority) but not hard-coded, since it is a governance choice at market creation.

## Deployed addresses (devnet)

| What | Address |
|---|---|
| `roofline_oracle` program | `AVoNFULDAHZiAmpkz9RzkN4ELeeNZU2FoRLR1hBQRsrq` |
| `roofline_perp` program | `8oTayAzX6HyDjVDkQZjsTCYSM7zJj2eJ3fF9reB9ue8i` |
| Oracle config (feed `NYXRSA4`) | `FQkdL9QceK2ukvBdRZChhEznrU6S7UexVTWvgjm3z1Cg` |
| Oracle feed | `HJAbQc9QmwwBPS1bbC23zeM14FhFxLPAxgSDtksp6wq1` |
| Test USDC mint | `7qVYzJBZP2BkowXMaLDRb7qqRD2AruzeSsfGSj5pHPQW` |
| Market | `9nLiMacRE7yar2TUwg7sSC4JYa3ifLPHp51WcUauijzR` |
| Vault | `6iaXDJPCYQwTRwtknvFEsCgPSaX2qXCwjv9eVj1vbjX5` |
| LP share mint | `AToRDNxNMww4rhQ8UWUDLHHV2b5m6eBsBNgFnKNAydaj` |
| Squads multisig (2-of-3) / vault (upgrade authority, admin) | `Pc44JAFCbfX8ScWAkkjmaL3XhpD7nypQfQnQteABwyX` / `AzHKwxiaQuwQAK4Desa2SBfwVsv1S8RDxHrTo7XvFiW7` |

All addresses live in [`config/devnet.json`](config/devnet.json) (no secrets; the UI uses a copy at `app/src/config/devnet.json`). Latest finalized period on chain: **202609 = 351.779522**.

## Quick start

**Requirements:** Node 20+ (tested on 24), Phantom or Solflare set to devnet with a little devnet SOL. Building the programs additionally needs WSL/Linux, Rust, Anchor 0.32.x and the Solana 4.4.x toolchain; **you do not need any of that to run the UI**, because the programs are already deployed.

### Run the app

```powershell
cd app
npm install
Copy-Item .env.local.example .env.local   # set FAUCET_KEYPAIR_PATH (see below)
npm run dev                                # http://localhost:3000
```

- **Faucet:** `FAUCET_KEYPAIR_PATH` must point to the test mint's **mint authority** key. It is read only on the server (`/api/faucet`), never sent to the client, and is not in the repo. Without it the app still works in read-only mode; or deploy your own mint and market (see below).
- **Test wallet (dev only, optional):** set `NEXT_PUBLIC_TEST_WALLET_SECRET=[...]` in `.env.local` to get a "Test Wallet (devnet)" entry without a browser extension. This variable is bundled into the client, so **only ever use a throwaway devnet key**.
- **RPC:** the public devnet RPC rate-limits often. Set `NEXT_PUBLIC_RPC_URL` to your own devnet endpoint (mainnet and testnet URLs are rejected).

### Run the keeper (liquidation bot)

```powershell
npm install
npm run keeper -- --once --dry-run     # one scan, report only
npm run keeper                          # continuous (POLL_INTERVAL_SECS, default 15)
```

Environment: `SOLANA_RPC_URL`, `KEEPER_KEYPAIR_PATH` (default `keys/keeper.json`; needs only devnet SOL). The keeper scans open positions, **simulates** each liquidation against the on-chain program, and sends only transactions that will succeed. `--aggressive` simulates every position.

## Testing

```powershell
npm install
npm run test:publisher     # publisher unit tests
npm run test:keeper        # health math and error classification
cd app; npm run lint; npm run typecheck; npm run test:golden
```

`test:golden` checks the TypeScript math in the UI against the Rust engine using shared golden vectors (220 vectors, `tests/golden/math_vectors.json`).

Programs (in WSL/Linux):

```bash
CARGO_TARGET_DIR=$HOME/rl-target-main cargo test --workspace --lib   # unit tests
anchor build
cd tests && cargo test --test oracle --test perp                     # LiteSVM integration
cargo clippy --workspace --all-targets -- -D warnings
cargo audit
```

| Layer | What it covers |
|---|---|
| **Unit (Rust)** | Pricing, funding, margin, liquidation and LP-share math; boundaries (0, max, overflow) |
| **Integration (LiteSVM)** | Full lifecycle against the real SBF binaries: LP deposit → open long/short → new oracle period → funding → liquidation → close → LP withdraw |
| **Negative tests** | One test per attack: wrong signer, fake oracle account, fake mint, another user's position, stale/halted oracle, double submission, below-threshold finalize, early timelock execution, trading while paused, LP cooldown bypass |
| **Exploit PoCs** | Reproductions of every reviewed finding, kept as regression tests (`tests/poc_*.rs`) |
| **Fuzz (Trident)** | Random instruction sequences with invariants: vault solvency, no unbacked withdrawals from LP, `long_OI`/`short_OI` equal to the sum of positions (see `fuzz/README.md`) |
| **Static** | `clippy -D warnings`, `cargo audit` (accepted advisories documented in `AUDIT.md` F-13) |

> **Do not run `cargo update`.** `Cargo.lock` is pinned for the SBF toolchain (Cargo 1.84); newer crates requiring `edition2024` break the build.

## Full devnet deployment (your own keys)

1. Generate `keys/deployer.json`, `admin.json`, `publisher-1..3.json` (`keys/` is gitignored; never commit it). Fund the deployer with ~10 devnet SOL.
2. Build the programs as **SBPF v3** (devnet no longer accepts v0–v2): `cargo-build-sbf --arch v3 --manifest-path programs/<p>/Cargo.toml --sbf-out-dir target/deploy-v3`, then `solana program deploy ... --url devnet`. Always pass `--url devnet` explicitly.
3. `npx ts-node scripts/init-feed.ts` to create the feed. For each publisher: `ENV_FILE=.env.publisherN npx ts-node publisher/src/index.ts` (a FRED API key goes in the gitignored `.env.publisherN`; template: `.env.example`).
4. `npx ts-node scripts/setup-devnet.ts` creates the test mint, the market and the first LP deposit (≥ 1 USDC), and writes `config/devnet.json` plus the UI copy.
5. `scripts/setup-multisig.ts` creates the Squads multisig; `scripts/migrate-admin-multisig.ts` and `scripts/upgrade-via-squads.ts` hand over authority and upgrade through proposals.
6. Verify: `npx ts-node scripts/show-feed.ts`, then the end-to-end smoke test `./app/node_modules/.bin/tsx --tsconfig app/tsconfig.json scripts/e2e-devnet.ts` (throwaway wallet: faucet → collateral → open/close short and long → withdraw → LP deposit/withdraw).

An alternative index source, Turkey's TCMB EVDS Istanbul housing index, can be selected with `INDEX_SOURCE=tcmb` and `TCMB_EVDS_API_KEY`. It is tested against recorded responses only, not live EVDS.

## Repository layout

```
programs/roofline_oracle   Anchor: M-of-N index oracle
programs/roofline_perp     Anchor: perp market + LP vault
publisher/                 TypeScript: fetches the index, submits signed values
keeper/                    TypeScript: liquidation bot
app/                       Next.js + wallet-adapter UI (Trade, Liquidity, Oracle) + faucet
tests/                     LiteSVM integration, negative tests, exploit PoCs, golden vectors
trident-tests/             Trident fuzz harness (see fuzz/README.md)
scripts/                   Deployment, multisig and smoke-test scripts
audit/                     AUDIT.md, review brief, tool logs
config/                    Public devnet addresses
```

## Known limitations

- **Devnet only, unaudited.** See the banner above.
- **Central points that remain on devnet:** all three multisig members' keys are on one machine, and the market/oracle `admin` is fixed at creation (changing it requires a new feed). Mainnet needs separately owned signers and a nonzero Squads timelock.
- **Monthly oracle.** Latency between FRED publication and on-chain finalization is an accepted structural risk (F-02), mitigated but not eliminated.
- **Liquidations are rare on devnet.** The index updates monthly, so liquidation conditions do not arise on their own. The on-chain liquidation logic is covered by LiteSVM tests, and the keeper's scan-and-simulate path was verified against the live program, but a live "LIQUIDATED" event has not been observed on devnet.
- **Backfilling.** If the chain falls more than a month behind, months must be finalized in order; the publisher only fetches the source's latest month.
- **Faucet is for local/devnet demos.** It rate-limits per wallet and globally, mints only the test token, and should not be deployed anywhere that exposes a real mint authority.
- **Pause is blunt.** `paused` also stops exits; acceptable on devnet with a multisig admin, not for mainnet.

---

## License

[MIT](LICENSE). The software is provided as is, without warranty. It is unaudited and intended for devnet use only.

---

*Roofline is an experimental research project. Nothing here is financial advice.*

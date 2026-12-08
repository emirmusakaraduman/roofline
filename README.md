<div align="center">

# 🏠 Roofline

### Onchain housing-index perpetuals on Solana

Hedge a falling local housing market, or get exposure to one you can't afford to enter yet.
Trade against a liquidity pool. No order book, no off-chain matching, no property required.

![Network](https://img.shields.io/badge/network-Solana%20devnet-9945FF?logo=solana&logoColor=white)
![Anchor](https://img.shields.io/badge/Anchor-0.32-blue)
![Rust](https://img.shields.io/badge/programs-Rust-orange?logo=rust)
![Next.js](https://img.shields.io/badge/app-Next.js-black?logo=nextdotjs)
![Oracle](https://img.shields.io/badge/oracle-2--of--3%20multi--publisher-1f9d6b)
![Status](https://img.shields.io/badge/status-unaudited-red)
![License](https://img.shields.io/badge/license-MIT-green)

**[Live demo](https://roofline-gold.vercel.app)** · **[Demo script](DEMO.md)** · **[Internal audit](audit/AUDIT.md)** · **[Progress log](PROGRESS.md)**

<img src="docs/images/app-trade.png" alt="Roofline trade page: Case-Shiller New York index chart, mark price, funding, and long/short form" width="900">

<sub>The trade page on devnet. The interface text is currently in Turkish.</sub>

</div>

> [!WARNING]
> **Unaudited. Devnet only. Not real money.**
> The code went through several rounds of *internal* review ([`audit/AUDIT.md`](audit/AUDIT.md)). It has **not** been reviewed by an independent security firm. Do not deploy to mainnet or use real funds.

---

## Table of contents

1. [Why Roofline](#why-roofline)
2. [At a glance](#at-a-glance)
3. [How it works](#how-it-works)
4. [Architecture](#architecture)
5. [Product tour](#product-tour)
6. [A worked example](#a-worked-example)
7. [Pricing and funding](#pricing-and-funding)
8. [The oracle](#the-oracle)
9. [Liquidations and the keeper](#liquidations-and-the-keeper)
10. [Liquidity providers](#liquidity-providers)
11. [Programs, instructions and accounts](#programs-instructions-and-accounts)
12. [Security model](#security-model)
13. [Deployed addresses (devnet)](#deployed-addresses-devnet)
14. [Quick start](#quick-start)
15. [Testing](#testing)
16. [Full devnet deployment](#full-devnet-deployment-your-own-keys)
17. [Repository layout and tech stack](#repository-layout-and-tech-stack)
18. [Roadmap](#roadmap)
19. [Known limitations](#known-limitations)
20. [License](#license)

---

## Why Roofline

For most households a home is the largest asset they own, or the largest one they are trying to buy. Yet there is almost no way to take a position on local housing prices without buying property.

| You are… | You want… | Position |
|---|---|---|
| A homeowner worried about a local price decline | Protection against losing equity | **Short** |
| A saver who is priced out for now | Exposure to the market you plan to enter | **Long** |

Roofline tracks the **S&P CoreLogic Case-Shiller New York metro index** (FRED series `NYXRSA`) with a perpetual contract. The counterparty to every trade is a liquidity pool, so a trader never has to find a matching counterparty.

## At a glance

| | |
|---|---|
| **Market** | Perpetual on a monthly housing index (default: Case-Shiller New York) |
| **Counterparty** | LP vault, no order book |
| **Collateral** | Project-owned devnet test USDC (SPL Token, 6 decimals, no freeze authority) |
| **Leverage** | Up to ≈ 3x (33% initial margin, 15% maintenance) |
| **Price discovery** | Index anchored, with a skew premium and funding that pulls price back to the index |
| **Oracle** | Own M-of-N oracle: 3 independent publishers, 2-of-3 median, circuit breaker, timelocked governance |
| **Liquidations** | Permissionless; a keeper earns half of the 2% fee |
| **Governance** | Squads v4 2-of-3 multisig is admin and upgrade authority |
| **Safety** | Checked math everywhere, a negative test per attack class, Trident fuzzing, five internal review rounds |

## How it works

1. **The index arrives monthly.** Case-Shiller is published once a month with a lag of roughly two months. Three independent publishers fetch it and submit it to the on-chain oracle. A 2-of-3 median is finalized for that period.
2. **The perp price moves intraday.** Between index prints, price is set by **market imbalance (skew)**, not by the index alone. When longs outweigh shorts the mark trades at a premium, and funding pushes it back toward the index.
3. **Traders deposit collateral and open positions** up to about 3x, against the LP vault.
4. **Liquidity providers** deposit USDC, earn fees and funding, and bear net trader PnL.
5. **Keepers** liquidate positions that fall below maintenance margin and earn half of the liquidation fee.

## Architecture

```mermaid
flowchart LR
  subgraph SRC["Data sources"]
    FRED[("FRED NYXRSA<br/>monthly, ~2 month lag")]
    TCMB[("TCMB EVDS<br/>optional alt source")]
  end

  subgraph PUB["publisher/ (3 independent services)"]
    P1["Publisher 1<br/>own key + own keypair"]
    P2["Publisher 2"]
    P3["Publisher 3"]
  end

  subgraph CHAIN["Solana devnet"]
    O["roofline_oracle<br/>M-of-N median, breaker, timelock"]
    M["roofline_perp<br/>Market, Positions, pricing, funding"]
    V[("Vault<br/>USDC collateral + LP assets")]
    LPM[("LP share mint")]
    SQ["Squads 2-of-3 multisig<br/>admin + upgrade authority"]
  end

  subgraph USERS["Users"]
    T["Trader"]
    L["Liquidity provider"]
    K["keeper/<br/>liquidation bot"]
  end

  UI["app/ Next.js<br/>Trade, Liquidity, Oracle"]
  F["/api/faucet<br/>mint authority server-side"]

  FRED --> P1 & P2 & P3
  TCMB -.-> P1
  P1 & P2 & P3 -->|"submit, finalize"| O
  O -->|"OracleView: value, period, ts, status"| M
  M --- V
  M --- LPM
  T & L --> UI
  UI -->|"instructions"| M
  UI -->|"reads"| O
  UI --> F
  K -->|"liquidate"| M
  SQ -.->|"controls"| O
  SQ -.->|"controls"| M
```

The perp program depends on the oracle only through a narrow interface, `OracleView { value, period, published_ts, status }`. Replacing the oracle with Pyth, RedStone or another source later is a single-module change.

<details>
<summary><b>Overview card</b></summary>

<img src="docs/images/architecture-card.png" alt="Roofline architecture overview card" width="800">

</details>

### Who controls what

```mermaid
flowchart TB
  MS["Squads v4 multisig<br/>2-of-3 members"] --> VA["Multisig vault PDA"]
  VA -->|"upgrade authority"| OP["roofline_oracle program"]
  VA -->|"upgrade authority"| PP["roofline_perp program"]
  VA -->|"admin"| OC["OracleConfig<br/>publishers, threshold, limits, resume_feed, skip_period"]
  VA -->|"admin"| MK["Market<br/>set_paused, initialize_market"]
  PUBK["Publisher keypairs x3"] -->|"submit, open_round"| OC
  ANY["Anyone"] -->|"finalize, liquidate, settle_funding"| OP
  ANY --> PP
```

## Product tour

<table>
<tr>
<td width="50%">

**Trade** (shown at the top)

Index chart with the on-chain index and mark price, funding, open interest and skew. Two scenario cards pre-fill a short (homeowner) or long (saver) ticket. The form shows estimated fill price, fee, notional, leverage and **liquidation price** before you sign.

</td>
<td width="50%">

**Liquidity**

Pool value, LP share price, net exposure, utilization and unrealized trader PnL. Deposit and withdraw liquidity, with the cooldown countdown visible.

</td>
</tr>
<tr>
<td width="50%"><img src="docs/images/app-liquidity.png" alt="Liquidity pool page"></td>
<td width="50%"><img src="docs/images/app-oracle.png" alt="Oracle monitoring page"></td>
</tr>
<tr>
<td colspan="2">

**Oracle**

Every publisher's submission for the latest period, the finalized median, feed status, staleness meter against the 75-day limit, and the oracle's governance parameters. Anyone can verify where the number came from.

</td>
</tr>
</table>

Every page carries the "unaudited, devnet only, not real money" notice. The faucet button mints only the project's test USDC.

## A worked example

A homeowner in New York wants to hedge a possible price drop. *(Illustrative numbers; the app shows exact values, and funding and the skew premium are ignored here.)*

| Step | Value |
|---|---|
| Index (Sep 2026) | 351.78 |
| Collateral | 300 USDC |
| Leverage | ≈ 2x, so notional ≈ 600 USDC |
| Position | **Short** ≈ 1.706 index units |
| Opening fee (0.1%) | ≈ 0.60 USDC |

```
PnL(P)         = size × (entry − P)
Equity(P)      = collateral + PnL(P)
Liquidated if  Equity(P) < 15% × size × P

If the index falls 10%  (P ≈ 316.6):  PnL ≈ +60 USDC,  equity ≈ 360 USDC
Short liquidation price = (entry × size + collateral) / (size × (1 + 15%))  ≈ 459  (about +30%)
```

When prices fall, the short earns, and that gain offsets the equity the homeowner loses on the house. A saver would take the **long** side of the same market to gain when prices rise.

## Pricing and funding

**Pricing** is oracle-anchored with a skew premium (Synthetix v2 style):

```
skew  = long_OI − short_OI                         (index units)
mark  = index × (1 + skew / skew_scale)
fill  = index × (1 + avg(skew_before, skew_after) / skew_scale)
```

A trade that increases skew pays a worse average price, and a trade that reduces it gets a better one. The market therefore pays for its own balance.

**Funding** accrues at a skew-proportional rate and is capped, so the crowded side pays the other and price is pulled to the index:

```
funding_rate += (skew / skew_scale) × max_funding_velocity × dt
```

Each position tracks its share through `last_funding_index`. `settle_funding` is permissionless, and unsettled funding is included in LP valuation so new LPs cannot dilute existing ones.

**Default market parameters**

| Parameter | Value |
|---|---|
| Max leverage | ≈ 3x (initial margin 33%, maintenance margin 15%) |
| Trading fee | 0.1% |
| Liquidation fee | 2% (half to the liquidator, half to the pool) |
| Max open interest | 2,000 index units per side |
| Max skew | 1,000 index units (`max_oi × 2 ≤ skew_scale` enforced) |
| LP withdrawal cooldown | 120 s (devnet demo value) |
| Pool cover | LP assets must cover 20% of the larger side's notional |

**Math rules.** All arithmetic is `checked_*` or widened to `i128`. There is no `unwrap()` in program code, and errors are custom codes. Rounding always favors the protocol: payouts round down and charges round up. `overflow-checks = true` is set in the release profile.

## The oracle

No mainstream oracle network offers a housing-index feed, and Switchboard has been shut down, so Roofline ships its own. It is deliberately small and sits behind an interface.

```mermaid
sequenceDiagram
  autonumber
  participant FRED as FRED
  participant P as Publishers (3)
  participant O as roofline_oracle
  participant X as Anyone
  participant M as roofline_perp

  P->>FRED: fetch latest NYXRSA month
  P->>P: validate (not empty, NaN or negative)
  P->>O: open_round(period) + submit(period, value)
  Note over O: One submission per publisher per period.<br/>Each submit refreshes the update-pending lock
  X->>O: finalize(period)
  O->>O: median of submissions
  O->>O: drop values deviating more than 50 bps from median
  alt at least 2 agreeing submissions
    O->>O: write FeedState (value, period, ts)
    alt change vs previous period over 5%
      O->>O: status = Halted (circuit breaker)
    else
      O->>O: status = Active
    end
  else fewer than M
    O-->>X: not finalized
  end
  M->>O: read OracleView
  Note over M: Stale or Halted blocks new risk
```

### Feed status

```mermaid
stateDiagram-v2
  [*] --> Active: first period finalized
  Active --> Stale: no finalize within 75 days
  Stale --> Active: new period finalized
  Active --> Halted: period change over 5%
  Halted --> Active: admin multisig resume_feed
  Stale --> Active: admin skip_period (stuck feed)
```

| Status | New positions / increases | Reduce / close | Liquidation |
|---|---|---|---|
| **Active** | ✅ | ✅ | ✅ |
| **Stale** | ❌ | ✅ | ❌ |
| **Halted** | ❌ | ❌ (see [deviations](#deviations-from-the-original-spec)) | ❌ |

### Oracle parameters and guards

| Guard | Default | Purpose |
|---|---|---|
| Publishers / threshold | 3 / 2 (strict majority required) | No single publisher can set the value |
| `max_round_deviation_bps` | 50 bps | Drop outlier submissions |
| `max_period_change_bps` | 500 bps | Circuit breaker on implausible jumps |
| `max_staleness_secs` | 75 days | Detect dead feeds |
| Config timelock | 48 h (`production` feature) / 60 s (devnet demo) | Delay publisher-set and parameter changes |
| Update-pending lock | up to 7 days | Stops trading ahead of a known update |

### The update-pending lock

Monthly data is public the moment FRED publishes it, but the chain only learns it after publishers finalize. Someone who knows the new value could trade at the old price in between. To close that window, any `submit` marks an update as pending, and the market **blocks trades, collateral withdrawals, LP flows and liquidations until the round finalizes** (hard cap: 7 days; a publisher cannot extend it by reopening rounds).

```mermaid
flowchart LR
  A["FRED publishes<br/>new month"] --> B["First submit<br/>update_pending = true"]
  B --> C{"Round finalized?"}
  C -->|"yes"| D["Lock cleared<br/>trading resumes at new index"]
  C -->|"no, 7 days elapsed"| E["Lock expires<br/>fresh-submission rule applies"]
  B -.->|"trades, withdrawals,<br/>liquidations blocked"| F["Market locked"]
```

## Liquidations and the keeper

```mermaid
flowchart TD
  S["Keeper scans all open Position accounts"] --> H{"Equity below<br/>maintenance margin?<br/>(local filter)"}
  H -->|"no"| S
  H -->|"yes"| SIM["Simulate liquidate() against the deployed program"]
  SIM --> OK{"Simulation<br/>succeeds?"}
  OK -->|"no, e.g. NotLiquidatable<br/>or update lock"| S
  OK -->|"yes"| TX["Send liquidate transaction"]
  TX --> R["Position closed at oracle index<br/>fee = 2% of notional"]
  R --> KR["50% of fee to keeper"]
  R --> LPR["50% of fee to the pool"]
```

On-chain, `liquidate` is callable by anyone. It closes the position at the oracle index, realizes PnL against the pool, and splits the fee. The keeper just automates finding and simulating candidates so it never wastes a failed transaction.

<img src="docs/images/keeper.png" alt="Keeper dry-run output" width="760">

```powershell
npm run keeper -- --once --dry-run   # one scan, report only
npm run keeper                        # continuous (POLL_INTERVAL_SECS, default 15)
```

## Liquidity providers

LPs are the counterparty. When traders lose in aggregate the pool gains, and when they win the pool pays.

```mermaid
flowchart LR
  LPD["LP deposits USDC"] -->|"mint shares at current price"| POOL[("Pool<br/>lp_assets")]
  TR["Trader net losses,<br/>fees, funding, liq. fees"] --> POOL
  POOL -->|"pays trader net gains"| TW["Trader profits"]
  POOL -->|"after cooldown, burn shares"| LPW["LP withdraws USDC"]
```

Design points:

- **Share price** = pool value / total shares, where pool value subtracts unrealized trader profit and includes unsettled funding.
- **First-deposit protection:** minimum 1 USDC, so nobody can inflate the share price with a 1-atom deposit.
- **Donation safe:** the vault uses internal accounting, so tokens sent straight to it do not change share price.
- **Cooldown:** withdrawals wait after deposit. It is enforced on a per-position share balance, so moving LP tokens to another wallet does not bypass it.
- **Pool cover:** opening risk and withdrawing both require LP assets to cover 20% of the larger side's notional, so winners can always be paid.

## Programs, instructions and accounts

### `roofline_oracle`

| Instruction | Who can call | Purpose |
|---|---|---|
| `initialize_feed` | Anyone (first caller becomes feed admin) | Create config and feed |
| `open_round` | Registered publisher | Open the next period's round |
| `submit` / `update_submission` | Registered publisher | Submit, or correct before finalization, one value per period |
| `finalize` | Anyone | Median of agreeing submissions; trips breaker on large jumps |
| `propose_config_change` / `execute_config_change` / `cancel_config_change` | Admin (multisig) | Change publishers and threshold, behind a timelock |
| `propose_param_change` | Admin (multisig) | Change deviation and staleness limits, behind a timelock |
| `resume_feed` | Admin (multisig) | Clear `Halted` |
| `skip_period` | Admin (multisig), only if feed is stale | Recover a feed stuck on an unfinalizable period |
| `close_round` | Registered publisher | Reclaim rent of a finalized round |

### `roofline_perp`

| Instruction | Who can call | Purpose |
|---|---|---|
| `initialize_market` / `set_paused` | Admin (multisig) | Create a market; emergency pause |
| `init_position` / `close_position_account` | Owner | Open and close a position account |
| `deposit_collateral` / `withdraw_collateral` | Owner | Move margin in and out |
| `open_or_modify_position` / `close_position` | Owner | Trade at the skew-adjusted fill price |
| `liquidate` | Anyone (keeper) | Liquidate positions below maintenance margin |
| `settle_funding` | Anyone | Realize accrued funding |
| `init_lp_position` / `lp_deposit` / `lp_withdraw` | LP | Provide and withdraw liquidity (with cooldown) |

### Account model (PDAs)

```mermaid
flowchart TB
  subgraph ORACLE["roofline_oracle"]
    OC["OracleConfig<br/>seeds: config, feed_id"]
    FS["FeedState<br/>seeds: feed, feed_id"]
    RD["Round<br/>seeds: round, feed_id, period"]
    OC --- FS
    FS --- RD
  end

  subgraph PERP["roofline_perp"]
    MK["Market<br/>seeds: market, oracle_config"]
    VT["Vault token account<br/>seeds: vault, market"]
    LM["LP share mint<br/>seeds: lp_mint, market"]
    PS["Position<br/>seeds: position, market, owner"]
    LP["LpPosition<br/>seeds: lp, market, owner"]
    MK --- VT
    MK --- LM
    MK --- PS
    MK --- LP
  end

  OC -.->|"market bound to config + admin"| MK
  FS -.->|"read as OracleView"| MK
```

| Account | Holds |
|---|---|
| `OracleConfig` | admin, publishers (≤ 7), threshold, deviation / change / staleness limits, pending config change, timelock |
| `FeedState` | latest value, period, published timestamp, status, update-pending marker |
| `Round` | per-publisher submissions and timestamps, finalized flag, median |
| `Market` | parameters, long/short open interest, funding rate and index, pool assets, total collateral, paused, vault and mint links |
| `Position` | signed size (+ long, − short), entry price, collateral, last funding index |
| `LpPosition` | LP share balance and cooldown timestamp |

## Security model

Roofline was built security-first and reviewed internally over five rounds.

### Built in

- **Account validation:** Anchor constraints everywhere (`has_one`, `seeds` plus stored `bump`, `Signer`, `token::mint`, `token::authority`, `Program<'info, Token>`). No `init_if_needed`, no arbitrary CPI, hard-wired program IDs. `UncheckedAccount` only with a justification comment.
- **Mint and vault binding:** market, vault and LP mint are bound together, so collateral cannot be deposited in another mint.
- **Oracle reads:** the feed PDA and its status are always checked, and stale data is never used for pricing.
- **Closure safety:** accounts are closed with `close = …`, and closed rounds cannot be reopened.
- **Governance:** market admin, oracle admin and the upgrade authority of both programs are a **Squads v4 2-of-3 multisig** vault on devnet.
- **Secrets:** no private keys, seed phrases or API keys in the repo. `.env*` and `keys/` are gitignored, and the faucet's mint authority stays server-side.

### Attack classes covered by tests

| Class | Example defence |
|---|---|
| Missing signer / owner checks | Only registered publishers can submit; only the owner can trade or withdraw |
| Fake accounts | Fake oracle config, fake feed, fake mint and fake vault are rejected |
| Account confusion | Position PDAs bound to market and owner; one user cannot touch another's position |
| Oracle manipulation | M-of-N median, deviation filter, breaker, update-pending lock |
| Latency / front-running | Update-pending lock blocks trades, withdrawals and liquidations around updates |
| Share-price inflation | 1 USDC first deposit; internal accounting |
| Cooldown bypass | Per-position shares, not LP token balance |
| Arithmetic and rounding | Checked math, protocol-favoring rounding, boundary tests, fuzzing |
| Governance abuse | Timelocked config changes, multisig admin |
| Pause / stale / halted misuse | Reduce-only or blocked states, tested per status |

### Internal audit status

Full detail (severity, file:line, fix status) is in [`audit/AUDIT.md`](audit/AUDIT.md). At the time of writing there are **0 open Critical, High or Medium findings**. Notable results across the rounds:

| Finding | Severity | Outcome |
|---|---|---|
| LP first-depositor share inflation (F-01) | Medium | Fixed: 1 USDC minimum first deposit |
| Atomic oracle front-run (R-02) and lock weaknesses (N-01, N-02, V-01) | High / Medium | Fixed: update-pending lock, refreshed on every submit, 7-day cap |
| Silent profit clipping with no pool capacity check (N-03) | Medium | Fixed: pool-cover rule (now 20%) |
| Unsettled funding diluting LPs (N-04) | Medium | Fixed: funding included in valuation |
| LP cooldown bypass via LP token transfer (F-05) | Low | Fixed: per-position share accounting |
| Oracle latency between FRED and chain (F-02) | Medium | **Accepted**: structural, mitigated by skew pricing, caps, pool cover and the lock |

Each finding has an exploit PoC that is kept as a regression test.

> [!IMPORTANT]
> **Independence caveat.** The project plan calls for review by a clean session separate from the one that wrote the code. Some rounds were run by the authoring session and are labeled as **not independent** in `AUDIT.md`. An independent re-verification and a professional audit are **mandatory before any mainnet use**.

### Deviations from the original spec

Deliberate, with reasoning in `AUDIT.md`:

1. A `Halted` oracle blocks reduce-only trades too, not just increases, so nobody can cash out at the suspicious price that tripped the breaker. `Stale` still allows reduce-only.
2. The update-pending lock (≤ 7 days) pauses trades, withdrawals and liquidations to stop exits at a soon-to-be-outdated price. The cost, bad-debt risk during the lock, is accepted.
3. `paused` stops withdrawals, closes, LP withdrawals and liquidations. It is an emergency tool controlled by the multisig. Mainnet would need a timelock or exit path.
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

**Requirements:** Node 20+ (tested on 24), and Phantom or Solflare set to devnet with a little devnet SOL. Building the programs additionally needs WSL/Linux, Rust, Anchor 0.32.x and the Solana 4.4.x toolchain. **You do not need any of that to run the UI**, because the programs are already deployed.

### Run the app

```powershell
cd app
npm install
Copy-Item .env.local.example .env.local   # set FAUCET_KEYPAIR_PATH (see below)
npm run dev                                # http://localhost:3000
```

- **Faucet:** `FAUCET_KEYPAIR_PATH` must point to the test mint's **mint authority** key. It is read only on the server (`/api/faucet`), never sent to the client, and is not in the repo. Without it the app still works in read-only mode, or you can deploy your own mint and market (see below).
- **Test wallet (dev only, optional):** set `NEXT_PUBLIC_TEST_WALLET_SECRET=[...]` in `.env.local` to get a "Test Wallet (devnet)" entry without a browser extension. This variable is bundled into the client, so **only ever use a throwaway devnet key**.
- **RPC:** the public devnet RPC rate-limits often. Set `NEXT_PUBLIC_RPC_URL` to your own devnet endpoint (mainnet and testnet URLs are rejected).
- **Upgrades:** program upgrades need a Squads proposal with 2 signatures.

### Run a publisher

```powershell
npm install
$env:ENV_FILE=".env.publisher1"; npx ts-node publisher/src/index.ts
```

Each publisher runs independently with its own keypair and its own FRED API key (template: `.env.example`). The service fetches, validates (no empty, NaN or negative values), submits, and finalizes when it can.

### Run the keeper

See [Liquidations and the keeper](#liquidations-and-the-keeper). Environment: `SOLANA_RPC_URL`, `KEEPER_KEYPAIR_PATH` (default `keys/keeper.json`, needs only devnet SOL). `--aggressive` simulates every position instead of pre-filtering by health. `scripts/keeper-demo-setup.ts` prepares a keeper wallet and a demo trader at about 3x long.

## Testing

```powershell
npm install
npm run test:publisher     # publisher unit tests
npm run test:keeper        # health math and error classification
cd app; npm run lint; npm run typecheck; npm run test:golden
```

`test:golden` checks the TypeScript math in the UI against the Rust engine using shared golden vectors (220 vectors in `tests/golden/math_vectors.json`).

Programs (in WSL/Linux):

```bash
CARGO_TARGET_DIR=$HOME/rl-target-main cargo test --workspace --lib   # unit tests
anchor build
cd tests && cargo test --test oracle --test perp                     # LiteSVM integration
cargo clippy --workspace --all-targets -- -D warnings
cargo audit
```

<img src="docs/images/tests.png" alt="Negative test list" width="760">

| Layer | What it covers |
|---|---|
| **Unit (Rust)** | Pricing, funding, margin, liquidation and LP-share math; boundaries (0, max, overflow) |
| **Integration (LiteSVM)** | 38 oracle + 16 perp tests against the real SBF binaries, including the full lifecycle: LP deposit → open long/short → new oracle period → funding → liquidation → close → LP withdraw |
| **Negative tests** | One test per attack: wrong signer, fake oracle account, fake mint, another user's position, stale/halted oracle, double submission, below-threshold finalize, early timelock execution, trading while paused, LP cooldown bypass |
| **Exploit PoCs** | Reproduction of every reviewed finding, kept as regression tests (`tests/poc_*.rs`) |
| **Golden vectors** | 220 shared vectors keep the UI math identical to the Rust engine |
| **Fuzz (Trident)** | Random instruction sequences with invariants: vault solvency, no unbacked withdrawals from the LP, `long_OI` and `short_OI` equal to the sum of positions (see `fuzz/README.md`) |
| **Static** | `clippy -D warnings`, `cargo audit` (accepted advisories documented in `AUDIT.md` F-13) |

> [!NOTE]
> **Do not run `cargo update`.** `Cargo.lock` is pinned for the SBF toolchain (Cargo 1.84). Newer crates that require `edition2024` break the build.

## Full devnet deployment (your own keys)

1. Generate `keys/deployer.json`, `admin.json`, `publisher-1..3.json` (`keys/` is gitignored; never commit it). Fund the deployer with about 10 devnet SOL.
2. Build the programs as **SBPF v3** (devnet no longer accepts v0 to v2): `cargo-build-sbf --arch v3 --manifest-path programs/<p>/Cargo.toml --sbf-out-dir target/deploy-v3`, then `solana program deploy ... --url devnet`. Always pass `--url devnet` explicitly.
3. `npx ts-node scripts/init-feed.ts` creates the feed. Start each publisher with `ENV_FILE=.env.publisherN npx ts-node publisher/src/index.ts` (the FRED API key goes in the gitignored `.env.publisherN`).
4. `npx ts-node scripts/setup-devnet.ts` creates the test mint, the market and the first LP deposit (≥ 1 USDC), and writes `config/devnet.json` plus the UI copy.
5. `scripts/setup-multisig.ts` creates the Squads multisig. `scripts/migrate-admin-multisig.ts` and `scripts/upgrade-via-squads.ts` hand over authority and run upgrades through proposals.
6. Verify with `npx ts-node scripts/show-feed.ts`, then run the end-to-end smoke test: `./app/node_modules/.bin/tsx --tsconfig app/tsconfig.json scripts/e2e-devnet.ts` (throwaway wallet: faucet → collateral → open and close short and long → withdraw → LP deposit and withdraw).

An alternative index source, Turkey's TCMB EVDS Istanbul housing index, can be selected with `INDEX_SOURCE=tcmb` and `TCMB_EVDS_API_KEY`. It is tested against recorded responses only, not live EVDS.

## Repository layout and tech stack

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
docs/images/               README images
video/                     Demo video sources
```

| Area | Technology |
|---|---|
| On-chain programs | Rust, Anchor 0.32, SBPF v3 (Solana 4.4.x toolchain) |
| Collateral | SPL Token (test USDC, 6 decimals) |
| Governance | Squads v4 multisig |
| Testing | LiteSVM, Trident fuzzing, clippy, cargo-audit, Node test runner |
| Off-chain services | TypeScript (publisher, keeper), `@coral-xyz/anchor`, `@solana/web3.js` |
| Frontend | Next.js, `@solana/wallet-adapter` (Phantom, Solflare) |
| Data | FRED `NYXRSA` (default), TCMB EVDS (optional) |
| Hosting | Vercel (UI), Solana devnet (programs) |

## Roadmap

| Phase | Scope | Status |
|---|---|---|
| 0 | Repo skeleton, Anchor workspace, test mint | ✅ Done |
| 1 | `roofline_oracle` with unit and negative tests | ✅ Done |
| 2 | Publisher service, 3 publishers, devnet deploy with a real finalized period | ✅ Done |
| 3 | `roofline_perp`, LP vault, integration and negative tests | ✅ Done |
| 4 | Trident fuzzing and static tools | ✅ Done |
| 5 | Security review rounds, fixes, `AUDIT.md` | ✅ Done (internal) |
| 6 | Wallet UI, end-to-end on devnet | ✅ Done |
| 7 | README, architecture diagrams, demo script | ✅ Done |
| Extra | Liquidation keeper bot, Squads governance, serverless faucet | ✅ Done |
| Next | Independent clean-session re-verification and professional audit | ⬜ Required before mainnet |
| Next | Separately owned multisig signers, nonzero Squads timelock, pause with exit path | ⬜ Required before mainnet |
| Next | Pyth / RedStone adapter behind the `OracleView` interface | ⬜ Optional |
| Next | More metro markets (one market per feed) | ⬜ Optional |

## Known limitations

- **Devnet only, unaudited.** See the warning at the top.
- **Central points that remain on devnet:** all three multisig members' keys are on one machine, and the market and oracle `admin` is fixed at creation (changing it requires a new feed). Mainnet needs separately owned signers and a nonzero Squads timelock.
- **Monthly oracle.** Latency between FRED publication and on-chain finalization is an accepted structural risk (F-02), mitigated but not eliminated.
- **Liquidations are rare on devnet.** The index updates monthly, so liquidation conditions do not arise on their own. The on-chain liquidation logic is covered by LiteSVM tests, and the keeper's scan-and-simulate path was verified against the live program, but a live "LIQUIDATED" event has not been observed on devnet.
- **Backfilling.** If the chain falls more than a month behind, months must be finalized in order; the publisher only fetches the source's latest month.
- **Faucet is for local and devnet demos.** It rate-limits per wallet (5 min) and globally (60 requests per hour), mints only the test token, and should not be deployed anywhere that exposes a real mint authority.
- **Pause is blunt.** `paused` also stops exits. That is acceptable on devnet with a multisig admin, not on mainnet.

## License

[MIT](LICENSE). The software is provided as is, without warranty. It is unaudited and intended for devnet use only.

---

<div align="center">

*Roofline is an experimental research project. Nothing here is financial advice.*

</div>

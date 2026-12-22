<div align="center">

<a href="https://a37ra.github.io/solana-lending-risk/">
  <img src="docs/cusp-banner.jpeg" alt="Cusp - Solana Lending Risk Telemetry" width="100%" />
</a>

# Cusp

**`solana-lending-risk` - Open-source Rust library & CLI for cross-protocol Solana lending risk telemetry, stale-oracle detection, and on-chain liquidation execution forensics.**

[![License: MIT](https://img.shields.io/badge/License-MIT-0D9468.svg?style=flat-square)](LICENSE)
[![Rust](https://img.shields.io/badge/Rust-2021%20Lib%20%2B%20CLI-7C3AED.svg?style=flat-square&logo=rust&logoColor=white)](https://www.rust-lang.org/)
[![Solana Mainnet](https://img.shields.io/badge/Solana-Mainnet%20Read--Only-0F766E.svg?style=flat-square)](https://solana.com/)
[![Tests](https://img.shields.io/badge/cargo%20test-12%2F12%20passing-15803D.svg?style=flat-square)](#testing)

[Live Mainnet Snapshot](https://a37ra.github.io/solana-lending-risk/) &bull; [The Ecosystem Gap](#the-ecosystem-gap) &bull; [What Works Today vs. Roadmap](#what-works-today-vs-planned-roadmap) &bull; [Quickstart](#quickstart) &bull; [Rust Library](#rust-library-usage) &bull; [Mainnet Output](#live-mainnet-output)

</div>

---

## The Ecosystem Gap

Single-protocol dashboards like [Kamino's KRAF](https://kamino.com/docs/risk/kraf-dashboard) already do an excellent job visualizing Kamino-specific asset shocks, correlation stress-tests, and hypothetical historical price replays on *current* positions.

However, recent Solana volatility exposed **three ecosystem-wide blind spots** that single-protocol web UIs and closed institutional desks do not solve openly:
1. **Liquidator Centralization Risk:** During a recent [**$20.4M Solana lending liquidation wave**](https://cryptoslate.com/solanas-lending-markets-relied-heavily-on-three-addresses-during-a-20-4-million-liquidation-wave/), just **three liquidator addresses** handled the vast majority of volume across lending markets - a systemic liveness bottleneck if one operator's inventory, RPC, or signer stalls during a deeper crash.
2. **Cross-Protocol Contagion (`Kamino x Marginfi v2`):** Single-protocol UIs cannot see when the same collateral asset (or the same looped whale wallet) faces simultaneous liquidation cliffs across *both* Kamino and Marginfi competing for the exact same on-chain DEX liquidity.
3. **Actual On-Chain Execution Forensics vs. Hypothetical Simulation:** KRAF replays historical price drops against *today's* portfolio. Developers and risk researchers lack an **open-source (MIT), scriptable Rust toolkit** to reconstruct what *actually happened in on-chain transactions* during real cascades - for instance, using the [**Dec 4, 2026 drawdown**](https://solanacompass.com/news/kamino-took-0-in-bad-debt-as-liquidators-repaid-133m-on-dec-4-allez-labs-says) (reported by Allez Labs via Solana Compass: ~$13.3M repaid across ~7,000 Kamino positions with $0 bad debt) as a clean, well-documented reference benchmark to measure liquidator HHI concentration, Jito tip auction share, atomic flash-swap vs. inventory fills, and slot latency from oracle updates to fills.

| Capability | `solana-lending-risk` (MIT) | Kamino KRAF | Enterprise SaaS (Chaos / Gauntlet) |
| :--- | :---: | :---: | :---: |
| **100% Open-Source Rust Crate (`lib.rs`) + CLI** | **Yes (MIT)** | No (Closed UI) | No (Paid SaaS) |
| **Per-Asset & Correlated Price-Shock Simulation** | **Correlated live** *(per-asset M1)* | **Yes (Full Web UI)** | Yes |
| **Zero-Key CI/CD & Raw JSON/CSV Exports** | **Yes (Live)** | Limited | Enterprise only |
| **Cross-Protocol Contagion (Kamino + Marginfi v2)** | **Kamino live / Marginfi M1** | Kamino only | Separate contracts |
| **Real Tx-Level Liquidation & Centralization Forensics** | **Planned (M2)** | No *(hypothetical replay)* | Closed reports |

---

## What Works Today vs. Planned Roadmap

Scope is strictly separated between what is verified in `v0.1.0` today and what is scheduled next:

### Implemented Today (`v0.1.0` PoC)
- **Reusable Rust Library (`src/lib.rs`) + Read-Only CLI (`src/main.rs`):** Runs out of the box against the free public Solana mainnet RPC with zero API keys.
- **`klend`-Aligned Kamino Lending v2 Binary Decoders:**
  - `LendingMarket`: decodes all 32 `ElevationGroup` (eMode) slots (fails fast on RPC failure - never silently drops eMode thresholds).
  - `Reserve`: decodes `U68F60` (`Q68.60`) values, SPL mint addresses (mint-based stablecoin classification), Reserve-cached `market_price_last_updated_ts` + `STALE_RESERVE_PRICE` age flagging (`>300s`), fee-adjusted `cToken` exchange rates (`available + borrowed - protocol/referrer fees`), accrued `cumulative_borrow_rate`, and `borrow_factor_pct` (fail-fast validation on invalid decimals, rates, or borrow factors).
  - `Obligation`: recomputes mark-to-market Health Factor & LTV from raw deposit/borrow slots (`borrow_factor_pct` enforced outside eMode and waived inside eMode), with explicit `ScanDiagnostics` counters (`res_decode_err`, `obl_decode_err`, `unknown_res_refs` -> `INCOMPLETE`, `stale_reserve_prices`).
- **Independently Cross-Validated Against Kamino Official API:** Includes a self-contained real-mainnet binary golden-fixture test (`tests/golden_mainnet.rs`, run in CI) and a manual developer cross-check script (`scripts/verify_vs_kamino_api.py --stratified`). Across all 3 Kamino markets (`main`, `jlp`, `altcoin`, 89 reserves total, `res_decode_err=0`), HF matches Kamino's `refreshedStats` API within **`~0.1%` (`median <= 0.06%`)**, including stratified non-eMode positions with `borrow_factor_pct > 100` (`median dHF = 0.001%`, `median dAdjDebt = 0.001%`).
- **Correlated Drawdown Stress-Tester (`--stress-drop`):** Scales non-stablecoin collateral and non-stablecoin debt together while holding `STABLE_MINTS` assets fixed at `$1.00` (keeping `JitoSOL/SOL` and `USDC/USDT` loops naturally hedged; stablecoin depeg scenarios are not modeled in `v0.1.0`), and reports lower-bound instant bad debt.
- **Structured Exports:** Versioned `--json` (`schema_version 1.2.0`, incl. 7-band HF debt histogram & Top-10 borrower concentration), `--csv`, and XSS-escaped self-contained HTML risk dashboard (`--html docs/index.html`, featuring an interactive SVG liquidation cliff curve, 7-band HF debt distribution histogram, primary-collateral cache age transparency banner, and Top-10 whale shock profile).

### Planned Roadmap (Not Yet Built)
- **Milestone 1 (`v0.2.0`) - Cross-Protocol Engine & Contagion Map:** Full **Marginfi v2** binary decoder (`Bank` + `MarginfiAccount`), automatic discovery of all Kamino markets, cross-protocol wallet/collateral overlap summary, direct Pyth/Switchboard oracle staleness comparison, and automated verification script against official `klend` SDK.
- **Milestone 2 (`v0.3.0`) - 400ms Liquidation Execution & Centralization Replay:** Transaction-level replay engine reconstructing real historical cascades (to be validated first by reproducing the **Dec 4, 2026 ~$13.3M / ~7,000-position Kamino event**): liquidator concentration (Top-3 share / HHI), Jito tip distribution, atomic vs. inventory fills, and oracle-update-to-liquidation slot latency.
- **Milestone 3 (`v1.0.0`) - Always-On Public Observatory & Alerts:** Auto-refreshing web dashboard with historical charts + liquidator decentralization metrics, public Telegram risk-alert bot (`>95%` utilization, stale oracles, bad debt), and `crates.io` publication.

---

## Architecture

```text
+-------------------------------------------------------------------------+
|                 Solana Mainnet JSON-RPC (Public / Custom)               |
+--------------------+---------------------------------+------------------+
                     |                                 |
                     v                                 v
    [1] Market & Reserve Decoder          [2] 2-Stage Live MTM Scanner
    - LendingMarket ElevationGroups       - Stage A: 64-byte dataSlice
      (fail-fast eMode thresholds)          filters 8,800+ obligations (~2s)
    - Reserve U68F60 prices + age         - Stage B: Batched getMultipleAccounts
    - Fee-adjusted cToken rate              recomputes exact klend HF, LTV%,
    - borrow_factor_pct + borrow rate       bad debt & unknown-reserve checks
                     |                                 |
                     +----------------+----------------+
                                      v
             [3] Risk, Diagnostics & Correlated Stress-Test Engine
             - Active collateral, debt, bad debt, & integrity counters
             - Correlated shock curve (-5% / -10% / -20% / -30%)
                                      |
          +---------------------------+---------------------------+
          v                           v                           v
   Terminal Report            JSON / CSV Export        Interactive HTML Snapshot
   (CLI stdout)               (--json / --csv)         (--html docs/index.html)
```

---

## Quickstart

Requires [Rust](https://rustup.rs/) (1.75+). No `.env`, no wallet keys, no paid RPC required.

```bash
git clone https://github.com/a37ra/solana-lending-risk.git && cd solana-lending-risk
cargo run --release -- --market jlp --stress-drop 10 --html docs/index.html
```

### CLI Options

| Flag | Default | Description |
| :--- | :--- | :--- |
| `--rpc-url <URL>` | `https://api.mainnet-beta.solana.com` | Read-only Solana JSON-RPC endpoint |
| `--market <NAME>` | `jlp` | Kamino Lending market: `jlp`, `altcoin`, or `main` |
| `--min-debt <USD>` | `100` | Minimum borrower debt in USD (filters dust) |
| `--top <N>` | `10` | Number of highest-risk positions to display |
| `--stress-drop <PCT>` | `10` | Correlated non-stablecoin drawdown shock in `%` |
| `--json <PATH>` | *(none)* | Export full structured report (`schema_version 1.2.0`) as JSON |
| `--csv <PATH>` | *(none)* | Export all evaluated positions as CSV |
| `--html <PATH>` | *(none)* | Generate self-contained, XSS-escaped interactive HTML dashboard |

---

## Rust Library Usage

All core decoders and risk routines are exposed via `src/lib.rs`:

```rust
use solana_lending_risk::kamino::KaminoMarket;
use solana_lending_risk::rpc::SolanaRpcClient;

let rpc = SolanaRpcClient::new("https://api.mainnet-beta.solana.com");
let egroups = rpc.fetch_kamino_elevation_groups(KaminoMarket::Jlp)?;
let (reserves, _decode_errs) = rpc.fetch_kamino_reserves(KaminoMarket::Jlp, now_unix_ts)?;
```

---

## Live Mainnet Output & Kamino API Cross-Validation

Captured from Solana mainnet (`https://api.mainnet-beta.solana.com`, **2026-12-22 11:46:03 UTC**, Slot `484588190..484588207`, `Kamino JLP Market`, `--top 20 --stress-drop 10` - matching the live [`docs/index.html`](https://a37ra.github.io/solana-lending-risk/) snapshot):

```text
[1] RESERVE UTILIZATION & LIQUIDITY (7 reserves)
Asset           Price     Age   Available    Borrowed   Util%   LTV/LT Status
------------------------------------------------------------------------------------------
USDC          $0.9998     76s      $1.51M     $13.47M   89.9%   0/0    HIGH_UTIL
USDT          $0.9989    283s     $157.6K      $1.46M   90.2%   0/0    HIGH_UTIL
PYUSD         $0.9997    646s      $47.0K      $1.05M   95.7%   0/0    CRITICAL_UTIL
USDG          $1.0000  61266s      $35.6K     $354.7K   90.9%   0/0    STALE_RESERVE_PRICE
USD1          $0.9991   2924s       $0.00       $2.3K  100.0%   0/0    STALE_RESERVE_PRICE
SOL          $57.6682   2875s       $0.05       $0.00    0.0%   0/0    OK
JLP           $3.2386   4140s     $26.61M       $0.00    0.0%  84/85   STALE_RESERVE_PRICE

[2] MARK-TO-MARKET RISK SUMMARY (min_debt >= $100)
  Obligations scanned : 8843 total | 1800 active borrowers | 1443 dust borrowers (<$100)
  Active collateral   : $24.08M | Active debt: $15.73M | Top-10 borrowers: $6.47M (41.1%)
  Bad debt            : $0.00 (0 pos) | Liquidatable (<1.00): 0 positions | $0.00
  Critical (1.00-1.05): 1 positions | $51.8K
  Watch    (1.05-1.15): 885 positions | $6.03M
  Scan diagnostics    : res_decode_err=0 | obl_decode_err=0 | unknown_res_refs=0 | stale_reserve_prices=4

[3] TOP AT-RISK POSITIONS (HF < 1.15 ranked by severity & USD debt exposure)
Obligation           HF    LTV%   Collateral         Debt    BadDebt Status
--------------------------------------------------------------------------------------
28VL7W..4LoE     1.0291   82.6%       $62.8K       $51.8K      $0.00 CRITICAL
CwH2sk..EcLa     1.1292   75.3%       $1.52M       $1.14M      $0.00 WATCH
Hv2e5k..hRM6     1.1418   74.4%       $1.52M       $1.13M      $0.00 WATCH
HXc68b..GgKP     1.0991   77.3%      $538.3K      $416.3K      $0.00 WATCH
6acrat..B48n     1.1183   76.0%      $250.7K      $190.6K      $0.00 WATCH

[4] CORRELATED DRAWDOWN STRESS TEST (non-stablecoin shock: -10.0%)
  Drop%         At Risk   Newly <1.0   Debt at Risk   % Market     LB BadDebt
  ----------------------------------------------------------------------------
  -5.0                1            1         $51.8K       0.3%          $0.00
  -10.0             799          799         $2.94M      18.7%          $0.00
  -20.0            1095         1095         $8.39M      53.4%          $1.6K
  -30.0            1406         1406        $12.39M      78.8%        $560.5K
```

### Independent Cross-Validation vs. Kamino Official `refreshedStats` API
Reproducible locally via `python scripts/verify_vs_kamino_api.py --report <json> --sample 15 --stratified` *(manual dev script calling Kamino's undocumented public API; CI relies solely on the self-contained golden fixture `tests/golden_mainnet.rs`)*:

```text
Kamino Main Market - stratified sample (slot 484261898..484262124):
Includes non-eMode borrow_factor > 100% (BF=1.01x..1.09x), eMode=1, and HF ~1.00:
Obligation     Mode        Rust HF   API HF    dHF%  dAdjD%
------------------------------------------------------------
FLFUNZ..tYbR   BF=1.01x     1.0058   1.0058   0.00%   0.00%
23HUss..my9b   BF=1.09x     1.0162   1.0162   0.00%   0.02%
FfE5Wk..veeh   eMode=1      1.0008   1.0009   0.00%   0.00%
2oVwvV..qXAs   eMode=1      1.0019   1.0019   0.00%   0.00%
Dx2voa..rBtZ   BF=1.00x     1.0029   1.0029   0.00%   0.00%
------------------------------------------------------------
Main Market (15 stratified pos): median dHF=0.001% max dHF=0.008% | median dAdjDebt=0.001%
JLP Market  (15 live pos)      : median dHF=0.056% max dHF=0.057% | median dDebt=0.001%
```

> **Why JLP shows a constant `~0.056%` HF offset while `dDebt = 0.001%`:**
> Kamino's `refreshedStats` API evaluates positions using fresh live Scope/Pyth oracle prices, whereas our read-only CLI reads each `Reserve` account's on-chain cached price (`market_price_last_updated_ts`). On `JLP`, the Reserve cache was `~805s` old at scan time (`-0.06%` price drift vs. live oracle), shifting every JLP-backed obligation's HF uniformly by `~0.056%` while accrued borrow-rate math matches to `0.001%`. Direct Pyth/Switchboard oracle reading is scheduled for Milestone 1.

> **Modeling Notes:**
> 1. Reserve prices are read from the latest on-chain `Reserve` refresh (`market_price_last_updated_ts`); `STALE_RESERVE_PRICE` flags Reserve cache age `>300s` (not an oracle outage, since `klend` refreshes prices inside transactions).
> 2. Correlated stress-tests scale all non-`STABLE_MINTS` assets uniformly by `-X%` while holding `STABLE_MINTS` (including synthetic stables like `USDe`/`sUSDe`) fixed at `$1.00`; stablecoin depeg scenarios are not modeled in `v0.1.0`. Because JLP contains ~35% stablecoins, a `-10%` JLP shock implies a deeper spot drop in underlying volatile assets; `LB BadDebt` is a lower bound (`max(0, debt - collateral)`) before liquidation bonus and DEX slippage.
> 3. All 3 supported Kamino markets (`main`, `jlp`, `altcoin` - 89 reserves total) were live-verified with `res_decode_err=0`, `obl_decode_err=0`, and `unknown_res_refs=0`.

---

## Testing

```bash
cargo test
```

**12 passing tests** (`11` unit & regression tests incl. `STABLE_MINTS` 32-byte pubkey validation, HF histogram, and debt-at-risk sorting + `1` golden integration test `tests/golden_mainnet.rs` decoding real Solana mainnet binary accounts from slot `484259686` and verifying against Kamino's official `refreshedStats` API).

---

## License

MIT License - see [LICENSE](LICENSE).

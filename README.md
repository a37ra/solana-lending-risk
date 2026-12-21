<div align="center">

# solana-lending-risk

**Open-source Rust library & CLI for cross-protocol Solana lending risk telemetry, stale-oracle detection, and on-chain liquidation execution forensics.**

[![License: MIT](https://img.shields.io/badge/License-MIT-0D9468.svg?style=flat-square)](LICENSE)
[![Rust](https://img.shields.io/badge/Rust-2021%20Lib%20%2B%20CLI-7C3AED.svg?style=flat-square&logo=rust&logoColor=white)](https://www.rust-lang.org/)
[![Solana Mainnet](https://img.shields.io/badge/Solana-Mainnet%20Read--Only-0F766E.svg?style=flat-square)](https://solana.com/)
[![Tests](https://img.shields.io/badge/cargo%20test-10%2F10%20passing-15803D.svg?style=flat-square)](#testing)

[Live Mainnet Snapshot](https://a37ra.github.io/solana-lending-risk/) &bull; [The Ecosystem Gap](#the-ecosystem-gap) &bull; [What Works Today vs. Roadmap](#what-works-today-vs-planned-roadmap) &bull; [Quickstart](#quickstart) &bull; [Rust Library](#rust-library-usage) &bull; [Mainnet Output](#live-mainnet-output)

</div>

---

## The Ecosystem Gap

Single-protocol dashboards like [Kamino's KRAF](https://kamino.com/docs/risk/kraf-dashboard) already do an excellent job visualizing Kamino-specific asset shocks, correlation stress-tests, and hypothetical historical price replays on *current* positions.

However, recent Solana volatility exposed **three ecosystem-wide blind spots** that single-protocol web UIs and closed institutional desks do not solve openly:
1. **Liquidator Centralization Risk:** During a recent [**$20.4M Solana lending liquidation wave**](https://cryptoslate.com/solanas-lending-markets-relied-heavily-on-three-addresses-during-a-20-4-million-liquidation-wave/), just **three liquidator addresses** handled the vast majority of volume across lending markets - a systemic liveness bottleneck if one operator's inventory, RPC, or signer stalls during a deeper crash.
2. **Cross-Protocol Contagion (`Kamino x Marginfi v2`):** Single-protocol UIs cannot see when the same collateral asset (or the same looped whale wallet) faces simultaneous liquidation cliffs across *both* Kamino and Marginfi competing for the exact same on-chain DEX liquidity.
3. **Actual On-Chain Execution Forensics vs. Hypothetical Simulation:** KRAF replays historical price drops against *today's* portfolio. Developers and risk researchers lack an **open-source (MIT), scriptable Rust toolkit** to reconstruct what *actually happened in on-chain transactions* during real cascades (such as the [**Dec 4, 2026 drawdown**](https://solanacompass.com/news/kamino-took-0-in-bad-debt-as-liquidators-repaid-133m-on-dec-4-allez-labs-says) where liquidators repaid ~$13.3M across ~7,000 Kamino positions with $0 bad debt): liquidator HHI concentration, Jito tip auction share, atomic flash-swap vs. inventory fills, and slot latency from oracle updates to fills.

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
- **Independently Verified Against Kamino Official API:** Includes a real mainnet binary golden-fixture test (`tests/golden_mainnet.rs`) and a live cross-validation script (`scripts/verify_vs_kamino_api.py`), achieving **`0.056%` median HF delta** and **`0.001%` median debt delta** across 15 live mainnet obligations.
- **Correlated Drawdown Stress-Tester (`--stress-drop`):** Scales non-stablecoin collateral and non-stablecoin debt together while keeping stablecoins pegged at `$1.00`, keeping `JitoSOL/SOL` and `USDC/USDT` loops naturally hedged, and reporting lower-bound instant bad debt.
- **Structured Exports:** Versioned `--json` (`schema_version 1.1.0`), `--csv`, and XSS-escaped standalone interactive HTML snapshot (`--html docs/index.html`).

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
| `--json <PATH>` | *(none)* | Export full structured report (`schema_version 1.1.0`) as JSON |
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

Captured from Solana mainnet (`https://api.mainnet-beta.solana.com`, **2026-12-21 16:02:48 UTC**, Slot `484260216..484260239`, `Kamino JLP Market`, `--stress-drop 10`):

```text
[1] RESERVE UTILIZATION & LIQUIDITY (7 reserves)
Asset           Price     Age   Available    Borrowed   Util%   LTV/LT Status
------------------------------------------------------------------------------------------
USDC          $0.9998    196s      $2.58M     $13.48M   83.9%   0/0    OK
USDT          $0.9989     94s     $153.4K      $1.46M   90.5%   0/0    HIGH_UTIL
PYUSD         $0.9996   1018s       $1.2K      $1.09M   99.9%   0/0    STALE_RESERVE_PRICE
USDG          $1.0000  16281s      $34.1K     $354.7K   91.2%   0/0    STALE_RESERVE_PRICE
USD1          $0.9989    828s       $0.00       $2.3K  100.0%   0/0    ILLIQUID
SOL          $57.6780    799s       $0.05       $0.00    0.0%   0/0    OK
JLP           $3.2286    805s     $26.59M       $0.00    0.0%  84/85   STALE_RESERVE_PRICE

[2] MARK-TO-MARKET RISK SUMMARY (min_debt >= $100)
  Obligations scanned : 8846 total | 1803 active borrowers | 1444 dust borrowers (<$100)
  Active collateral   : $24.07M | Active debt: $15.77M | Bad debt: $0.00 (0 pos)
  Liquidatable (<1.00): 0 positions | $0.00
  Critical (1.00-1.05): 1 positions | $57.6K
  Watch    (1.05-1.15): 893 positions | $6.07M
  Scan diagnostics    : res_decode_err=0 | obl_decode_err=0 | unknown_res_refs=0 | stale_reserve_prices=4

[4] CORRELATED DRAWDOWN STRESS TEST (non-stablecoin shock: -10.0%)
  Drop%         At Risk   Newly <1.0   Debt at Risk   % Market     LB BadDebt
  ----------------------------------------------------------------------------
  -5.0                1            1         $57.6K       0.4%          $0.00
  -10.0             807          807         $3.05M      19.3%          $0.00
  -20.0            1102         1102         $8.45M      53.6%          $2.8K
  -30.0            1419         1419        $12.44M      78.9%        $582.7K
```

### Independent Cross-Validation vs. Kamino Official `refreshedStats` API
Reproducible via `python scripts/verify_vs_kamino_api.py --report <json> --sample 15`:

```text
Kamino Main Market (slot 484260360..484260392, incl. eMode=2):
Obligation      Rust HF   API HF    dHF%  Rust LTV   API LTV eMode
--------------------------------------------------------------------
jvXbK8..kQeM     1.0067   1.0068   0.01%    88.90%    88.90%     0
4f7htj..TuPy     1.0113   1.0113   0.00%    88.59%    88.59%     0
GSciwk..ZGQV     1.0425   1.0425   0.00%    88.25%    88.25%     2
3Symjb..sg6i     1.0446   1.0446   0.00%    76.59%    76.59%     0
--------------------------------------------------------------------
Verified 10 live Main Market positions | median dHF=0.002% max dHF=0.093% | median dDebt=0.001%
Verified 15 live JLP Market positions  | median dHF=0.056% max dHF=0.057% | median dDebt=0.001%
```

> **Modeling Notes:**
> 1. Reserve prices are read from the latest on-chain `Reserve` refresh (`market_price_last_updated_ts`); `STALE_RESERVE_PRICE` flags Reserve cache age `>300s` (not an oracle outage, since `klend` refreshes prices inside transactions).
> 2. Correlated stress-tests scale all non-stablecoin assets uniformly by `-X%`. Because JLP contains ~35% stablecoins, a `-10%` JLP shock implies a deeper spot drop in underlying volatile assets; `LB BadDebt` is a lower bound (`max(0, debt - collateral)`) before liquidation bonus and DEX slippage.

---

## Testing

```bash
cargo test
```

**10 passing tests** (`9` unit & regression tests + `1` golden integration test `tests/golden_mainnet.rs` decoding real Solana mainnet binary accounts from slot `484259686` and verifying against Kamino's official `refreshedStats` API).

---

## License

MIT License - see [LICENSE](LICENSE).

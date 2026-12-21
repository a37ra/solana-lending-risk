<div align="center">

# solana-lending-risk

**Open-source Rust library, CLI, and interactive risk dashboard for Solana lending risk transparency, stale-oracle detection, and correlated drawdown stress-testing.**

[![License: MIT](https://img.shields.io/badge/License-MIT-0D9468.svg?style=flat-square)](LICENSE)
[![Rust](https://img.shields.io/badge/Rust-2021%20Lib%20%2B%20CLI-7C3AED.svg?style=flat-square&logo=rust&logoColor=white)](https://www.rust-lang.org/)
[![Solana Mainnet](https://img.shields.io/badge/Solana-Mainnet%20Read--Only-0F766E.svg?style=flat-square)](https://solana.com/)
[![Tests](https://img.shields.io/badge/cargo%20test-9%2F9%20passing-15803D.svg?style=flat-square)](#testing)

[Live Interactive Snapshot](https://a37ra.github.io/solana-lending-risk/) &bull; [Why This Exists](#why-this-exists) &bull; [Quickstart](#quickstart) &bull; [Rust Library Usage](#rust-library-usage) &bull; [Live Mainnet Output](#live-mainnet-output) &bull; [Roadmap](#roadmap)

</div>

---

## Why This Exists

Kamino already provides a strong public web dashboard ([KRAF](https://kamino.com/docs/risk/kraf-dashboard)), and institutional risk managers (Chaos Labs, Gauntlet, Allez Labs) publish periodic reports. However, Solana developers, DeFi risk researchers, and smaller protocol teams still lack a **100% open-source (MIT), scriptable Rust library + CLI** that works out of the box on the free public RPC without paid indexers.

| Capability | `solana-lending-risk` (MIT) | Kamino KRAF | Chaos Labs / Gauntlet |
| :--- | :---: | :---: | :---: |
| **100% Open-Source Rust Code & Crate (`lib.rs`)** | **Yes (MIT)** | No | No |
| **Zero-Key CLI for CI/CD & Cron Pipelines** | **Yes** | No | No |
| **Raw JSON / CSV Position Exports** | **Yes** | Limited | Enterprise SaaS |
| **Multi-Protocol (Kamino + Planned Marginfi v2)** | **Kamino live / Marginfi M1** | Kamino only | Paid contracts |
| **400ms Slot-Level Liquidation & Jito Tip Replay** | **Planned (M2)** | No | Closed / Proprietary |

---

## What Works Today (PoC) vs. Planned Roadmap

To keep scope 100% transparent:

- **Implemented & Verified Today (`v0.1.0`):**
  - Reusable Rust library crate (`src/lib.rs`) + CLI binary (`src/main.rs`) with zero paid API keys.
  - **`klend`-Aligned Kamino Lending v2 Binary Decoders:**
    - `LendingMarket`: decodes all 32 `ElevationGroup` (eMode) slots (fails fast on RPC error - never silently drops eMode).
    - `Reserve`: decodes U68F60 (`Q68.60`) prices, Reserve-cached `price_last_updated_ts` + `STALE_ORACLE` age flagging (`>300s`), fee-adjusted `cToken` exchange rates (`available + borrowed - protocol/referrer fees`), `cumulative_borrow_rate`, and `borrow_factor_pct`.
    - `Obligation`: recomputes mark-to-market Health Factor & LTV from raw deposit/borrow slots (applying `borrow_factor_pct` outside eMode and waiving it inside eMode), with explicit `ScanDiagnostics` counters for decode errors and unknown reserve references.
  - **Correlated Drawdown Stress-Testing (`--stress-drop`):** scales non-stablecoin collateral and non-stablecoin debt together while keeping stablecoins pegged at `$1.00`, preventing false liquidations on `JitoSOL/SOL` and `USDC/USDT` loops.
  - **Exports:** versioned `--json`, RFC-4180 `--csv`, and XSS-escaped standalone interactive HTML snapshot (`--html docs/index.html`).
- **Planned Under Grant (Not Yet Built):**
  - **M1 (`v0.2.0`):** Marginfi v2 binary decoder (`Bank` + `MarginfiAccount`), automatic discovery of all Kamino markets, direct Pyth/Switchboard oracle freshness comparison, and automated cross-validation script against official `klend` SDK.
  - **M2 (`v0.3.0`):** 400ms transaction-level Historical Liquidation Replay Engine (measuring slot latency, Jito tip curves, and realized DEX slippage on real events like the Dec 4, 2026 `$13.3M` Kamino drawdown).
  - **M3 (`v1.0.0`):** Auto-refreshing hosted web dashboard with historical trend charts, public Telegram risk-alert bot, and `crates.io` publication.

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

All core modules are exposed via `src/lib.rs` so other Solana Rust tools can reuse the decoders and stress-test engine directly:

```rust
use solana_lending_risk::kamino::KaminoMarket;
use solana_lending_risk::risk::run_stress_test;
use solana_lending_risk::rpc::SolanaRpcClient;

let rpc = SolanaRpcClient::new("https://api.mainnet-beta.solana.com");
let egroups = rpc.fetch_kamino_elevation_groups(KaminoMarket::Jlp)?;
let (reserves, _decode_errs) = rpc.fetch_kamino_reserves(KaminoMarket::Jlp, now_unix_ts)?;
```

---

## Live Mainnet Output

Captured from Solana mainnet (`https://api.mainnet-beta.solana.com`, **2026-12-21 15:33 UTC**, Slot `484252192`, `Kamino JLP Market`, `--stress-drop 10`):

```text
[1] RESERVE UTILIZATION & LIQUIDITY (7 reserves)
Asset           Price    Available     Borrowed    Util%    LTV/LT Status
--------------------------------------------------------------------------------------
USDC          $0.9998       $1.49M      $13.48M    90.0%    0/0    HIGH_UTIL
USDT          $0.9989      $157.6K       $1.46M    90.2%    0/0    HIGH_UTIL
PYUSD         $0.9996        $1.2K       $1.09M    99.9%    0/0    CRITICAL_UTIL
USDG          $1.0000       $34.1K      $354.7K    91.2%    0/0    HIGH_UTIL
USD1          $0.9989        $0.00        $2.3K   100.0%    0/0    ILLIQUID
SOL          $57.4093        $0.05        $0.00     0.0%    0/0    OK
JLP           $3.2145      $26.47M        $0.00     0.0%   84/85   COLLATERAL_ONLY

[2] MARK-TO-MARKET RISK SUMMARY (min_debt >= $100)
  Obligations scanned : 8846 total | 1803 active borrowers | 1314 dust borrowers (<$100)
  Active collateral   : $23.96M | Active debt: $15.77M | Bad debt: $0.00 (0 pos)
  Liquidatable (<1.00): 0 positions | $0.00
  Critical (1.00-1.05): 1 positions | $57.6K
  Watch    (1.05-1.15): 907 positions | $6.21M

[4] CORRELATED DRAWDOWN STRESS TEST (non-stablecoin shock: -10.0%)
  Drop%         At Risk   Newly <1.0   Debt at Risk   % Market   Proj BadDebt
  ----------------------------------------------------------------------------
  -5.0                1            1         $57.6K       0.4%          $0.00
  -10.0             817          817         $3.35M      21.2%          $0.00
  -20.0            1110         1110         $8.84M      56.0%          $3.1K
  -30.0            1432         1432        $12.46M      79.0%        $612.6K
```

On **Kamino Main Market** (`2026-12-21 15:34 UTC`, Slot `484252214`, `101,653` obligations, `$222.36M` active debt >= `$5,000`), correlated stress-testing keeps hedged `LST/SOL` and `stable/stable` loops intact, projecting `$7.56M` (`3.4%`) at risk under a `-10%` shock and `$35.39M` (`15.9%`, `$298.9K` bad debt) under a `-30%` shock.

> **Modeling Notes:**
> 1. Reserve prices are read from the latest on-chain `Reserve` refresh (`market_price_last_updated_ts`); reserves older than `300s` with active liquidity are flagged `STALE_ORACLE`.
> 2. Correlated stress-tests scale all non-stablecoin assets uniformly by `-X%`. Because JLP is a basket containing ~35% stablecoins, a `-10%` JLP price shock corresponds to a deeper spot drawdown in its underlying volatile components.

---

## Testing

```bash
cargo test
```

9 passing unit & regression tests covering U68F60 (`Q68.60`) precision, fee-adjusted `Reserve` cToken exchange rates, `STALE_ORACLE` age flagging, `LendingMarket` `ElevationGroup` (eMode) parsing, `klend` `borrow_factor_pct` enforcement outside eMode vs. waiver in eMode, `INCOMPLETE` flagging on unknown reserve references, correlated `LST/SOL` drawdown stress-testing, CSV formatting, and HTML XSS escaping.

---

## Roadmap

| Phase | Scope | Key Deliverables |
| :--- | :--- | :--- |
| **PoC (`v0.1.0` - Live)** | Kamino Lending v2 library + CLI | `lib.rs` crate, `klend`-aligned binary decoders (`ElevationGroup`, fee-adjusted cToken rate, `borrow_factor_pct`, price age), correlated stress-test, JSON/CSV/HTML exports, 9 unit tests |
| **Milestone 1 (`v0.2.0`)** | Multi-Protocol Engine & SDK Verification | Full **Marginfi v2** binary decoder (`Bank` & `MarginfiAccount`), automatic Kamino market discovery, direct Pyth/Switchboard freshness checks, and automated cross-check script against official `klend` SDK |
| **Milestone 2 (`v0.3.0`)** | 400ms Historical Liquidation Replay | Transaction-level 400ms replay engine analyzing real Solana drawdowns (starting with Dec 4, 2026 ~$13.3M Kamino event): slot latency, Jito tip curves, and realized DEX slippage |
| **Milestone 3 (`v1.0.0`)** | Always-On Public Dashboard & Alerts | Auto-refreshing hosted web dashboard with historical charts, public Telegram risk-alert bot, full docs, and `crates.io` release |

---

## License

MIT License - see [LICENSE](LICENSE).

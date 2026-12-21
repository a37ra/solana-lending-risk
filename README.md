<div align="center">

# solana-lending-risk

**Open-source Rust library & CLI for cross-protocol Solana lending risk telemetry, stale-oracle detection, and on-chain liquidation execution forensics.**

[![License: MIT](https://img.shields.io/badge/License-MIT-0D9468.svg?style=flat-square)](LICENSE)
[![Rust](https://img.shields.io/badge/Rust-2021%20Lib%20%2B%20CLI-7C3AED.svg?style=flat-square&logo=rust&logoColor=white)](https://www.rust-lang.org/)
[![Solana Mainnet](https://img.shields.io/badge/Solana-Mainnet%20Read--Only-0F766E.svg?style=flat-square)](https://solana.com/)
[![Tests](https://img.shields.io/badge/cargo%20test-9%2F9%20passing-15803D.svg?style=flat-square)](#testing)

[Live Mainnet Snapshot](https://a37ra.github.io/solana-lending-risk/) &bull; [The Ecosystem Gap](#the-ecosystem-gap) &bull; [What Works Today vs. Roadmap](#what-works-today-vs-planned-roadmap) &bull; [Quickstart](#quickstart) &bull; [Rust Library](#rust-library-usage) &bull; [Mainnet Output](#live-mainnet-output)

</div>

---

## The Ecosystem Gap

Single-protocol dashboards like [Kamino's KRAF](https://kamino.com/docs/risk/kraf-dashboard) already do an excellent job visualizing Kamino-specific asset shocks, correlation stress-tests, and hypothetical historical price replays on *current* positions.

However, recent Solana volatility exposed **three ecosystem-wide blind spots** that single-protocol web UIs and closed institutional desks do not solve openly:
1. **Liquidator Centralization Risk:** During a recent **$20.4M Solana lending liquidation wave**, just **three liquidator addresses** handled the vast majority of volume across lending markets - a systemic liveness bottleneck if one operator's inventory, RPC, or signer stalls during a deeper crash.
2. **Cross-Protocol Contagion (`Kamino x Marginfi v2`):** Single-protocol UIs cannot see when the same collateral asset (or the same looped whale wallet) faces simultaneous liquidation cliffs across *both* Kamino and Marginfi competing for the exact same on-chain DEX liquidity.
3. **Actual On-Chain Execution Forensics vs. Hypothetical Simulation:** KRAF replays historical price drops against *today's* portfolio. Developers and risk researchers lack an **open-source (MIT), scriptable Rust toolkit** to reconstruct what *actually happened in on-chain transactions* during real cascades (such as the **Dec 4, 2026 drawdown** where liquidators repaid ~$13.3M across ~7,000 Kamino positions): liquidator HHI concentration, Jito tip auction share, atomic flash-swap vs. inventory fills, and slot latency from oracle updates to fills.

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
  - `Reserve`: decodes `U68F60` (`Q68.60`) values, Reserve-cached `market_price_last_updated_ts` + `STALE_ORACLE` age flagging (`>300s`), fee-adjusted `cToken` exchange rates (`available + borrowed - protocol/referrer fees`), accrued `cumulative_borrow_rate`, and `borrow_factor_pct`.
  - `Obligation`: recomputes mark-to-market Health Factor & LTV from raw deposit/borrow slots (`borrow_factor_pct` enforced outside eMode and waived inside eMode), with explicit `ScanDiagnostics` counters (`res_decode_err`, `obl_decode_err`, `unknown_res_refs` -> `INCOMPLETE`).
- **Correlated Drawdown Stress-Tester (`--stress-drop`):** Scales non-stablecoin collateral and non-stablecoin debt together while keeping stablecoins pegged at `$1.00`, keeping `JitoSOL/SOL` and `USDC/USDT` loops naturally hedged.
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

## Live Mainnet Output

Captured from Solana mainnet (`https://api.mainnet-beta.solana.com`, **2026-12-21 15:41:07 UTC**, Slot `484254191`, `Kamino JLP Market`, `--stress-drop 10`):

```text
[1] RESERVE UTILIZATION & LIQUIDITY (7 reserves)
Asset           Price     Age   Available    Borrowed   Util%   LTV/LT Status
------------------------------------------------------------------------------------------
USDC          $0.9998    100s      $2.58M     $13.48M   83.9%   0/0    OK
USDT          $0.9989    297s     $155.0K      $1.46M   90.4%   0/0    HIGH_UTIL
PYUSD         $0.9996    735s       $1.2K      $1.09M   99.9%   0/0    STALE_ORACLE
USDG          $1.0000  14980s      $34.1K     $354.7K   91.2%   0/0    STALE_ORACLE
USD1          $0.9989   3144s       $0.00       $2.3K  100.0%   0/0    ILLIQUID
SOL          $57.4093   3135s       $0.05       $0.00    0.0%   0/0    OK
JLP           $3.2145   3376s     $26.47M       $0.00    0.0%  84/85   STALE_ORACLE

[2] MARK-TO-MARKET RISK SUMMARY (min_debt >= $100)
  Obligations scanned : 8846 total | 1803 active borrowers | 1314 dust borrowers (<$100)
  Active collateral   : $23.96M | Active debt: $15.77M | Bad debt: $0.00 (0 pos)
  Liquidatable (<1.00): 0 positions | $0.00
  Critical (1.00-1.05): 1 positions | $57.6K
  Watch    (1.05-1.15): 907 positions | $6.21M
  Scan diagnostics    : res_decode_err=0 | obl_decode_err=0 | unknown_res_refs=0 | stale_oracles=4

[4] CORRELATED DRAWDOWN STRESS TEST (non-stablecoin shock: -10.0%)
  Drop%         At Risk   Newly <1.0   Debt at Risk   % Market   Proj BadDebt
  ----------------------------------------------------------------------------
  -5.0                1            1         $57.6K       0.4%          $0.00
  -10.0             817          817         $3.35M      21.2%          $0.00
  -20.0            1110         1110         $8.84M      56.0%          $3.1K
  -30.0            1432         1432        $12.46M      79.0%        $612.8K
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

9 passing unit & regression tests covering `U68F60` (`Q68.60`) precision, fee-adjusted `Reserve` cToken exchange rates, `STALE_ORACLE` age flagging, `LendingMarket` `ElevationGroup` (eMode) parsing, `klend` `borrow_factor_pct` enforcement outside eMode vs. waiver in eMode, `INCOMPLETE` flagging on unknown reserve references, correlated `LST/SOL` drawdown stress-testing, CSV formatting, and HTML XSS escaping.

---

## License

MIT License - see [LICENSE](LICENSE).

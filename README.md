<div align="center">

# solana-lending-risk

**Open-source Rust CLI & interactive risk dashboard for Solana lending risk transparency, bad-debt detection, and collateral drawdown stress-testing.**

[![License: MIT](https://img.shields.io/badge/License-MIT-0D9468.svg?style=flat-square)](LICENSE)
[![Rust](https://img.shields.io/badge/Rust-2021-7C3AED.svg?style=flat-square&logo=rust&logoColor=white)](https://www.rust-lang.org/)
[![Solana Mainnet](https://img.shields.io/badge/Solana-Mainnet%20Read--Only-0F766E.svg?style=flat-square)](https://solana.com/)
[![Tests](https://img.shields.io/badge/cargo%20test-8%2F8%20passing-15803D.svg?style=flat-square)](#testing)

[Quickstart](#quickstart) &bull; [Live Dashboard Preview](https://a37ra.github.io/solana-lending-risk/) &bull; [Architecture](#architecture) &bull; [Live Mainnet Output](#live-mainnet-output) &bull; [Grant Roadmap](#roadmap)

</div>

---

## Why This Exists

Kamino already offers a public risk dashboard (KRAF), and institutional risk firms publish periodic reports. However, Solana developers and independent risk researchers still lack a **100% open-source (MIT), scriptable Rust toolkit** that combines direct binary decoding, CI/CD automation, multi-protocol coverage (Kamino + planned Marginfi v2), and 400ms slot-level historical liquidation replay:
- **Zero Paid API Keys (Live Mode):** Runs read-only against the free public Solana mainnet RPC out of the box.
- **`klend`-Aligned Mark-to-Market Math:** Recomputes positions directly from raw `Obligation` slots using fee-adjusted `cToken` exchange rates (`available + borrowed - protocol/referrer fees`), accrued `cumulative_borrow_rate`, `borrow_factor_pct` (applied outside eMode and waived inside eMode), `ElevationGroup` liquidation thresholds, and Reserve-cached oracle prices.
- **Correlated Drawdown Stress-Testing:** Shocks non-stablecoin collateral and non-stablecoin debt together while keeping stablecoins pegged, so correlated pairs (`JitoSOL/SOL`, `USDC/USDT`) stay naturally hedged instead of generating false liquidations.

---

## Architecture

```text
+-----------------------------------------------------------------------+
|                Solana Mainnet JSON-RPC (Public / Custom)              |
+------------------+--------------------------------+-------------------+
                   |                                |
                   v                                v
   [1] Market & Reserve Decoder         [2] 2-Stage Live MTM Scanner
   - LendingMarket ElevationGroups      - Stage A: 64-byte dataSlice
     (eMode liquidation thresholds)       filters 8,800+ obligations (~2s)
   - Reserve oracle prices (U68F60)     - Stage B: Batched getMultipleAccounts
   - cToken exchange rate                 recomputes exact live HF, LTV%,
   - Cumulative borrow rate               and Bad Debt from raw slots
   - Utilization % & risk flags
                   |                                |
                   +---------------+----------------+
                                   v
              [3] Risk & Drawdown Stress-Test Engine
              - Active collateral, debt, & bad-debt summary
              - Collateral shock curve (-5% / -10% / -20% / -30%)
                                   |
         +-------------------------+-------------------------+
         v                         v                         v
  Terminal Table           JSON / CSV Export       Interactive HTML Dashboard
  (CLI stdout)             (--json / --csv)        (--html docs/index.html)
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
| `--stress-drop <PCT>` | `10` | Collateral price drawdown shock in `%` |
| `--json <PATH>` | *(none)* | Export full structured report as JSON |
| `--csv <PATH>` | *(none)* | Export all live evaluated positions as CSV |
| `--html <PATH>` | *(none)* | Generate self-contained dark-mode interactive HTML dashboard |

---

## Live Mainnet Output

Captured live from Solana mainnet (`https://api.mainnet-beta.solana.com`, slot `484178571`, `Kamino JLP Market`, `--stress-drop 10`) in ~10 seconds:

```text
==========================================================================================
SOLANA LENDING RISK MONITOR | 2026-12-21 11:08:18 UTC | Slot 484178571
Protocol: Kamino Lending v2 | Market: Kamino JLP Market (DxXdAy..jMek)
==========================================================================================

[1] RESERVE UTILIZATION & LIQUIDITY (7 reserves)
Asset           Price    Available     Borrowed    Util%    LTV/LT Status
--------------------------------------------------------------------------------------
USDC          $0.9998       $1.53M      $13.48M    89.8%    0/0    HIGH_UTIL
USDT          $0.9991      $143.3K       $1.46M    91.0%    0/0    HIGH_UTIL
PYUSD         $0.9995        $1.2K       $1.09M    99.9%    0/0    CRITICAL_UTIL
USDG          $1.0000       $35.9K      $354.5K    90.8%    0/0    HIGH_UTIL
USD1          $0.9992        $0.00        $2.3K   100.0%    0/0    ILLIQUID
SOL          $57.9020        $0.05        $0.00     0.0%    0/0    OK
JLP           $3.2436      $26.71M        $0.00     0.0%   84/85   COLLATERAL_ONLY

[2] LIVE MARK-TO-MARKET RISK SUMMARY (min_debt >= $100)
  Obligations scanned : 8847 total | 1803 active borrowers | 1314 dust borrowers (<$100)
  Active collateral   : $24.18M | Active debt: $15.77M | Bad debt: $0.00 (0 pos)
  Liquidatable (<1.00): 0 positions | $0.00
  Critical (1.00-1.05): 1 positions | $57.6K
  Watch    (1.05-1.15): 879 positions | $6.02M

[3] TOP-10 HIGHEST-RISK POSITIONS (100% live cToken & accrued-rate MTM)
Obligation           HF    LTV%   Collateral         Debt    BadDebt Status
--------------------------------------------------------------------------------------
28VL7W..4LoE     1.0148   83.8%       $68.8K       $57.6K      $0.00 CRITICAL
Bz1fjj..nsDm     1.0648   79.8%      $856.12      $683.42      $0.00 WATCH
8zH6dY..2ahF     1.0689   79.5%       $12.4K        $9.8K      $0.00 WATCH
JA1f8n..iYBu     1.0710   79.4%      $584.25      $463.68      $0.00 WATCH
FerpP9..nCt9     1.0711   79.4%      $252.68      $200.52      $0.00 WATCH
643B5a..TBSm     1.0712   79.4%      $215.21      $170.78      $0.00 WATCH
E5SjPi..m3kc     1.0712   79.3%      $177.35      $140.73      $0.00 WATCH
7zad6A..7Pqg     1.0713   79.3%      $206.73      $164.02      $0.00 WATCH
Cs4fRz..qPAE     1.0715   79.3%      $628.35      $498.47      $0.00 WATCH
63d84S..DCHu     1.0716   79.3%      $807.70      $640.70      $0.00 WATCH

[4] COLLATERAL DRAWDOWN STRESS TEST (selected shock: -10.0%)
  At -10.0% collateral drop -> 795 positions at risk (795 newly underwater) | Debt at risk: $2.94M (18.7% of market) | Projected bad debt: $0.00

  Drawdown Curve:
  Drop%         At Risk   Newly <1.0   Debt at Risk   % Market   Proj BadDebt
  ----------------------------------------------------------------------------
  -5.0                1            1         $57.6K       0.4%          $0.00
  -10.0             795          795         $2.94M      18.7%          $0.00
  -20.0            1093         1093         $8.38M      53.1%          $2.6K
  -30.0            1404         1404        $12.42M      78.8%        $551.4K
==========================================================================================
```

> **Key Live Finding:** Even with `0` currently liquidatable positions, live MTM analysis reveals a sharp liquidation cliff between `-5%` (`1` position / `$57.6K`) and `-10%` (`795` positions / `$2.94M`), with `PYUSD` at `99.9%` utilization and `USD1` at `100.0%` utilization.

---

## Testing

```bash
cargo test
```

Includes unit & regression tests covering U68F60 (Q68.60) fixed-point precision, fee-adjusted `Reserve` cToken exchange rates & `borrow_factor_pct`, `LendingMarket` `ElevationGroup` (eMode) parsing, `klend` borrow-factor enforcement outside eMode vs. waiver in eMode, correlated `LST/SOL` stress-testing, and CSV export.

---

## Roadmap

| Phase | Scope | Key Deliverables |
| :--- | :--- | :--- |
| **PoC (Live)** | Kamino Lending v2 live MTM CLI | Binary decoders (`Reserve`, `Obligation`, `ElevationGroup`), live MTM HF/LTV for `jlp`/`altcoin`/`main`, stress-test CLI, `--json`/`--csv` export, static interactive HTML snapshot (`docs/index.html`) |
| **Milestone 1 (Weeks 1-2)** | Multi-Protocol Engine & Oracle Telemetry | Full **Marginfi v2** binary decoder (`Bank` & `MarginfiAccount`), automatic discovery of all Kamino markets (no hardcoded addresses), unified cross-protocol risk schema, and stale/lagging oracle detection (`v0.2.0`) |
| **Milestone 2 (Week 3)** | 400ms Historical Liquidation Replay | Slot-level replay engine for real Solana volatility events measuring 400ms liquidation latency windows, Jito tip curves, realized DEX slippage, and bad-debt formation (`v0.3.0`) |
| **Milestone 3 (Week 4)** | Production Auto-Refresh & Alert Bot | Upgrade static snapshot to an auto-refreshing hosted backend with historical trend charts, public Telegram risk-alert bot (critical HF, utilization >95%, bad debt), full documentation, and community risk report (`v1.0.0`) |

---

## License

MIT License - see [LICENSE](LICENSE).

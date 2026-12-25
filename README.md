<div align="center">

<a href="https://a37ra.github.io/solana-lending-risk/">
  <img src="docs/cusp-banner.jpeg" alt="Cusp - Solana Lending Risk Telemetry" width="100%" />
</a>

<br />

**Know where Solana lending markets break before they do.**

Open-source Rust library and CLI that recomputes lending health straight from raw on-chain accounts,
then shows you exactly how much debt falls off the cliff at -5%, -10%, -20%, -30%.

[![License: MIT](https://img.shields.io/badge/License-MIT-0D9468.svg?style=flat-square)](LICENSE)
[![Rust](https://img.shields.io/badge/Rust-2021-7C3AED.svg?style=flat-square&logo=rust&logoColor=white)](https://www.rust-lang.org/)
[![Solana](https://img.shields.io/badge/Solana-mainnet%20read--only-0F766E.svg?style=flat-square)](https://solana.com/)
[![Tests](https://img.shields.io/badge/cargo%20test-15%2F15%20passing-15803D.svg?style=flat-square)](#testing)
[![No API key](https://img.shields.io/badge/API%20keys-none-f43f5e.svg?style=flat-square)](#quickstart)

[**Live dashboard**](https://a37ra.github.io/solana-lending-risk/) &nbsp;|&nbsp;
[Quickstart](#quickstart) &nbsp;|&nbsp;
[Features](#features) &nbsp;|&nbsp;
[Accuracy](#accuracy) &nbsp;|&nbsp;
[Library](#use-it-as-a-rust-library) &nbsp;|&nbsp;
[Roadmap](#roadmap)

<br />

<img src="docs/assets/terminal.svg" alt="Cusp CLI scanning Kamino JLP Market" width="100%" />

</div>

---

## Why Cusp

Lending risk on Solana is hard to see from the outside. Account layouts are packed binary (`U68F60`, elevation groups, cToken exchange rates), slots are 400 ms, and the good dashboards are tied to a single protocol UI.

Cusp reads accounts directly and gives you numbers you can script, diff, and put in CI:

- **A liquidation cliff, not a single number.** Debt entering liquidation as a function of collateral drawdown, plus a Health Factor depth ladder that shows *where* the debt sits.
- **Concentration, not just totals.** Top-10 borrower share and the shock at which those wallets first go below 1.00 HF.
- **Honest data freshness.** Every snapshot says how old the Reserve price cache is and how far HF can drift from the live oracle.
- **No keys, no backend.** Works against the free public RPC. Everything is a static file you can host anywhere.

<div align="center">
<img src="docs/assets/cliff.svg" alt="Animated liquidation cliff on Kamino JLP Market" width="100%" />
</div>

---

## Features

| | |
| :--- | :--- |
| **klend-aligned decoding** | Raw `LendingMarket`, `Reserve` and `Obligation` accounts: `U68F60` math, fee-adjusted cToken exchange rate, accrued borrow rate, `borrow_factor_pct` outside eMode, elevation-group (eMode) thresholds. Fails fast instead of guessing. |
| **Correlated stress test** | Volatile collateral and volatile debt move together (so `JitoSOL/SOL` stays hedged), stablecoins stay at `1.00`. Reports lower-bound bad debt. |
| **Risk-zone ranking** | Positions with `HF < 1.15` grouped by severity tier and ordered by USD debt, so whales surface ahead of dust sitting at max LTV. |
| **Health Factor depth** | 7-band debt distribution (`<1.00` up to `1.50+`) with share and position counts. |
| **Scan integrity counters** | `res_decode_err`, `obl_decode_err`, `unknown_res_refs`, `stale_reserve_prices`. Partial decodes are flagged loudly, never hidden. |
| **Reserve health flags** | `CRITICAL_UTIL` / `ILLIQUID` only fire above `50K` borrowed, so tiny dust reserves do not cry wolf. |
| **Exports** | `--json` (schema `1.2.0`), `--csv`, and a self-contained interactive `--html` report with an SVG cliff chart. |
| **Library first** | Everything the CLI does is exposed from `src/lib.rs`. |

Supported today: **Kamino Lending v2** (`main`, `jlp`, `altcoin` markets).

---

## Quickstart

Requires [Rust](https://rustup.rs/) 1.75+. No `.env`, no wallet, no paid RPC.

```bash
git clone https://github.com/a37ra/solana-lending-risk.git
cd solana-lending-risk
cargo run --release -- --market jlp --stress-drop 10 --html docs/index.html
```

Open `docs/index.html` in a browser. Drag the crosshair on the chart or click a preset to move the shock.

### CLI

| Flag | Default | Description |
| :--- | :--- | :--- |
| `--rpc-url <URL>` | `https://api.mainnet-beta.solana.com` | Read-only Solana JSON-RPC endpoint |
| `--market <NAME>` | `jlp` | Kamino market: `jlp`, `altcoin`, or `main` |
| `--min-debt <USD>` | `100` | Minimum borrower debt to count (filters dust) |
| `--top <N>` | `10` | Positions shown in the risk zone table |
| `--stress-drop <PCT>` | `10` | Highlighted correlated drawdown, in percent |
| `--depeg-pct <PCT>` | `0` | Optional stablecoin collateral depeg shock, in percent |
| `--exclude-emode` | `false` | Exclude eMode loop positions (`elevation_group > 0`) from risk summaries and tables |
| `--json <PATH>` | none | Full structured report (`schema_version 1.2.0`) |
| `--csv <PATH>` | none | All evaluated positions |
| `--html <PATH>` | none | Self-contained interactive HTML report |
| `--fail-on-bad-debt` | `false` | Exit with code `2` if active bad debt `> $0` |
| `--fail-on-liquidatable` | `false` | Exit with code `2` if any position has `HF < 1.00` |
| `--fail-on-util <PCT>` | none | Exit with code `2` if any reserve (`>= $50K` borrowed) hits `util >= PCT%` |

### Use it in CI

```bash
cargo run --release -- --market main --fail-on-bad-debt --fail-on-liquidatable --fail-on-util 95
```

Exits `0` when all gates pass, or `2` with a clear breach summary on `stderr`. You can also export `--json report.json` alongside the exit gates for downstream dashboards.

---

## Live output

Captured from Solana mainnet, **2026-12-24 10:05:21 UTC**, slot `485358630..485358647`, Kamino JLP Market, `--top 20 --stress-drop 10`. This is the same snapshot the [live dashboard](https://a37ra.github.io/solana-lending-risk/) shows.

```text
[1] RESERVE UTILIZATION & LIQUIDITY (7 reserves)
Asset           Price     Age   Available    Borrowed   Util%   LTV/LT Status
------------------------------------------------------------------------------------------
USDC          $0.9998     36s      $1.47M     $13.52M   90.2%   0/0    HIGH_UTIL
USDT          $0.9990    116s     $150.0K      $1.45M   90.7%   0/0    HIGH_UTIL
PYUSD         $0.9998     99s      $22.5K      $1.05M   97.9%   0/0    CRITICAL_UTIL
USDG          $1.0000  62757s      $47.0K     $352.3K   88.2%   0/0    STALE_RESERVE_PRICE
USD1          $0.9987   2639s       $0.00       $2.3K  100.0%   0/0    STALE_RESERVE_PRICE
SOL          $60.2768   2641s       $0.05       $0.00    0.0%   0/0    OK
JLP           $3.3352   5148s     $27.47M       $0.00    0.0%  84/85   STALE_RESERVE_PRICE

[2] MARK-TO-MARKET RISK SUMMARY (min_debt >= $100)
  Obligations scanned : 8833 total | 1794 active borrowers | 1441 dust borrowers (<$100)
  Active collateral   : $24.78M | Active debt: $15.72M | Top-10 borrowers: $6.47M (41.2%)
  Bad debt            : $0.00 (0 pos) | Liquidatable (<1.00): 0 positions | $0.00
  Critical (1.00-1.05): 1 positions | $58.1K
  Watch    (1.05-1.15): 806 positions | $3.06M
  Scan diagnostics    : res_decode_err=0 | obl_decode_err=0 | unknown_res_refs=0 | stale_reserve_prices=3

[3] TOP AT-RISK POSITIONS (HF < 1.15 ranked by severity & USD debt exposure)
Obligation           HF    LTV%   Collateral         Debt    BadDebt Status
--------------------------------------------------------------------------------------
28VL7W..4LoE     1.0356   82.1%       $70.7K       $58.1K      $0.00 CRITICAL
HXc68b..GgKP     1.1316   75.1%      $554.3K      $416.4K      $0.00 WATCH
GS8mFy..vH6h     1.1171   76.1%      $188.5K      $143.4K      $0.00 WATCH
AKbU9o..iRxk     1.1155   76.2%      $157.7K      $120.2K      $0.00 WATCH
29VrG5..H8G2     1.1089   76.6%      $113.8K       $87.3K      $0.00 WATCH

[4] CORRELATED DRAWDOWN STRESS TEST (non-stablecoin shock: -10.0%)
  Drop%         At Risk   Newly <1.0   Debt at Risk   % Market     LB BadDebt
  ----------------------------------------------------------------------------
  -5.0                1            1         $58.1K       0.4%          $0.00
  -10.0             392          392        $930.2K       5.9%          $0.00
  -20.0            1018         1018         $7.28M      46.3%          $1.5K
  -30.0            1342         1342        $12.13M      77.1%        $370.7K
```

---

## How it works

```text
              Solana JSON-RPC (public or your own)
                    |                      |
                    v                      v
     [1] Market + Reserve decoder   [2] Two-stage obligation scan
     - ElevationGroups (fail-fast)  - Stage A: 64-byte dataSlice prefilter
     - U68F60 prices + cache age      over ~8,800 obligations (~2s)
     - fee-adjusted cToken rate     - Stage B: batched getMultipleAccounts,
     - borrow_factor + borrow rate    exact klend HF / LTV / bad debt
                    |                      |
                    +----------+-----------+
                               v
          [3] Risk engine: summary, HF histogram, concentration,
              correlated drawdown curve, scan diagnostics
                               |
              +----------------+----------------+
              v                v                v
         Terminal          JSON / CSV      Interactive HTML
```

---

## Accuracy

Cusp is checked against Kamino's own `refreshedStats` API on real positions, including the awkward ones: non-eMode positions with `borrow_factor_pct > 100`, eMode positions, and positions sitting near `HF 1.00`.

| Suite | Sample | Median dHF | Max dHF | Median dDebt |
| :--- | :--- | ---: | ---: | ---: |
| Kamino Main (live API) | 15 stratified obligations | 0.001% | 0.008% | 0.001% |
| Kamino JLP (live API) | 15 live obligations | 0.056% | 0.057% | 0.001% |
| Golden fixture (CI) | real mainnet binary accounts, slot `484259686` | 0.062% | 0.062% | 0.000% |

**Why JLP sits at a steady ~0.056%:** Kamino's API prices positions with fresh oracle values, Cusp uses the price cached in each `Reserve` account. On JLP that cache was about 13 minutes old at test time, which shifts every JLP-backed position by the same small amount while debt math stays exact (`dDebt = 0.001%`). The dashboard prints the live cache age and expected drift next to the main chart.

Reproduce locally:

```bash
cargo run --release -- --market main --top 150 --json main.json
python scripts/verify_vs_kamino_api.py --report main.json --sample 15 --stratified
```

The script calls Kamino's public HTTP API and is meant for manual checks. CI relies only on the self-contained golden fixture in `tests/golden_mainnet.rs`.

All three markets (`main`, `jlp`, `altcoin`, 89 reserves) decode with `res_decode_err=0`, `obl_decode_err=0`, `unknown_res_refs=0`.

---

## Use it as a Rust library

```rust
use solana_lending_risk::kamino::KaminoMarket;
use solana_lending_risk::rpc::SolanaRpcClient;

let rpc = SolanaRpcClient::new("https://api.mainnet-beta.solana.com");
let egroups = rpc.fetch_kamino_elevation_groups(KaminoMarket::Jlp)?;
let (reserves, decode_errors) = rpc.fetch_kamino_reserves(KaminoMarket::Jlp, now_unix_ts)?;
```

Decoders, the risk engine and the exporters are all public modules (`kamino`, `risk`, `rpc`, `export`).

---

## Known limits

- Prices come from each Reserve's cached price, not directly from Pyth or Switchboard. HF can differ from the live oracle by the amount shown in the dashboard banner.
- By default stablecoins are held at `1.00` in the shock model; pass `--depeg-pct <PCT>` to stress stablecoin collateral depegs explicitly.
- `LB BadDebt` is a lower bound: `max(0, debt - collateral)` before liquidation bonus and DEX slippage.
- Kamino only for now. Marginfi v2 is next (see below).
- The hosted dashboard refreshes daily via GitHub Actions (`.github/workflows/update-dashboard.yml`); sub-hour streaming history is on the `v1.0` roadmap.

---

## Roadmap

| Version | Focus | Status |
| :--- | :--- | :--- |
| `v0.1` | Kamino v2 decoders, correlated stress test, HF depth, JSON / CSV / HTML exports, API cross-validation | **Shipped** |
| `v0.2` | Marginfi v2 decoder, automatic Kamino market discovery, direct Pyth / Switchboard freshness, cross-protocol wallet and collateral overlap | Next |
| `v0.3` | Transaction-level liquidation replay: oracle-update-to-liquidation slot latency, Jito tips, liquidator concentration, reproducing the Dec 4, 2026 Kamino event (reported by Allez Labs: about `13.3M` repaid over about 7,000 positions) | Planned |
| `v1.0` | Auto-refreshing hosted dashboard with history, Telegram risk alerts (utilization above 95%, stale oracles, bad debt), `crates.io` release | Planned |

---

## Testing

```bash
cargo test
```

15 tests: unit and regression tests (including a check that every `STABLE_MINTS` entry is a valid 32-byte pubkey, HF histogram, debt-at-risk ordering, stablecoin depeg stress-testing, `--exclude-emode` filtering, and CI exit gates) plus a golden integration test that decodes real mainnet binary accounts and compares them with Kamino's official API output.

---

## Contributing

Issues and pull requests are welcome, especially: new protocol decoders, extra stress scenarios, and real-account fixtures that Cusp gets wrong.

## License

MIT. See [LICENSE](LICENSE).

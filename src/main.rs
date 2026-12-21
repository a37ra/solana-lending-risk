mod export;
mod kamino;
mod risk;
mod rpc;

use anyhow::{Context, Result};
use chrono::Utc;
use clap::Parser;
use serde::Serialize;
use std::collections::HashMap;
use std::fs;
use std::path::PathBuf;

use crate::kamino::{short_pubkey, KaminoMarket, PositionRisk, ReserveMetrics};
use crate::risk::{run_stress_test, summarize_market, MarketSummary, StressTestResult};
use crate::rpc::SolanaRpcClient;

/// Open-source Solana lending risk monitor, bad-debt detector, and drawdown stress-tester.
#[derive(Parser, Debug)]
#[command(name = "solana-lending-risk", version, about)]
struct Cli {
    /// Solana JSON-RPC endpoint URL (read-only, no API key required for public RPC).
    #[arg(long, default_value = "https://api.mainnet-beta.solana.com")]
    rpc_url: String,

    /// Kamino Lending market to inspect: jlp, altcoin, or main.
    #[arg(long, default_value = "jlp")]
    market: String,

    /// Minimum borrower debt in USD to include in active risk tables (filters dust).
    #[arg(long, default_value_t = 100.0)]
    min_debt: f64,

    /// Number of highest-risk positions to display.
    #[arg(long, default_value_t = 10)]
    top: usize,

    /// Simulate a collateral price drawdown of X% (e.g. --stress-drop 10).
    #[arg(long, default_value_t = 10.0)]
    stress_drop: f64,

    /// Optional file path to export the full structured risk report as JSON.
    #[arg(long)]
    json: Option<PathBuf>,

    /// Optional file path to export all live evaluated positions as CSV.
    #[arg(long)]
    csv: Option<PathBuf>,

    /// Optional file path to generate an interactive dark-mode HTML risk dashboard.
    #[arg(long)]
    html: Option<PathBuf>,
}

#[derive(Debug, Serialize)]
pub struct RiskReport {
    schema_version: &'static str,
    timestamp_utc: String,
    slot: u64,
    protocol: &'static str,
    market_name: String,
    market_address: String,
    min_debt_usd: f64,
    reserves: Vec<ReserveMetrics>,
    summary: MarketSummary,
    top_risky_positions: Vec<PositionRisk>,
    stress_test: StressTestResult,
    stress_ladder: Vec<StressTestResult>,
}

fn fmt_usd(val: f64) -> String {
    if val >= 1_000_000.0 {
        format!("${:.2}M", val / 1_000_000.0)
    } else if val >= 1_000.0 {
        format!("${:.1}K", val / 1_000.0)
    } else {
        format!("${:.2}", val)
    }
}

fn print_report(report: &RiskReport) {
    println!("==========================================================================================");
    println!(
        "SOLANA LENDING RISK MONITOR | {} | Slot {}",
        report.timestamp_utc, report.slot
    );
    println!(
        "Protocol: {} | Market: {} ({})",
        report.protocol,
        report.market_name,
        short_pubkey(&report.market_address)
    );
    println!("==========================================================================================");

    println!(
        "\n[1] RESERVE UTILIZATION & LIQUIDITY ({} reserves)",
        report.reserves.len()
    );
    println!(
        "{:<10} {:>10} {:>12} {:>12} {:>8} {:>9} {:<16}",
        "Asset", "Price", "Available", "Borrowed", "Util%", "LTV/LT", "Status"
    );
    println!("{}", "-".repeat(86));
    for r in &report.reserves {
        println!(
            "{:<10} {:>10} {:>12} {:>12} {:>7.1}% {:>4}/{:<4} {:<16}",
            r.symbol,
            format!("${:.4}", r.oracle_price_usd),
            fmt_usd(r.available_usd),
            fmt_usd(r.borrowed_usd),
            r.utilization_pct,
            r.ltv_pct,
            r.liquidation_threshold_pct,
            r.risk_flag
        );
    }

    let s = &report.summary;
    println!(
        "\n[2] LIVE MARK-TO-MARKET RISK SUMMARY (min_debt >= ${:.0})",
        report.min_debt_usd
    );
    println!(
        "  Obligations scanned : {} total | {} active borrowers | {} dust borrowers (<${:.0})",
        s.total_obligations, s.active_borrowers, s.dust_borrowers, report.min_debt_usd
    );
    println!(
        "  Active collateral   : {} | Active debt: {} | Bad debt: {} ({} pos)",
        fmt_usd(s.total_collateral_usd),
        fmt_usd(s.total_borrowed_usd),
        fmt_usd(s.bad_debt_usd),
        s.bad_debt_count
    );
    println!(
        "  Liquidatable (<1.00): {} positions | {}",
        s.liquidatable_count,
        fmt_usd(s.liquidatable_debt_usd)
    );
    println!(
        "  Critical (1.00-1.05): {} positions | {}",
        s.critical_count,
        fmt_usd(s.critical_debt_usd)
    );
    println!(
        "  Watch    (1.05-1.15): {} positions | {}",
        s.watch_count,
        fmt_usd(s.watch_debt_usd)
    );

    println!(
        "\n[3] TOP-{} HIGHEST-RISK POSITIONS (100% live cToken & accrued-rate MTM)",
        report.top_risky_positions.len()
    );
    println!(
        "{:<14} {:>8} {:>7} {:>12} {:>12} {:>10} {:<14}",
        "Obligation", "HF", "LTV%", "Collateral", "Debt", "BadDebt", "Status"
    );
    println!("{}", "-".repeat(86));
    for p in &report.top_risky_positions {
        println!(
            "{:<14} {:>8.4} {:>6.1}% {:>12} {:>12} {:>10} {:<14}",
            short_pubkey(&p.pubkey),
            p.health_factor,
            p.ltv_pct,
            fmt_usd(p.deposited_usd),
            fmt_usd(p.debt_usd),
            fmt_usd(p.bad_debt_usd),
            p.status
        );
    }

    let st = &report.stress_test;
    println!(
        "\n[4] COLLATERAL DRAWDOWN STRESS TEST (selected shock: -{:.1}%)",
        st.collateral_drop_pct
    );
    println!(
        "  At -{:>4.1}% collateral drop -> {} positions at risk ({} newly underwater) | Debt at risk: {} ({:.1}% of market) | Projected bad debt: {}",
        st.collateral_drop_pct,
        st.positions_at_risk,
        st.newly_at_risk,
        fmt_usd(st.debt_at_risk_usd),
        st.share_of_market_debt_pct,
        fmt_usd(st.projected_bad_debt_usd)
    );

    println!("\n  Drawdown Curve:");
    println!(
        "  {:<10} {:>10} {:>12} {:>14} {:>10} {:>14}",
        "Drop%", "At Risk", "Newly <1.0", "Debt at Risk", "% Market", "Proj BadDebt"
    );
    println!("  {}", "-".repeat(76));
    for row in &report.stress_ladder {
        println!(
            "  -{:<9.1} {:>10} {:>12} {:>14} {:>9.1}% {:>14}",
            row.collateral_drop_pct,
            row.positions_at_risk,
            row.newly_at_risk,
            fmt_usd(row.debt_at_risk_usd),
            row.share_of_market_debt_pct,
            fmt_usd(row.projected_bad_debt_usd)
        );
    }
    println!("==========================================================================================");
}

fn main() -> Result<()> {
    let cli = Cli::parse();
    let market = KaminoMarket::from_str_name(&cli.market)?;
    let rpc = SolanaRpcClient::new(&cli.rpc_url);

    let slot = rpc.get_slot()?;
    let reserves = rpc.fetch_kamino_reserves(market)?;
    let reserve_map: HashMap<String, ReserveMetrics> = reserves
        .iter()
        .map(|r| (r.pubkey.clone(), r.clone()))
        .collect();
    let elevation_lt_overrides = rpc.fetch_kamino_elevation_groups(market).unwrap_or_default();

    let (total_obligations, active_pubkeys, dust_borrowers) =
        rpc.fetch_kamino_active_pubkeys(market, cli.min_debt)?;

    let mut live_positions = if active_pubkeys.is_empty() {
        Vec::new()
    } else {
        rpc.fetch_kamino_obligations_live(&active_pubkeys, &reserve_map, &elevation_lt_overrides)?
    };
    live_positions.retain(|p| p.debt_usd >= cli.min_debt);
    live_positions.sort_by(|a, b| {
        a.health_factor
            .partial_cmp(&b.health_factor)
            .unwrap_or(std::cmp::Ordering::Equal)
    });

    let summary = summarize_market(
        total_obligations,
        dust_borrowers,
        &live_positions,
        cli.min_debt,
    );
    let top_risky_positions: Vec<PositionRisk> = live_positions
        .iter()
        .take(cli.top.max(1))
        .cloned()
        .collect();

    let stress_test = run_stress_test(&live_positions, cli.min_debt, cli.stress_drop);
    let mut ladder_drops = vec![5.0, 10.0, 20.0, 30.0];
    if !ladder_drops
        .iter()
        .any(|d| (*d - cli.stress_drop).abs() < 0.01)
    {
        ladder_drops.push(cli.stress_drop);
        ladder_drops.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
    }
    let stress_ladder: Vec<StressTestResult> = ladder_drops
        .into_iter()
        .map(|d| run_stress_test(&live_positions, cli.min_debt, d))
        .collect();

    let report = RiskReport {
        schema_version: "1.0.0",
        timestamp_utc: Utc::now().format("%Y-%m-%d %H:%M:%S UTC").to_string(),
        slot,
        protocol: "Kamino Lending v2",
        market_name: market.name().to_string(),
        market_address: market.address().to_string(),
        min_debt_usd: cli.min_debt,
        reserves,
        summary,
        top_risky_positions,
        stress_test,
        stress_ladder,
    };

    print_report(&report);

    if let Some(path) = cli.json {
        let json_str = serde_json::to_string_pretty(&report)
            .context("failed to serialize risk report to JSON")?;
        fs::write(&path, json_str)
            .with_context(|| format!("failed to write JSON report to {}", path.display()))?;
        println!("Exported JSON risk report to {}", path.display());
    }

    if let Some(path) = cli.csv {
        export::write_csv_report(&path, &live_positions)?;
        println!("Exported CSV positions report to {}", path.display());
    }

    if let Some(path) = cli.html {
        export::write_html_dashboard(&path, &report, &live_positions)?;
        println!("Generated interactive HTML dashboard at {}", path.display());
    }

    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::kamino::{
        classify_risk_status, decode_reserve, evaluate_obligation_live, sf_to_f64,
        MIN_OBLIGATION_LEN, MIN_RESERVE_LEN,
    };

    const Q60: u128 = 1u128 << 60;

    fn write_u128(buf: &mut [u8], off: usize, val: u128) {
        buf[off..off + 16].copy_from_slice(&val.to_le_bytes());
    }

    fn write_u64(buf: &mut [u8], off: usize, val: u64) {
        buf[off..off + 8].copy_from_slice(&val.to_le_bytes());
    }

    #[test]
    fn test_sf_to_f64_precision() {
        assert!((sf_to_f64(Q60) - 1.0).abs() < 1e-12);
        assert!((sf_to_f64(Q60 * 3 + Q60 / 4) - 3.25).abs() < 1e-12);
        assert_eq!(sf_to_f64(0), 0.0);
    }

    #[test]
    fn test_decode_reserve_and_exchange_rates() {
        let mut buf = vec![0u8; MIN_RESERVE_LEN];
        write_u64(&mut buf, 224, 100_000_000_000); // 100,000 USDC available
        write_u128(&mut buf, 232, 900_000_000_000u128 * Q60); // 900,000 USDC borrowed
        write_u128(&mut buf, 248, Q60); // Price = $1.00
        write_u64(&mut buf, 272, 6); // 6 decimals
        write_u128(&mut buf, 296, Q60 + Q60 / 2); // cumulative_borrow_rate = 1.50
        write_u64(&mut buf, 2592, 800_000_000_000); // cToken supply -> exchange rate = 1.25
        buf[4872] = 80;
        buf[4873] = 85;
        buf[5032..5036].copy_from_slice(b"USDC");

        let res = decode_reserve("ReserveTest111111111111111111111111111111111", &buf).unwrap();
        assert_eq!(res.symbol, "USDC");
        assert!((res.utilization_pct - 90.0).abs() < 1e-6);
        assert!((res.ctoken_exchange_rate - 1.25).abs() < 1e-6);
        assert!((res.cumulative_borrow_rate - 1.50).abs() < 1e-6);
        assert_eq!(res.risk_flag, "HIGH_UTIL");
    }

    #[test]
    fn test_decode_reserve_rejects_short_buffer() {
        assert!(decode_reserve("TestPubkey", &vec![0u8; 100]).is_err());
    }

    #[test]
    fn test_live_mtm_ignores_stale_cached_borrow_factor_inflation() {
        // Reproduces real Kamino JLP/USDC position where cached fields show false HF < 1.0
        // due to borrow_factor inflation, while live cToken + accrued borrow rate HF is ~1.073.
        let jlp_bytes = [1u8; 32];
        let usdc_bytes = [2u8; 32];
        let jlp_pk = bs58::encode(&jlp_bytes).into_string();
        let usdc_pk = bs58::encode(&usdc_bytes).into_string();

        let mut reserves = HashMap::new();
        reserves.insert(
            jlp_pk.clone(),
            ReserveMetrics {
                pubkey: jlp_pk,
                symbol: "JLP".to_string(),
                decimals: 6,
                oracle_price_usd: 3.243554,
                available_tokens: 8_000_000.0,
                borrowed_tokens: 0.0,
                available_usd: 25_948_432.0,
                borrowed_usd: 0.0,
                utilization_pct: 0.0,
                ltv_pct: 84,
                liquidation_threshold_pct: 85,
                ctoken_exchange_rate: 1.000002,
                cumulative_borrow_rate: 1.0,
                risk_flag: "COLLATERAL_ONLY".to_string(),
            },
        );
        reserves.insert(
            usdc_pk.clone(),
            ReserveMetrics {
                pubkey: usdc_pk,
                symbol: "USDC".to_string(),
                decimals: 6,
                oracle_price_usd: 0.999766,
                available_tokens: 1_500_000.0,
                borrowed_tokens: 13_480_000.0,
                available_usd: 1_499_649.0,
                borrowed_usd: 13_476_845.0,
                utilization_pct: 90.0,
                ltv_pct: 0,
                liquidation_threshold_pct: 0,
                ctoken_exchange_rate: 1.21329,
                cumulative_borrow_rate: 1.412807,
                risk_flag: "HIGH_UTIL".to_string(),
            },
        );

        let mut obl = vec![0u8; MIN_OBLIGATION_LEN];
        // Deposit 0: 3,782.324591 JLP cTokens
        obl[96..128].copy_from_slice(&jlp_bytes);
        write_u64(&mut obl, 96 + 32, 3_782_324_591);
        // Borrow 0: 9,703.566372 USDC at rate 1.410192
        obl[1208..1240].copy_from_slice(&usdc_bytes);
        write_u128(&mut obl, 1208 + 32, (1.410192 * (Q60 as f64)) as u128);
        write_u128(&mut obl, 1208 + 88, 9_703_566_372u128 * Q60);
        // Poison cached USD summary fields with inflated borrow_factor debt ($10,781 > $10,628)
        write_u128(&mut obl, 2208, 10_781u128 * Q60);
        write_u128(&mut obl, 2256, 10_628u128 * Q60);

        let pos = evaluate_obligation_live("OblTest", &obl, &reserves, &HashMap::new()).unwrap();
        assert!(pos.health_factor > 1.07 && pos.health_factor < 1.08);
        assert!(pos.ltv_pct > 79.0 && pos.ltv_pct < 79.5);
        assert_eq!(pos.status, "WATCH");
        assert_eq!(pos.bad_debt_usd, 0.0);
    }

    #[test]
    fn test_risk_classification_tiers() {
        assert_eq!(classify_risk_status(0.80, 900.0, 1000.0), "BAD_DEBT");
        assert_eq!(classify_risk_status(0.98, 1150.0, 1000.0), "LIQUIDATABLE");
        assert_eq!(classify_risk_status(1.03, 1210.0, 1000.0), "CRITICAL");
        assert_eq!(classify_risk_status(1.10, 1295.0, 1000.0), "WATCH");
        assert_eq!(classify_risk_status(1.50, 1765.0, 1000.0), "HEALTHY");
    }

    #[test]
    fn test_stress_test_drawdown_exact_bad_debt() {
        let mk_pos = |pk: &str, coll: f64, debt: f64| PositionRisk {
            pubkey: pk.to_string(),
            owner: "Owner111".to_string(),
            elevation_group: 0,
            deposited_usd: coll,
            debt_usd: debt,
            unhealthy_borrow_usd: coll * 0.85,
            health_factor: (coll * 0.85) / debt,
            ltv_pct: (debt / coll) * 100.0,
            bad_debt_usd: (debt - coll).max(0.0),
            status: "WATCH".to_string(),
        };

        let positions = vec![
            // Collateral $1,250, Debt $1,000 -> HF = 1.0625
            // At -10%: coll=$1,125, HF=0.95625 (at risk, $0 bad debt)
            // At -30%: coll=$875, HF=0.74375 (at risk, $125 exact bad debt)
            mk_pos("PosA", 1_250.0, 1_000.0),
            mk_pos("PosB", 3_000.0, 1_500.0),
        ];

        let st10 = run_stress_test(&positions, 100.0, 10.0);
        assert_eq!(st10.positions_at_risk, 1);
        assert_eq!(st10.newly_at_risk, 1);
        assert!((st10.debt_at_risk_usd - 1_000.0).abs() < 1e-6);
        assert!((st10.projected_bad_debt_usd).abs() < 1e-6);

        let st30 = run_stress_test(&positions, 100.0, 30.0);
        assert_eq!(st30.positions_at_risk, 1);
        assert!((st30.projected_bad_debt_usd - 125.0).abs() < 1e-6);
    }

    #[test]
    fn test_decode_lending_market_elevation_groups() {
        let mut mkt = vec![0u8; kamino::MIN_LENDING_MARKET_LEN];
        mkt[200 + 2] = 1;
        mkt[200 + 4] = 92;
        mkt[200 + 7 * 72 + 2] = 8;
        mkt[200 + 7 * 72 + 4] = 95;

        let map = kamino::decode_lending_market_elevation_groups(&mkt).unwrap();
        assert_eq!(map.get(&1), Some(&92));
        assert_eq!(map.get(&8), Some(&95));
        assert_eq!(map.get(&2), None);
    }

    #[test]
    fn test_csv_export_format() {
        let pos = vec![PositionRisk {
            pubkey: "Obl111".to_string(),
            owner: "Own111".to_string(),
            elevation_group: 2,
            deposited_usd: 1200.5,
            debt_usd: 950.25,
            unhealthy_borrow_usd: 1104.46,
            health_factor: 1.1623,
            ltv_pct: 79.15,
            bad_debt_usd: 0.0,
            status: "HEALTHY".to_string(),
        }];
        let csv = export::render_csv(&pos);
        assert!(csv.starts_with("pubkey,owner,elevation_group,deposited_usd,debt_usd"));
        assert!(csv.contains("Obl111,Own111,2,1200.50,950.25,1.1623,79.15,0.00,HEALTHY"));
    }
}

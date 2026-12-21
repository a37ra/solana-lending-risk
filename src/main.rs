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
    fn test_decode_reserve_and_fee_adjusted_exchange_rates() {
        let mut buf = vec![0u8; MIN_RESERVE_LEN];
        write_u64(&mut buf, 224, 100_000_000_000); // 100,000 USDC available
        write_u128(&mut buf, 232, 900_000_000_000u128 * Q60); // 900,000 USDC borrowed
        write_u128(&mut buf, 248, Q60); // Price = $1.00
        write_u64(&mut buf, 272, 6); // 6 decimals
        write_u128(&mut buf, 296, Q60 + Q60 / 2); // cumulative_borrow_rate = 1.50
        write_u128(&mut buf, 328, 20_000_000_000u128 * Q60); // 20,000 protocol fees
        write_u128(&mut buf, 344, 20_000_000_000u128 * Q60); // 20,000 referrer fees
        write_u64(&mut buf, 2592, 800_000_000_000); // cToken supply -> (1,000k - 40k)/800k = 1.20
        buf[4872] = 80;
        buf[4873] = 85;
        write_u64(&mut buf, 5008, 125); // borrow_factor_pct = 125%
        buf[5032..5036].copy_from_slice(b"USDC");

        let res = decode_reserve("ReserveTest111111111111111111111111111111111", &buf).unwrap();
        assert_eq!(res.symbol, "USDC");
        assert!(res.is_stable);
        assert_eq!(res.borrow_factor_pct, 125);
        assert!((res.utilization_pct - 90.0).abs() < 1e-6);
        assert!((res.ctoken_exchange_rate - 1.20).abs() < 1e-6);
        assert!((res.cumulative_borrow_rate - 1.50).abs() < 1e-6);
        assert_eq!(res.risk_flag, "HIGH_UTIL");
    }

    #[test]
    fn test_decode_reserve_rejects_short_buffer() {
        assert!(decode_reserve("TestPubkey", &vec![0u8; 100]).is_err());
    }

    #[test]
    fn test_klend_borrow_factor_applied_outside_emode_and_waived_in_emode() {
        let jlp_bytes = [1u8; 32];
        let sol_bytes = [2u8; 32];
        let jlp_pk = bs58::encode(&jlp_bytes).into_string();
        let sol_pk = bs58::encode(&sol_bytes).into_string();

        let mut reserves = HashMap::new();
        reserves.insert(
            jlp_pk.clone(),
            ReserveMetrics {
                pubkey: jlp_pk,
                symbol: "JLP".to_string(),
                decimals: 6,
                oracle_price_usd: 3.0,
                available_tokens: 1_000_000.0,
                borrowed_tokens: 0.0,
                available_usd: 3_000_000.0,
                borrowed_usd: 0.0,
                utilization_pct: 0.0,
                ltv_pct: 80,
                liquidation_threshold_pct: 85,
                borrow_factor_pct: 100,
                ctoken_exchange_rate: 1.0,
                cumulative_borrow_rate: 1.0,
                is_stable: false,
                risk_flag: "COLLATERAL_ONLY".to_string(),
            },
        );
        reserves.insert(
            sol_pk.clone(),
            ReserveMetrics {
                pubkey: sol_pk,
                symbol: "SOL".to_string(),
                decimals: 6,
                oracle_price_usd: 100.0,
                available_tokens: 10_000.0,
                borrowed_tokens: 5_000.0,
                available_usd: 1_000_000.0,
                borrowed_usd: 500_000.0,
                utilization_pct: 33.3,
                ltv_pct: 74,
                liquidation_threshold_pct: 80,
                borrow_factor_pct: 125, // 125% borrow factor outside eMode
                ctoken_exchange_rate: 1.0,
                cumulative_borrow_rate: 1.0,
                is_stable: false,
                risk_flag: "OK".to_string(),
            },
        );

        let mut obl = vec![0u8; MIN_OBLIGATION_LEN];
        // Deposit: 1,000 JLP ($3,000) -> unhealthy = $2,550 (85%)
        obl[96..128].copy_from_slice(&jlp_bytes);
        write_u64(&mut obl, 96 + 32, 1_000_000_000);
        // Borrow: 22 SOL ($2,200 raw; $2,750 borrow-factor adjusted at 125%)
        obl[1208..1240].copy_from_slice(&sol_bytes);
        write_u128(&mut obl, 1208 + 32, Q60);
        write_u128(&mut obl, 1208 + 88, 22_000_000u128 * Q60);

        // Outside eMode (elevation_group = 0): adj_debt = $2,750 > $2,550 -> HF = 0.9273 (LIQUIDATABLE)
        let pos_no_emode =
            evaluate_obligation_live("OblNoEmode", &obl, &reserves, &HashMap::new()).unwrap();
        assert!((pos_no_emode.adj_debt_usd - 2_750.0).abs() < 1e-4);
        assert!(pos_no_emode.health_factor < 0.93);
        assert_eq!(pos_no_emode.status, "LIQUIDATABLE");

        // Inside eMode (elevation_group = 1, LT = 90%): borrow_factor waived -> adj_debt = $2,200, unh = $2,700 -> HF = 1.227
        obl[2285] = 1;
        let mut eg = HashMap::new();
        eg.insert(1u8, 90u8);
        let pos_emode = evaluate_obligation_live("OblEmode", &obl, &reserves, &eg).unwrap();
        assert!((pos_emode.adj_debt_usd - 2_200.0).abs() < 1e-4);
        assert!(pos_emode.health_factor > 1.22);
        assert_eq!(pos_emode.status, "HEALTHY");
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
    fn test_correlated_stress_test_hedges_lst_sol_and_stable_pairs() {
        // Position A: Volatile collateral ($1,250 JLP) vs Stable debt ($1,000 USDC) -> exposed to shock
        let pos_exposed = PositionRisk {
            pubkey: "PosExposed".to_string(),
            owner: "Own1".to_string(),
            elevation_group: 0,
            deposited_usd: 1_250.0,
            debt_usd: 1_000.0,
            adj_debt_usd: 1_000.0,
            unhealthy_borrow_usd: 1_062.5,
            volatile_collateral_usd: 1_250.0,
            stable_collateral_usd: 0.0,
            volatile_unhealthy_usd: 1_062.5,
            stable_unhealthy_usd: 0.0,
            volatile_debt_usd: 0.0,
            stable_debt_usd: 1_000.0,
            volatile_adj_debt_usd: 0.0,
            stable_adj_debt_usd: 1_000.0,
            health_factor: 1.0625,
            ltv_pct: 80.0,
            bad_debt_usd: 0.0,
            status: "WATCH".to_string(),
        };
        // Position B: Correlated Volatile/Volatile ($10,000 JitoSOL vs $8,800 SOL, eMode 92% LT) -> hedged!
        let pos_lst_sol = PositionRisk {
            pubkey: "PosLstSol".to_string(),
            owner: "Own2".to_string(),
            elevation_group: 1,
            deposited_usd: 10_000.0,
            debt_usd: 8_800.0,
            adj_debt_usd: 8_800.0,
            unhealthy_borrow_usd: 9_200.0,
            volatile_collateral_usd: 10_000.0,
            stable_collateral_usd: 0.0,
            volatile_unhealthy_usd: 9_200.0,
            stable_unhealthy_usd: 0.0,
            volatile_debt_usd: 8_800.0,
            stable_debt_usd: 0.0,
            volatile_adj_debt_usd: 8_800.0,
            stable_adj_debt_usd: 0.0,
            health_factor: 9_200.0 / 8_800.0,
            ltv_pct: 88.0,
            bad_debt_usd: 0.0,
            status: "CRITICAL".to_string(),
        };

        let positions = vec![pos_exposed, pos_lst_sol];

        // At -10%: ONLY PosExposed enters liquidation; PosLstSol stays HF = 1.0455 (hedged!)
        let st10 = run_stress_test(&positions, 100.0, 10.0);
        assert_eq!(st10.positions_at_risk, 1);
        assert!((st10.debt_at_risk_usd - 1_000.0).abs() < 1e-6);
        assert!((st10.projected_bad_debt_usd).abs() < 1e-6);

        // At -30%: STILL only PosExposed at risk ($125 exact bad debt); PosLstSol remains safe!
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
            adj_debt_usd: 950.25,
            unhealthy_borrow_usd: 1104.46,
            volatile_collateral_usd: 1200.5,
            stable_collateral_usd: 0.0,
            volatile_unhealthy_usd: 1104.46,
            stable_unhealthy_usd: 0.0,
            volatile_debt_usd: 0.0,
            stable_debt_usd: 950.25,
            volatile_adj_debt_usd: 0.0,
            stable_adj_debt_usd: 950.25,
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

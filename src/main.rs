use anyhow::{Context, Result};
use chrono::Utc;
use clap::Parser;
use std::collections::HashMap;
use std::fs;
use std::path::PathBuf;

use solana_lending_risk::export;
use solana_lending_risk::kamino::{short_pubkey, KaminoMarket, PositionRisk, ReserveMetrics};
#[cfg(test)]
use solana_lending_risk::risk::run_stress_test;
use solana_lending_risk::risk::{
    build_hf_histogram, exclude_emode_positions, run_stress_test_with_depeg,
    sort_positions_by_debt_at_risk, summarize_market, StressTestResult,
};
use solana_lending_risk::rpc::SolanaRpcClient;
use solana_lending_risk::RiskReport;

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

    /// Simulate a correlated non-stablecoin drawdown of X% (e.g. --stress-drop 10).
    #[arg(long, default_value_t = 10.0)]
    stress_drop: f64,

    /// Optional stablecoin collateral depeg shock in percent (e.g. --depeg-pct 5).
    #[arg(long, default_value_t = 0.0)]
    depeg_pct: f64,

    /// Optional file path to export the full structured risk report as JSON.
    #[arg(long)]
    json: Option<PathBuf>,

    /// Optional file path to export all live evaluated positions as CSV.
    #[arg(long)]
    csv: Option<PathBuf>,

    /// Optional file path to generate an interactive dark-mode HTML risk dashboard.
    #[arg(long)]
    html: Option<PathBuf>,

    /// Exit with code 2 if any active bad debt (> $0) is detected (for CI / cron alerts).
    #[arg(long, default_value_t = false)]
    fail_on_bad_debt: bool,

    /// Exit with code 2 if any active position is liquidatable (HF < 1.00).
    #[arg(long, default_value_t = false)]
    fail_on_liquidatable: bool,

    /// Excludes all e-mode positions.
    #[arg(long, default_value_t = false)]
    exclude_emode: bool,

    /// Exit with code 2 if any reserve with >= $50K borrowed reaches utilization >= PCT%.
    #[arg(long)]
    fail_on_util: Option<f64>,
}

fn evaluate_ci_gates(
    report: &RiskReport,
    fail_on_bad_debt: bool,
    fail_on_liquidatable: bool,
    fail_on_util: Option<f64>,
) -> Vec<String> {
    let mut breaches = Vec::new();
    if fail_on_bad_debt && report.summary.bad_debt_usd > 0.0 {
        breaches.push(format!(
            "bad debt detected: {} across {} position(s)",
            fmt_usd(report.summary.bad_debt_usd),
            report.summary.bad_debt_count
        ));
    }
    if fail_on_liquidatable && report.summary.liquidatable_count > 0 {
        breaches.push(format!(
            "liquidatable positions detected: {} position(s) ({})",
            report.summary.liquidatable_count,
            fmt_usd(report.summary.liquidatable_debt_usd)
        ));
    }
    if let Some(max_util) = fail_on_util {
        for r in &report.reserves {
            if r.borrowed_usd >= 50_000.0 && r.utilization_pct >= max_util {
                breaches.push(format!(
                    "reserve {} utilization {:.1}% >= {:.1}% (borrowed {})",
                    r.symbol,
                    r.utilization_pct,
                    max_util,
                    fmt_usd(r.borrowed_usd)
                ));
            }
        }
    }
    breaches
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
    println!("============================================================================================");
    println!(
        "SOLANA LENDING RISK MONITOR | {} | Slot {}..{}",
        report.timestamp_utc, report.slot, report.slot_end
    );
    println!(
        "Protocol: {} | Market: {} ({})",
        report.protocol,
        report.market_name,
        short_pubkey(&report.market_address)
    );
    println!("============================================================================================");

    println!(
        "\n[1] RESERVE UTILIZATION & LIQUIDITY ({} reserves)",
        report.reserves.len()
    );
    println!(
        "{:<10} {:>10} {:>7} {:>11} {:>11} {:>7} {:>8} {:<15}",
        "Asset", "Price", "Age", "Available", "Borrowed", "Util%", "LTV/LT", "Status"
    );
    println!("{}", "-".repeat(90));
    for r in &report.reserves {
        let age = if r.price_last_updated_ts == 0 {
            "n/a".to_string()
        } else {
            format!("{}s", r.price_age_secs)
        };
        println!(
            "{:<10} {:>10} {:>7} {:>11} {:>11} {:>6.1}% {:>3}/{:<4} {:<15}",
            r.symbol,
            format!("${:.4}", r.oracle_price_usd),
            age,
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
        "\n[2] MARK-TO-MARKET RISK SUMMARY (min_debt >= ${:.0})",
        report.min_debt_usd
    );
    println!(
        "  Obligations scanned : {} total | {} active borrowers | {} dust borrowers (<${:.0})",
        s.total_obligations, s.active_borrowers, s.dust_borrowers, report.min_debt_usd
    );
    println!(
        "  Active collateral   : {} | Active debt: {} | Top-10 borrowers: {} ({:.1}%)",
        fmt_usd(s.total_collateral_usd),
        fmt_usd(s.total_borrowed_usd),
        fmt_usd(s.top10_debt_usd),
        s.top10_debt_share_pct
    );
    println!(
        "  Bad debt            : {} ({} pos) | Liquidatable (<1.00): {} positions | {}",
        fmt_usd(s.bad_debt_usd),
        s.bad_debt_count,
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
        "  Scan diagnostics    : res_decode_err={} | obl_decode_err={} | unknown_res_refs={} | stale_reserve_prices={}",
        s.reserve_decode_errors,
        s.obligation_decode_errors,
        s.unknown_reserve_refs,
        s.stale_reserve_prices
    );
    if s.reserve_decode_errors > 0 || s.obligation_decode_errors > 0 || s.unknown_reserve_refs > 0 {
        println!(
            "  WARNING             : partial decode detected (res_decode_err={}, obl_decode_err={}, unknown_res_refs={}); affected obligations excluded from active risk totals",
            s.reserve_decode_errors, s.obligation_decode_errors, s.unknown_reserve_refs
        );
    }
    if s.stale_reserve_prices > 0 {
        println!(
            "  Note                : {} reserve(s) have cached prices >300s old (STALE_RESERVE_PRICE = last Reserve refresh, not oracle outage)",
            s.stale_reserve_prices
        );
    }
    if report.exclude_emode {
        println!(
            "  Filter              : --exclude-emode active (excluded {} active eMode position(s))",
            report.excluded_emode_positions
        );
    }

    println!(
        "\n[3] TOP-{} AT-RISK POSITIONS (HF < 1.15 ranked by severity & USD debt exposure)",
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
        "\n[4] CORRELATED DRAWDOWN STRESS TEST (non-stablecoin shock: -{:.1}%)",
        st.collateral_drop_pct
    );
    println!(
        "  At -{:>4.1}% shock -> {} positions at risk ({} newly underwater) | Debt at risk: {} ({:.1}% of market) | Lower-bound bad debt: {}",
        st.collateral_drop_pct,
        st.positions_at_risk,
        st.newly_at_risk,
        fmt_usd(st.debt_at_risk_usd),
        st.share_of_market_debt_pct,
        fmt_usd(st.projected_bad_debt_usd)
    );

    println!(
        "\n  Drawdown Curve (volatile collateral & debt move together; stables pegged at $1.00):"
    );
    println!(
        "  {:<10} {:>10} {:>12} {:>14} {:>10} {:>14}",
        "Drop%", "At Risk", "Newly <1.0", "Debt at Risk", "% Market", "LB BadDebt"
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
    println!("============================================================================================");
}

fn main() -> Result<()> {
    let cli = Cli::parse();
    let market = KaminoMarket::from_str_name(&cli.market)?;
    let rpc = SolanaRpcClient::new(&cli.rpc_url);
    let now_unix_ts = Utc::now().timestamp().max(0) as u64;

    let slot = rpc.get_slot()?;
    // Fail fast if LendingMarket ElevationGroup (eMode) data cannot be fetched:
    // silently falling back to empty eMode would produce false liquidations.
    let elevation_lt_overrides = rpc
        .fetch_kamino_elevation_groups(market)
        .context("failed to load LendingMarket ElevationGroup (eMode) thresholds")?;
    let (reserves, reserve_decode_errors) = rpc.fetch_kamino_reserves(market, now_unix_ts)?;
    let stale_reserve_prices = reserves.iter().filter(|r| r.price_stale).count();

    let reserve_map: HashMap<String, ReserveMetrics> = reserves
        .iter()
        .map(|r| (r.pubkey.clone(), r.clone()))
        .collect();

    let (total_obligations, active_pubkeys, dust_borrowers) =
        rpc.fetch_kamino_active_pubkeys(market, cli.min_debt)?;

    let (mut live_positions, obligation_decode_errors, slot_end_raw) = if active_pubkeys.is_empty()
    {
        (Vec::new(), 0, slot)
    } else {
        rpc.fetch_kamino_obligations_live(&active_pubkeys, &reserve_map, &elevation_lt_overrides)?
    };
    let slot_end = slot_end_raw.max(slot);

    let excluded_emode_positions =
        exclude_emode_positions(&mut live_positions, cli.min_debt, cli.exclude_emode);

    let summary = summarize_market(
        total_obligations,
        dust_borrowers,
        &live_positions,
        cli.min_debt,
        reserve_decode_errors,
        obligation_decode_errors,
        stale_reserve_prices,
    );

    live_positions.retain(|p| p.debt_usd >= cli.min_debt && p.unknown_reserve_refs == 0);
    let hf_histogram = build_hf_histogram(&live_positions, cli.min_debt);
    sort_positions_by_debt_at_risk(&mut live_positions);

    let top_risky_positions: Vec<PositionRisk> = live_positions
        .iter()
        .take(cli.top.max(1))
        .cloned()
        .collect();

    let stress_test = run_stress_test_with_depeg(
        &live_positions,
        cli.min_debt,
        cli.stress_drop,
        cli.depeg_pct,
    );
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
        .map(|d| run_stress_test_with_depeg(&live_positions, cli.min_debt, d, cli.depeg_pct))
        .collect();

    let now_dt = Utc::now();
    let report = RiskReport {
        schema_version: "1.2.0",
        timestamp_utc: now_dt.format("%Y-%m-%d %H:%M:%S UTC").to_string(),
        timestamp_unix: now_dt.timestamp().max(0) as u64,
        slot,
        slot_end,
        protocol: "Kamino Lending v2",
        market_name: market.name().to_string(),
        market_address: market.address().to_string(),
        min_debt_usd: cli.min_debt,
        reserves,
        summary,
        hf_histogram,
        top_risky_positions,
        stress_test,
        stress_ladder,
        depeg_pct: cli.depeg_pct,
        exclude_emode: cli.exclude_emode,
        excluded_emode_positions,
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

    let breaches = evaluate_ci_gates(
        &report,
        cli.fail_on_bad_debt,
        cli.fail_on_liquidatable,
        cli.fail_on_util,
    );
    if !breaches.is_empty() {
        eprintln!("CI RISK GATE BREACHED:");
        for b in &breaches {
            eprintln!("  - {}", b);
        }
        std::process::exit(2);
    }

    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use solana_lending_risk::kamino::{
        classify_risk_status, decode_lending_market_elevation_groups, decode_reserve,
        evaluate_obligation_live, is_stable_mint, sf_to_f64, MIN_LENDING_MARKET_LEN,
        MIN_OBLIGATION_LEN, MIN_RESERVE_LEN, STABLE_MINTS,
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
    fn test_decode_reserve_fee_adjusted_rate_and_stale_oracle_flag() {
        let mut buf = vec![0u8; MIN_RESERVE_LEN];
        write_u64(&mut buf, 224, 100_000_000_000); // 100,000 USDC available
        write_u128(&mut buf, 232, 900_000_000_000u128 * Q60); // 900,000 USDC borrowed
        write_u128(&mut buf, 248, Q60); // Price = $1.00
        write_u64(&mut buf, 264, 1_700_000_000); // last updated ts
        write_u64(&mut buf, 272, 6); // 6 decimals
        write_u128(&mut buf, 296, Q60 + Q60 / 2); // cumulative_borrow_rate = 1.50
        write_u128(&mut buf, 328, 20_000_000_000u128 * Q60); // 20,000 protocol fees
        write_u128(&mut buf, 344, 20_000_000_000u128 * Q60); // 20,000 referrer fees
        write_u64(&mut buf, 2592, 800_000_000_000); // cToken supply -> (1,000k - 40k)/800k = 1.20
        buf[4872] = 80;
        buf[4873] = 85;
        write_u64(&mut buf, 5008, 125); // borrow_factor_pct = 125%
        buf[5032..5036].copy_from_slice(b"USDC");

        // Fresh price (age = 10s) -> HIGH_UTIL
        let fresh = decode_reserve("ReserveFresh", &buf, 1_700_000_010).unwrap();
        assert_eq!(fresh.symbol, "USDC");
        assert!(fresh.is_stable);
        assert_eq!(fresh.borrow_factor_pct, 125);
        assert!(!fresh.price_stale);
        assert_eq!(fresh.price_age_secs, 10);
        assert!((fresh.ctoken_exchange_rate - 1.20).abs() < 1e-6);
        assert_eq!(fresh.risk_flag, "HIGH_UTIL");

        // Stale price (age = 600s > 300s) -> STALE_RESERVE_PRICE
        let stale = decode_reserve("ReserveStale", &buf, 1_700_000_600).unwrap();
        assert!(stale.price_stale);
        assert_eq!(stale.risk_flag, "STALE_RESERVE_PRICE");

        // Fail-fast: invalid decimals (>18) or borrow_factor (<100) must error instead of clamping
        let mut bad_dec = buf.clone();
        write_u64(&mut bad_dec, 272, 25);
        assert!(decode_reserve("BadDec", &bad_dec, 1_700_000_010).is_err());

        let mut bad_bf = buf.clone();
        write_u64(&mut bad_bf, 5008, 50);
        assert!(decode_reserve("BadBf", &bad_bf, 1_700_000_010).is_err());
    }

    #[test]
    fn test_decode_reserve_rejects_short_buffer() {
        assert!(decode_reserve("TestPubkey", &[0u8; 100], 1_700_000_000).is_err());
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
                mint: "27G8MtK7VtTcCHkpASjSDdkWWYfoqT6ggEuKidVJidD4".to_string(),
                symbol: "JLP".to_string(),
                decimals: 6,
                oracle_price_usd: 3.0,
                price_last_updated_ts: 1_700_000_000,
                price_age_secs: 5,
                price_stale: false,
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
                mint: "So11111111111111111111111111111111111111112".to_string(),
                symbol: "SOL".to_string(),
                decimals: 6,
                oracle_price_usd: 100.0,
                price_last_updated_ts: 1_700_000_000,
                price_age_secs: 5,
                price_stale: false,
                available_tokens: 10_000.0,
                borrowed_tokens: 5_000.0,
                available_usd: 1_000_000.0,
                borrowed_usd: 500_000.0,
                utilization_pct: 33.3,
                ltv_pct: 74,
                liquidation_threshold_pct: 80,
                borrow_factor_pct: 125,
                ctoken_exchange_rate: 1.0,
                cumulative_borrow_rate: 1.0,
                is_stable: false,
                risk_flag: "OK".to_string(),
            },
        );

        let mut obl = vec![0u8; MIN_OBLIGATION_LEN];
        obl[96..128].copy_from_slice(&jlp_bytes);
        write_u64(&mut obl, 96 + 32, 1_000_000_000);
        obl[1208..1240].copy_from_slice(&sol_bytes);
        write_u128(&mut obl, 1208 + 32, Q60);
        write_u128(&mut obl, 1208 + 88, 22_000_000u128 * Q60);

        let pos_no_emode =
            evaluate_obligation_live("OblNoEmode", &obl, &reserves, &HashMap::new()).unwrap();
        assert!((pos_no_emode.adj_debt_usd - 2_750.0).abs() < 1e-4);
        assert!(pos_no_emode.health_factor < 0.93);
        assert_eq!(pos_no_emode.status, "LIQUIDATABLE");

        obl[2285] = 1;
        let mut eg = HashMap::new();
        eg.insert(1u8, 90u8);
        let pos_emode = evaluate_obligation_live("OblEmode", &obl, &reserves, &eg).unwrap();
        assert!((pos_emode.adj_debt_usd - 2_200.0).abs() < 1e-4);
        assert!(pos_emode.health_factor > 1.22);
        assert_eq!(pos_emode.status, "HEALTHY");
    }

    #[test]
    fn test_unknown_reserve_flags_incomplete_instead_of_false_bad_debt() {
        let mut obl = vec![0u8; MIN_OBLIGATION_LEN];
        obl[96..128].copy_from_slice(&[9u8; 32]); // unknown collateral reserve
        write_u64(&mut obl, 96 + 32, 1_000_000);
        let pos =
            evaluate_obligation_live("OblUnknown", &obl, &HashMap::new(), &HashMap::new()).unwrap();
        assert_eq!(pos.unknown_reserve_refs, 1);
        assert_eq!(pos.status, "INCOMPLETE");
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
            unknown_reserve_refs: 0,
            status: "WATCH".to_string(),
        };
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
            unknown_reserve_refs: 0,
            status: "CRITICAL".to_string(),
        };

        let positions = vec![pos_exposed, pos_lst_sol];
        let st10 = run_stress_test(&positions, 100.0, 10.0);
        assert_eq!(st10.positions_at_risk, 1);
        assert!((st10.debt_at_risk_usd - 1_000.0).abs() < 1e-6);
        assert!((st10.projected_bad_debt_usd).abs() < 1e-6);

        let st30 = run_stress_test(&positions, 100.0, 30.0);
        assert_eq!(st30.positions_at_risk, 1);
        assert!((st30.projected_bad_debt_usd - 125.0).abs() < 1e-6);
    }

    #[test]
    fn test_decode_lending_market_elevation_groups() {
        let mut mkt = vec![0u8; MIN_LENDING_MARKET_LEN];
        mkt[200 + 2] = 1;
        mkt[200 + 4] = 92;
        mkt[200 + 7 * 72 + 2] = 8;
        mkt[200 + 7 * 72 + 4] = 95;

        let map = decode_lending_market_elevation_groups(&mkt).unwrap();
        assert_eq!(map.get(&1), Some(&92));
        assert_eq!(map.get(&8), Some(&95));
        assert_eq!(map.get(&2), None);
    }

    #[test]
    fn test_csv_and_html_xss_escape() {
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
            unknown_reserve_refs: 0,
            status: "HEALTHY".to_string(),
        }];
        let csv = export::render_csv(&pos);
        assert!(csv.starts_with("pubkey,owner,elevation_group,deposited_usd,debt_usd"));
        assert!(csv.contains("Obl111,Own111,2,1200.50,950.25,1.1623,79.15,0.00,HEALTHY"));

        assert_eq!(
            export::html_escape("<script>alert('x')</script>"),
            "&lt;script&gt;alert(&#39;x&#39;)&lt;/script&gt;"
        );
    }

    #[test]
    fn test_stable_mint_whitelist_valid_pubkeys() {
        assert!(!STABLE_MINTS.is_empty());
        for mint in STABLE_MINTS {
            let decoded = bs58::decode(mint)
                .into_vec()
                .unwrap_or_else(|e| panic!("invalid base58 in STABLE_MINTS ({mint}): {e}"));
            assert_eq!(
                decoded.len(),
                32,
                "STABLE_MINTS entry {mint} decoded to {} bytes instead of 32",
                decoded.len()
            );
            assert!(is_stable_mint(mint));
        }
        assert!(!is_stable_mint(
            "So11111111111111111111111111111111111111112"
        ));
    }

    #[test]
    fn test_debt_at_risk_sorting_and_hf_histogram() {
        let mk = |pk: &str, owner: &str, hf: f64, debt: f64| PositionRisk {
            pubkey: pk.to_string(),
            owner: owner.to_string(),
            elevation_group: 0,
            deposited_usd: debt * 1.25,
            debt_usd: debt,
            adj_debt_usd: debt,
            unhealthy_borrow_usd: debt * hf,
            volatile_collateral_usd: debt * 1.25,
            stable_collateral_usd: 0.0,
            volatile_unhealthy_usd: debt * hf,
            stable_unhealthy_usd: 0.0,
            volatile_debt_usd: 0.0,
            stable_debt_usd: debt,
            volatile_adj_debt_usd: 0.0,
            stable_adj_debt_usd: debt,
            health_factor: hf,
            ltv_pct: 80.0,
            bad_debt_usd: 0.0,
            unknown_reserve_refs: 0,
            status: "WATCH".to_string(),
        };

        let mut list = vec![
            mk("SmallWatch", "W1", 1.059, 250.0),
            mk("WhaleWatch", "W2", 1.085, 250_000.0),
            mk("CritPos", "W3", 1.012, 50_000.0),
        ];
        sort_positions_by_debt_at_risk(&mut list);
        // Critical (<1.05) ranks first, then WhaleWatch ($250K) ranks ahead of SmallWatch ($250) inside Watch (<1.15)
        assert_eq!(list[0].pubkey, "CritPos");
        assert_eq!(list[1].pubkey, "WhaleWatch");
        assert_eq!(list[2].pubkey, "SmallWatch");

        let hist = build_hf_histogram(&list, 100.0);
        assert_eq!(hist.len(), 7);
        assert_eq!(hist[1].count, 1); // 1.00 - 1.05
        assert_eq!(hist[2].count, 2); // 1.05 - 1.10

        let summary = summarize_market(3, 0, &list, 100.0, 0, 0, 0);
        assert!((summary.top10_debt_share_pct - 100.0).abs() < 1e-6);
    }

    #[test]
    fn test_stablecoin_depeg_stress_scenario() {
        let pos = PositionRisk {
            pubkey: "StableLoop111".to_string(),
            owner: "Owner111".to_string(),
            elevation_group: 1,
            deposited_usd: 100_000.0,
            debt_usd: 94_000.0,
            adj_debt_usd: 94_000.0,
            unhealthy_borrow_usd: 96_000.0, // LT = 96%, HF = 1.0213
            volatile_collateral_usd: 0.0,
            stable_collateral_usd: 100_000.0,
            volatile_unhealthy_usd: 0.0,
            stable_unhealthy_usd: 96_000.0,
            volatile_debt_usd: 0.0,
            stable_debt_usd: 94_000.0,
            volatile_adj_debt_usd: 0.0,
            stable_adj_debt_usd: 94_000.0,
            health_factor: 96_000.0 / 94_000.0,
            ltv_pct: 94.0,
            bad_debt_usd: 0.0,
            unknown_reserve_refs: 0,
            status: "CRITICAL".to_string(),
        };

        // Volatile-only -30% shock does NOT liquidate a pure stablecoin-backed position
        let no_depeg = run_stress_test_with_depeg(std::slice::from_ref(&pos), 100.0, 30.0, 0.0);
        assert_eq!(no_depeg.positions_at_risk, 0);

        // A 5% stablecoin collateral depeg drops unhealthy borrow limit to $91.2K (< $94K debt)
        let with_depeg = run_stress_test_with_depeg(&[pos], 100.0, 0.0, 5.0);
        assert_eq!(with_depeg.positions_at_risk, 1);
        assert_eq!(with_depeg.newly_at_risk, 1);
        assert!((with_depeg.debt_at_risk_usd - 94_000.0).abs() < 1e-6);
        assert!((with_depeg.projected_bad_debt_usd - 0.0).abs() < 1e-6); // $95K coll > $94K debt
    }

    #[test]
    fn test_ci_risk_gates_trigger_on_breach() {
        let mut report = RiskReport {
            schema_version: "1.2.0",
            timestamp_utc: "2026-12-24 00:00:00 UTC".to_string(),
            timestamp_unix: 1_798_070_400,
            slot: 1,
            slot_end: 2,
            protocol: "Kamino Lending v2",
            market_name: "JLP Market".to_string(),
            market_address: "DxXdAyU3kCjnyggvHmY5nAwg5cRbbmdyX3npfDMjjMek".to_string(),
            min_debt_usd: 100.0,
            reserves: vec![
                ReserveMetrics {
                    pubkey: "TinyDustRes".to_string(),
                    mint: "MintDust".to_string(),
                    symbol: "USD1".to_string(),
                    oracle_price_usd: 1.0,
                    price_last_updated_ts: 1_798_070_400,
                    price_age_secs: 0,
                    price_stale: false,
                    available_tokens: 0.0,
                    borrowed_tokens: 2_300.0,
                    available_usd: 0.0,
                    borrowed_usd: 2_300.0, // Below $50K materiality floor -> should NOT trigger util gate
                    utilization_pct: 100.0,
                    ctoken_exchange_rate: 1.0,
                    cumulative_borrow_rate: 1.0,
                    decimals: 6,
                    ltv_pct: 0,
                    liquidation_threshold_pct: 0,
                    borrow_factor_pct: 100,
                    is_stable: true,
                    risk_flag: "OK".to_string(),
                },
                ReserveMetrics {
                    pubkey: "LargeRes".to_string(),
                    mint: "MintLarge".to_string(),
                    symbol: "PYUSD".to_string(),
                    oracle_price_usd: 1.0,
                    price_last_updated_ts: 1_798_070_400,
                    price_age_secs: 0,
                    price_stale: false,
                    available_tokens: 20_000.0,
                    borrowed_tokens: 1_050_000.0,
                    available_usd: 20_000.0,
                    borrowed_usd: 1_050_000.0,
                    utilization_pct: 98.1,
                    ctoken_exchange_rate: 1.0,
                    cumulative_borrow_rate: 1.0,
                    decimals: 6,
                    ltv_pct: 0,
                    liquidation_threshold_pct: 0,
                    borrow_factor_pct: 100,
                    is_stable: true,
                    risk_flag: "CRITICAL_UTIL".to_string(),
                },
            ],
            summary: summarize_market(1, 0, &[], 100.0, 0, 0, 0),
            hf_histogram: vec![],
            top_risky_positions: vec![],
            stress_test: run_stress_test(&[], 100.0, 10.0),
            stress_ladder: vec![],
            depeg_pct: 0.0,
            exclude_emode: false,
            excluded_emode_positions: 0,
        };

        // Clean summary + util threshold 99% -> 0 breaches (tiny $2.3K dust reserve ignored)
        assert!(evaluate_ci_gates(&report, true, true, Some(99.0)).is_empty());

        // Util threshold 95% -> triggers only for PYUSD ($1.05M borrowed)
        let util_breaches = evaluate_ci_gates(&report, true, true, Some(95.0));
        assert_eq!(util_breaches.len(), 1);
        assert!(util_breaches[0].contains("PYUSD"));

        // Bad debt & liquidatable triggers
        report.summary.bad_debt_usd = 12_500.0;
        report.summary.bad_debt_count = 1;
        report.summary.liquidatable_count = 2;
        report.summary.liquidatable_debt_usd = 85_000.0;
        let all_breaches = evaluate_ci_gates(&report, true, true, Some(95.0));
        assert_eq!(all_breaches.len(), 3);
    }

    #[test]
    fn test_exclude_emode_positions_filters_loops_and_preserves_diagnostics() {
        let mk = |pk: &str, egroup: u8, debt: f64, unknown_refs: usize| PositionRisk {
            pubkey: pk.to_string(),
            owner: format!("Owner_{pk}"),
            elevation_group: egroup,
            deposited_usd: debt * 1.1,
            debt_usd: debt,
            adj_debt_usd: debt,
            unhealthy_borrow_usd: debt * 1.03,
            volatile_collateral_usd: debt * 1.1,
            stable_collateral_usd: 0.0,
            volatile_unhealthy_usd: debt * 1.03,
            stable_unhealthy_usd: 0.0,
            volatile_debt_usd: 0.0,
            stable_debt_usd: debt,
            volatile_adj_debt_usd: 0.0,
            stable_adj_debt_usd: debt,
            health_factor: 1.03,
            ltv_pct: 90.9,
            bad_debt_usd: 0.0,
            unknown_reserve_refs: unknown_refs,
            status: "CRITICAL".to_string(),
        };

        let sample = vec![
            mk("BasePos", 0, 50_000.0, 0),
            mk("EmodeWhale", 1, 250_000.0, 0),
            mk("EmodeDust", 2, 25.0, 0), // below $100 min_debt -> dropped, not counted as active excluded
            mk("EmodeBroken", 1, 10_000.0, 1), // unknown_reserve_refs > 0 -> preserved for scan diagnostics
        ];

        // Flag off: untouched, 0 excluded
        let mut off = sample.clone();
        assert_eq!(exclude_emode_positions(&mut off, 100.0, false), 0);
        assert_eq!(off.len(), 4);

        // Flag on: active eMode excluded (count = 1), BasePos + EmodeBroken preserved
        let mut on = sample;
        let excluded = exclude_emode_positions(&mut on, 100.0, true);
        assert_eq!(excluded, 1);
        assert_eq!(on.len(), 2);
        assert!(on.iter().any(|p| p.pubkey == "BasePos"));
        assert!(on.iter().any(|p| p.pubkey == "EmodeBroken"));

        let summary = summarize_market(4, 0, &on, 100.0, 0, 0, 0);
        assert_eq!(summary.active_borrowers, 1);
        assert_eq!(summary.unknown_reserve_refs, 1);
        assert!((summary.total_borrowed_usd - 50_000.0).abs() < 1e-6);
    }
}

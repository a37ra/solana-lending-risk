use serde::Serialize;

use crate::kamino::PositionRisk;

/// High-level market risk summary across all evaluated obligations, including data integrity diagnostics.
#[derive(Debug, Clone, Serialize)]
pub struct MarketSummary {
    pub total_obligations: usize,
    pub active_borrowers: usize,
    pub dust_borrowers: usize,
    pub total_collateral_usd: f64,
    pub total_borrowed_usd: f64,
    pub bad_debt_count: usize,
    pub bad_debt_usd: f64,
    pub liquidatable_count: usize,
    pub liquidatable_debt_usd: f64,
    pub critical_count: usize,
    pub critical_debt_usd: f64,
    pub watch_count: usize,
    pub watch_debt_usd: f64,
    pub reserve_decode_errors: usize,
    pub obligation_decode_errors: usize,
    pub unknown_reserve_refs: usize,
    pub stale_reserve_prices: usize,
}

/// Output of a collateral price drawdown stress-test scenario.
#[derive(Debug, Clone, Serialize)]
pub struct StressTestResult {
    pub collateral_drop_pct: f64,
    pub positions_at_risk: usize,
    pub newly_at_risk: usize,
    pub debt_at_risk_usd: f64,
    pub share_of_market_debt_pct: f64,
    pub projected_bad_debt_usd: f64,
}

/// Aggregate market-wide risk metrics across all evaluated positions.
pub fn summarize_market(
    total_obligations: usize,
    prefilter_dust_borrowers: usize,
    positions: &[PositionRisk],
    min_debt_usd: f64,
    reserve_decode_errors: usize,
    obligation_decode_errors: usize,
    stale_reserve_prices: usize,
) -> MarketSummary {
    let mut active_borrowers = 0usize;
    let mut dust_borrowers = prefilter_dust_borrowers;
    let mut total_collateral_usd = 0.0;
    let mut total_borrowed_usd = 0.0;
    let mut bad_debt_count = 0usize;
    let mut bad_debt_usd = 0.0;
    let mut liquidatable_count = 0usize;
    let mut liquidatable_debt_usd = 0.0;
    let mut critical_count = 0usize;
    let mut critical_debt_usd = 0.0;
    let mut watch_count = 0usize;
    let mut watch_debt_usd = 0.0;
    let mut unknown_reserve_refs = 0usize;

    for p in positions {
        unknown_reserve_refs += p.unknown_reserve_refs;
        if p.unknown_reserve_refs > 0 {
            continue;
        }
        if p.debt_usd < min_debt_usd {
            if p.debt_usd > 0.0 {
                dust_borrowers += 1;
            }
            continue;
        }
        active_borrowers += 1;
        total_collateral_usd += p.deposited_usd;
        total_borrowed_usd += p.debt_usd;

        if p.bad_debt_usd > 0.0 {
            bad_debt_count += 1;
            bad_debt_usd += p.bad_debt_usd;
        }

        if p.health_factor < 1.0 {
            liquidatable_count += 1;
            liquidatable_debt_usd += p.debt_usd;
        } else if p.health_factor < 1.05 {
            critical_count += 1;
            critical_debt_usd += p.debt_usd;
        } else if p.health_factor < 1.15 {
            watch_count += 1;
            watch_debt_usd += p.debt_usd;
        }
    }

    MarketSummary {
        total_obligations,
        active_borrowers,
        dust_borrowers,
        total_collateral_usd,
        total_borrowed_usd,
        bad_debt_count,
        bad_debt_usd,
        liquidatable_count,
        liquidatable_debt_usd,
        critical_count,
        critical_debt_usd,
        watch_count,
        watch_debt_usd,
        reserve_decode_errors,
        obligation_decode_errors,
        unknown_reserve_refs,
        stale_reserve_prices,
    }
}

/// Simulate a correlated non-stablecoin market drawdown of `drop_pct` (0..99) across all positions.
///
/// Under a market shock `d = drop_pct / 100` (`factor = 1 - d`):
/// - Non-stablecoin collateral AND non-stablecoin debt both scale by `factor`, so correlated pairs
///   (such as `JitoSOL / SOL` or `ETH / ETH`) stay naturally hedged instead of triggering false liquidations.
/// - Stablecoin collateral AND stablecoin debt remain pegged at `1.0`, so `USDC / USDT` stays neutral.
/// - Exact projected bad debt = `max(0, stressed_raw_debt - stressed_collateral)`.
pub fn run_stress_test(
    positions: &[PositionRisk],
    min_debt_usd: f64,
    drop_pct: f64,
) -> StressTestResult {
    let clamped_drop = drop_pct.clamp(0.0, 99.0);
    let factor = 1.0 - (clamped_drop / 100.0);

    let mut total_active_debt = 0.0;
    let mut positions_at_risk = 0usize;
    let mut newly_at_risk = 0usize;
    let mut debt_at_risk_usd = 0.0;
    let mut projected_bad_debt_usd = 0.0;

    for p in positions {
        if p.debt_usd < min_debt_usd {
            continue;
        }
        total_active_debt += p.debt_usd;

        let stressed_unh = p.stable_unhealthy_usd + p.volatile_unhealthy_usd * factor;
        let stressed_adj_debt = p.stable_adj_debt_usd + p.volatile_adj_debt_usd * factor;
        let stressed_hf = if stressed_adj_debt > 0.0 {
            stressed_unh / stressed_adj_debt
        } else {
            999.0
        };

        if stressed_hf < 1.0 {
            positions_at_risk += 1;
            if p.health_factor >= 1.0 {
                newly_at_risk += 1;
            }
            let stressed_raw_debt = p.stable_debt_usd + p.volatile_debt_usd * factor;
            let stressed_coll = p.stable_collateral_usd + p.volatile_collateral_usd * factor;
            debt_at_risk_usd += stressed_raw_debt;

            if stressed_coll < stressed_raw_debt {
                projected_bad_debt_usd += stressed_raw_debt - stressed_coll;
            }
        }
    }

    let share_of_market_debt_pct = if total_active_debt > 0.0 {
        (debt_at_risk_usd / total_active_debt) * 100.0
    } else {
        0.0
    };

    StressTestResult {
        collateral_drop_pct: clamped_drop,
        positions_at_risk,
        newly_at_risk,
        debt_at_risk_usd,
        share_of_market_debt_pct,
        projected_bad_debt_usd,
    }
}

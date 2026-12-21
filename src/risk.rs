use serde::Serialize;

use crate::kamino::PositionRisk;

/// High-level live market risk summary across all mark-to-market evaluated obligations.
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

/// Aggregate market-wide risk metrics across all live mark-to-market positions.
pub fn summarize_market(
    total_obligations: usize,
    dust_borrowers: usize,
    positions: &[PositionRisk],
    min_debt_usd: f64,
) -> MarketSummary {
    let mut active_borrowers = 0usize;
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

    for p in positions {
        if p.debt_usd < min_debt_usd {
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
    }
}

/// Simulate a uniform collateral price drawdown of `drop_pct` (0..99) across all live positions.
///
/// Under a collateral shock `d = drop_pct / 100`:
/// - `stressed_collateral = deposited_usd * (1 - d)`
/// - `stressed_hf = health_factor * (1 - d)`
/// - Exact projected bad debt = `max(0, debt_usd - stressed_collateral)`.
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

        let stressed_hf = p.health_factor * factor;
        if stressed_hf < 1.0 {
            positions_at_risk += 1;
            if p.health_factor >= 1.0 {
                newly_at_risk += 1;
            }
            debt_at_risk_usd += p.debt_usd;

            let stressed_collateral_usd = p.deposited_usd * factor;
            if stressed_collateral_usd < p.debt_usd {
                projected_bad_debt_usd += p.debt_usd - stressed_collateral_usd;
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

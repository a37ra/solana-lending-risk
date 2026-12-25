use serde::Serialize;
use std::collections::HashMap;

use crate::kamino::PositionRisk;

/// High-level market risk summary across all evaluated obligations, including concentration and integrity diagnostics.
#[derive(Debug, Clone, Serialize)]
pub struct MarketSummary {
    pub total_obligations: usize,
    pub active_borrowers: usize,
    pub dust_borrowers: usize,
    pub total_collateral_usd: f64,
    pub total_borrowed_usd: f64,
    pub top10_debt_usd: f64,
    pub top10_debt_share_pct: f64,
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

/// Debt distribution bucket by Health Factor band.
#[derive(Debug, Clone, Serialize)]
pub struct HfBucket {
    pub label: &'static str,
    pub count: usize,
    pub debt_usd: f64,
    pub share_pct: f64,
    pub tone: &'static str,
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
    let mut owner_debt: HashMap<&str, f64> = HashMap::new();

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
        *owner_debt.entry(p.owner.as_str()).or_insert(0.0) += p.debt_usd;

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

    let mut owner_totals: Vec<f64> = owner_debt.into_values().collect();
    owner_totals.sort_by(|a, b| b.partial_cmp(a).unwrap_or(std::cmp::Ordering::Equal));
    let top10_debt_usd: f64 = owner_totals.into_iter().take(10).sum();
    let top10_debt_share_pct = if total_borrowed_usd > 0.0 {
        (top10_debt_usd / total_borrowed_usd) * 100.0
    } else {
        0.0
    };

    MarketSummary {
        total_obligations,
        active_borrowers,
        dust_borrowers,
        total_collateral_usd,
        total_borrowed_usd,
        top10_debt_usd,
        top10_debt_share_pct,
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

/// Build a 7-band Health Factor debt distribution histogram across active obligations.
pub fn build_hf_histogram(positions: &[PositionRisk], min_debt_usd: f64) -> Vec<HfBucket> {
    let specs: [(&'static str, f64, f64, &'static str); 7] = [
        ("< 1.00", f64::NEG_INFINITY, 1.00, "danger"),
        ("1.00 - 1.05", 1.00, 1.05, "danger"),
        ("1.05 - 1.10", 1.05, 1.10, "warn"),
        ("1.10 - 1.15", 1.10, 1.15, "warn"),
        ("1.15 - 1.25", 1.15, 1.25, "neutral"),
        ("1.25 - 1.50", 1.25, 1.50, "neutral"),
        ("1.50+", 1.50, f64::INFINITY, "neutral"),
    ];

    let mut counts = [0usize; 7];
    let mut debts = [0.0f64; 7];
    let mut total_debt = 0.0f64;

    for p in positions {
        if p.unknown_reserve_refs > 0 || p.debt_usd < min_debt_usd {
            continue;
        }
        total_debt += p.debt_usd;
        for (i, &(_, lo, hi, _)) in specs.iter().enumerate() {
            if p.health_factor >= lo && p.health_factor < hi {
                counts[i] += 1;
                debts[i] += p.debt_usd;
                break;
            }
        }
    }

    specs
        .iter()
        .enumerate()
        .map(|(i, &(label, _, _, tone))| HfBucket {
            label,
            count: counts[i],
            debt_usd: debts[i],
            share_pct: if total_debt > 0.0 {
                (debts[i] / total_debt) * 100.0
            } else {
                0.0
            },
            tone,
        })
        .collect()
}

/// Sort active positions by severity tier (`<1.00` -> `1.00-1.05` -> `1.05-1.15` -> `>=1.15`),
/// prioritizing USD debt exposure inside at-risk tiers (`HF < 1.15`) so major whale cliffs
/// surface ahead of micro-accounts clustered near the maximum LTV boundary.
pub fn sort_positions_by_debt_at_risk(positions: &mut [PositionRisk]) {
    fn tier(hf: f64) -> u8 {
        if hf < 1.00 {
            0
        } else if hf < 1.05 {
            1
        } else if hf < 1.15 {
            2
        } else {
            3
        }
    }

    positions.sort_by(|a, b| {
        let ta = tier(a.health_factor);
        let tb = tier(b.health_factor);
        if ta != tb {
            return ta.cmp(&tb);
        }
        if ta < 3 {
            // Within an at-risk tier (HF < 1.15), rank largest USD debt exposure first
            b.debt_usd
                .partial_cmp(&a.debt_usd)
                .unwrap_or(std::cmp::Ordering::Equal)
        } else {
            a.health_factor
                .partial_cmp(&b.health_factor)
                .unwrap_or(std::cmp::Ordering::Equal)
        }
    });
}

/// Simulate a correlated non-stablecoin market drawdown of `drop_pct` (0..99) across all positions,
/// keeping stablecoins pegged at $1.00.
pub fn run_stress_test(
    positions: &[PositionRisk],
    min_debt_usd: f64,
    drop_pct: f64,
) -> StressTestResult {
    run_stress_test_with_depeg(positions, min_debt_usd, drop_pct, 0.0)
}

pub fn exclude_emode_positions(
    positions: &mut Vec<PositionRisk>,
    min_debt_usd: f64,
    exclude_emode: bool,
) -> usize {
    if !exclude_emode {
        return 0;
    }

    let excluded = positions
        .iter()
        .filter(|p| {
            p.elevation_group > 0 && p.unknown_reserve_refs == 0 && p.debt_usd >= min_debt_usd
        })
        .count();
    positions.retain(|p| p.elevation_group == 0 || p.unknown_reserve_refs > 0);
    excluded
}

/// Simulate a correlated non-stablecoin drawdown (`drop_pct`, 0..99) combined with an optional
/// stablecoin collateral depeg (`depeg_pct`, 0..99) where stablecoin collateral loses `depeg_pct`%
/// relative to par while debt obligations remain owed at par.
pub fn run_stress_test_with_depeg(
    positions: &[PositionRisk],
    min_debt_usd: f64,
    drop_pct: f64,
    depeg_pct: f64,
) -> StressTestResult {
    let clamped_drop = drop_pct.clamp(0.0, 99.0);
    let clamped_depeg = depeg_pct.clamp(0.0, 99.0);
    let factor = 1.0 - (clamped_drop / 100.0);
    let stable_coll_factor = 1.0 - (clamped_depeg / 100.0);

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

        let stressed_unh =
            p.stable_unhealthy_usd * stable_coll_factor + p.volatile_unhealthy_usd * factor;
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
            let stressed_coll =
                p.stable_collateral_usd * stable_coll_factor + p.volatile_collateral_usd * factor;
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

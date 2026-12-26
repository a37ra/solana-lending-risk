//! Open-source Rust library for Solana lending risk telemetry, bad-debt detection,
//! and correlated drawdown stress-testing.

pub mod export;
pub mod kamino;
pub mod risk;
pub mod rpc;

use serde::Serialize;

use crate::kamino::{PositionRisk, ReserveMetrics};
use crate::risk::{HfBucket, MarketSummary, StressTestResult};

/// Full versioned risk snapshot produced by `solana-lending-risk`.
#[derive(Debug, Clone, Serialize)]
pub struct RiskReport {
    pub schema_version: &'static str,
    pub timestamp_utc: String,
    pub timestamp_unix: u64,
    pub slot: u64,
    pub slot_end: u64,
    pub protocol: &'static str,
    pub market_name: String,
    pub market_address: String,
    pub min_debt_usd: f64,
    pub reserves: Vec<ReserveMetrics>,
    pub summary: MarketSummary,
    pub hf_histogram: Vec<HfBucket>,
    pub top_risky_positions: Vec<PositionRisk>,
    pub stress_test: StressTestResult,
    pub stress_ladder: Vec<StressTestResult>,
    pub depeg_pct: f64,
    pub exclude_emode: bool,
    pub excluded_emode_positions: usize,
}

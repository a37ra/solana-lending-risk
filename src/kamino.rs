use anyhow::{bail, Context, Result};
use base64::Engine;
use serde::Serialize;
use std::collections::HashMap;

/// Kamino Lending v2 mainnet program ID.
pub const KLEND_PROGRAM_ID: &str = "KLend2g3cP87fffoy8q1mQqGKjrxjC8boSyAYavgmjD";

/// Anchor 8-byte account discriminator for `Reserve` (base58).
pub const RESERVE_DISCRIMINATOR_B58: &str = "8MMas8GHex6";

/// Anchor 8-byte account discriminator for `Obligation` (base58).
pub const OBLIGATION_DISCRIMINATOR_B58: &str = "VEdzkJnDweW";

/// Known Kamino Lending mainnet markets.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum KaminoMarket {
    Jlp,
    Altcoin,
    Main,
}

impl KaminoMarket {
    pub fn from_str_name(s: &str) -> Result<Self> {
        match s.trim().to_ascii_lowercase().as_str() {
            "jlp" => Ok(Self::Jlp),
            "altcoin" => Ok(Self::Altcoin),
            "main" => Ok(Self::Main),
            other => bail!(
                "Unknown market '{}'. Supported markets: jlp, altcoin, main",
                other
            ),
        }
    }

    pub fn name(&self) -> &'static str {
        match self {
            Self::Jlp => "Kamino JLP Market",
            Self::Altcoin => "Kamino Altcoin Market",
            Self::Main => "Kamino Main Market",
        }
    }

    pub fn address(&self) -> &'static str {
        match self {
            Self::Jlp => "DxXdAyU3kCjnyggvHmY5nAwg5cRbbmdyX3npfDMjjMek",
            Self::Altcoin => "ByYiZxp8QrdN9qbdtaAiePN8AAr3qvTPppNJDpf5DVJ5",
            Self::Main => "7u3HeHxYDLhnCoErrtycNokbQYbWGzLs6JSDqGAv5PfF",
        }
    }
}

/// Convert a Kamino U68F60 (Q68.60) scaled fraction (`u128` divided by `2^60`) into `f64`.
#[inline]
pub fn sf_to_f64(raw: u128) -> f64 {
    const SCALE: f64 = 1_152_921_504_606_846_976.0; // 2^60
    (raw as f64) / SCALE
}

fn read_u64_le(buf: &[u8], offset: usize) -> Result<u64> {
    let slice = buf
        .get(offset..offset + 8)
        .with_context(|| format!("buffer too short for u64 at offset {offset}"))?;
    Ok(u64::from_le_bytes(slice.try_into().unwrap()))
}

fn read_u128_le(buf: &[u8], offset: usize) -> Result<u128> {
    let slice = buf
        .get(offset..offset + 16)
        .with_context(|| format!("buffer too short for u128 at offset {offset}"))?;
    Ok(u128::from_le_bytes(slice.try_into().unwrap()))
}

/// Decoded on-chain state of a Kamino Lending `Reserve` account.
#[derive(Debug, Clone, Serialize)]
pub struct ReserveMetrics {
    pub pubkey: String,
    pub mint: String,
    pub symbol: String,
    pub decimals: u8,
    pub oracle_price_usd: f64,
    pub price_last_updated_ts: u64,
    pub price_age_secs: u64,
    pub price_stale: bool,
    pub available_tokens: f64,
    pub borrowed_tokens: f64,
    pub available_usd: f64,
    pub borrowed_usd: f64,
    pub utilization_pct: f64,
    pub ltv_pct: u8,
    pub liquidation_threshold_pct: u8,
    pub borrow_factor_pct: u64,
    pub ctoken_exchange_rate: f64,
    pub cumulative_borrow_rate: f64,
    pub is_stable: bool,
    pub risk_flag: String,
}

/// Threshold in seconds after which a Reserve-cached price is flagged as `STALE_RESERVE_PRICE`.
pub const STALE_PRICE_THRESHOLD_SECS: u64 = 300;

/// Exact Solana mainnet SPL mint whitelist treated as `$1.00`-pegged in the non-stablecoin
/// correlated stress-test (stablecoin depeg scenarios are not modeled in v0.1.0).
pub const STABLE_MINTS: &[&str] = &[
    "EPjFWdd5AufqSSqeM2qN1xzybapC8G4wEGGkZwyTDt1v", // USDC
    "Es9vMFrzaCERmJfrF4H2FYD4KCoNkY11McCe8BenwNYB", // USDT
    "2b1kV6DkPAnxd5ixfnxCpjxmKwqjjaYmCZfHsFu24GXo", // PYUSD
    "2u1tszSeqZ3qBWF3uNGPFc8TzMk2tdiwknnRMWGWjGWH", // USDG
    "USD1ttGY1N17NEEHLmELoaybftRBUSErhqYiQzvEmuB",  // USD1
    "USDSwr9ApdHk5bvJKMjzff41FfuX8bSxdKcR81vTwcA",  // USDS
    "9zNQRsGLjNKwCUU5Gq5LR8beUCPzQMVMqKAi3SSZh54u", // FDUSD
    "HzwqbKZw8HxMN6bF2yFZNrht3c2iXXzpKcFu7uBEDKtr", // EURC
    "DEkqHyPN7GMRJ5cArtQFAWefqbZb33Hyf6s5iCwjEonT", // USDe
    "Eh6XEPhSwoLv5wFApukmnaVSHQ6sAnoD9BmgmwQoN2sN", // sUSDe
    "7kbnvuGBxxj8AG9qp8Scn56muWGaRaFqxg1FsRp3PaFT", // UXD
    "USDH1SM1ojwWUga67PGrgFWUHibbjqMvuMaDkRJTgkX",  // USDH
    "CASHx9KJUStyftLFWGvEVf59SGeG9sh5FfcnZMVPCASH", // CASH
];

/// Returns `true` if the SPL mint is in `STABLE_MINTS`.
pub fn is_stable_mint(mint: &str) -> bool {
    STABLE_MINTS.contains(&mint)
}

/// Secondary symbol fallback for stablecoins not yet in `is_stable_mint`.
pub fn is_stable_symbol(sym: &str) -> bool {
    let s = sym.trim().to_ascii_uppercase();
    matches!(
        s.as_str(),
        "USDC"
            | "USDT"
            | "PYUSD"
            | "USDG"
            | "USDS"
            | "USD1"
            | "FDUSD"
            | "CASH"
            | "UXD"
            | "USDH"
            | "DAI"
            | "EURC"
            | "USDE"
            | "SUSDE"
            | "JUPUSD"
            | "USDC.E"
    ) || s.starts_with("USDC ")
}

/// Minimum byte length of a Kamino `LendingMarket` account covering all 32 `ElevationGroup` slots.
/// `elevation_groups: [ElevationGroup; 32]` starts at byte offset 200 with 72-byte stride.
pub const MIN_LENDING_MARKET_LEN: usize = 200 + 32 * 72;

/// Decode `ElevationGroup` (eMode) liquidation threshold overrides (`group_id -> liquidation_threshold_pct`)
/// directly from a Kamino `LendingMarket` account.
pub fn decode_lending_market_elevation_groups(data: &[u8]) -> Result<HashMap<u8, u8>> {
    if data.len() < MIN_LENDING_MARKET_LEN {
        bail!(
            "LendingMarket account too short: {} bytes (need >= {})",
            data.len(),
            MIN_LENDING_MARKET_LEN
        );
    }
    let mut map = HashMap::new();
    for i in 0..32 {
        let off = 200 + i * 72;
        let id = data[off + 2];
        let lt_pct = data[off + 4];
        if id > 0 && (50..=99).contains(&lt_pct) {
            map.insert(id, lt_pct);
        }
    }
    Ok(map)
}

/// Minimum byte length required to decode all `Reserve` fields we inspect.
pub const MIN_RESERVE_LEN: usize = 5064;

/// Decode a Kamino Lending `Reserve` account from raw on-chain bytes.
/// `now_unix_ts` is used to compute Reserve-cached oracle price age and staleness.
pub fn decode_reserve(pubkey: &str, data: &[u8], now_unix_ts: u64) -> Result<ReserveMetrics> {
    if data.len() < MIN_RESERVE_LEN {
        bail!(
            "Reserve account {} too short: {} bytes (need >= {})",
            pubkey,
            data.len(),
            MIN_RESERVE_LEN
        );
    }

    let mint = bs58::encode(&data[128..160]).into_string();
    let available_raw = read_u64_le(data, 224)?;
    let borrowed_sf = read_u128_le(data, 232)?;
    let price_sf = read_u128_le(data, 248)?;
    let price_last_updated_ts = read_u64_le(data, 264)?;
    let price_age_secs = if price_last_updated_ts > 0 {
        now_unix_ts.saturating_sub(price_last_updated_ts)
    } else {
        0
    };
    let decimals_u64 = read_u64_le(data, 272)?;
    if decimals_u64 > 18 {
        bail!(
            "Reserve {} has invalid mint_decimals={} (>18); refusing silent fallback",
            pubkey,
            decimals_u64
        );
    }
    let decimals = decimals_u64 as u8;

    let cum_borrow_rate_raw = read_u128_le(data, 296)?;
    let cumulative_borrow_rate = sf_to_f64(cum_borrow_rate_raw);
    if cumulative_borrow_rate < 1.0 {
        bail!(
            "Reserve {} has invalid cumulative_borrow_rate={:.6} (<1.0); refusing silent fallback",
            pubkey,
            cumulative_borrow_rate
        );
    }

    // Exact klend ReserveLiquidity::total_supply() subtracts protocol & referrer fees:
    // offsets 328 (accumulated_protocol_fees_sf), 344 (accumulated_referrer_fees_sf), 360 (pending_referrer_fees_sf)
    let proto_fees = sf_to_f64(read_u128_le(data, 328)?);
    let ref_fees = sf_to_f64(read_u128_le(data, 344)?);
    let pending_ref_fees = sf_to_f64(read_u128_le(data, 360)?);

    let ctoken_supply_raw = read_u64_le(data, 2592)?;
    let total_liq_raw = ((available_raw as f64) + sf_to_f64(borrowed_sf)
        - proto_fees
        - ref_fees
        - pending_ref_fees)
        .max(0.0);
    let ctoken_exchange_rate = if ctoken_supply_raw > 0 && total_liq_raw > 0.0 {
        total_liq_raw / (ctoken_supply_raw as f64)
    } else {
        1.0
    };

    let ltv_pct = data[4872];
    let liquidation_threshold_pct = data[4873];
    let borrow_factor_pct = read_u64_le(data, 5008)?;
    if borrow_factor_pct < 100 {
        bail!(
            "Reserve {} has invalid borrow_factor_pct={} (<100); refusing silent fallback",
            pubkey,
            borrow_factor_pct
        );
    }

    let name_bytes = &data[5032..5064];
    let end = name_bytes
        .iter()
        .position(|&b| b == 0)
        .unwrap_or(name_bytes.len());
    let symbol = String::from_utf8_lossy(&name_bytes[..end])
        .trim()
        .to_string();
    let symbol = if symbol.is_empty() {
        "UNKNOWN".to_string()
    } else {
        symbol
    };

    let scale = 10f64.powi(decimals as i32);
    let available_tokens = (available_raw as f64) / scale;
    let borrowed_tokens = sf_to_f64(borrowed_sf) / scale;
    let oracle_price_usd = sf_to_f64(price_sf);

    let available_usd = available_tokens * oracle_price_usd;
    let borrowed_usd = borrowed_tokens * oracle_price_usd;
    let total_supply_tokens = available_tokens + borrowed_tokens;
    let utilization_pct = if total_supply_tokens > 0.0 {
        (borrowed_tokens / total_supply_tokens) * 100.0
    } else {
        0.0
    };

    let price_stale = price_last_updated_ts > 0
        && price_age_secs > STALE_PRICE_THRESHOLD_SECS
        && (borrowed_usd > 100.0 || available_usd > 1_000.0);

    // Suppress noisy red ILLIQUID / CRITICAL_UTIL alerts on tiny dust reserves (<$50K borrowed, e.g. USD1 $2.3K),
    // while prioritizing genuine liquidity exhaustion (>=$50K borrowed & >=95% util, e.g. PYUSD $1.09M at 99.9%) over cache age.
    let risk_flag = if borrowed_usd >= 50_000.0 && available_usd <= 500.0 {
        "ILLIQUID".to_string()
    } else if borrowed_usd >= 50_000.0 && utilization_pct >= 95.0 {
        "CRITICAL_UTIL".to_string()
    } else if price_stale {
        "STALE_RESERVE_PRICE".to_string()
    } else if borrowed_usd >= 10_000.0 && utilization_pct >= 88.0 {
        "HIGH_UTIL".to_string()
    } else if borrowed_usd <= 0.0 && available_usd > 0.0 {
        "COLLATERAL_ONLY".to_string()
    } else {
        "OK".to_string()
    };

    let is_stable = is_stable_mint(&mint) || is_stable_symbol(&symbol);

    Ok(ReserveMetrics {
        pubkey: pubkey.to_string(),
        mint,
        symbol,
        decimals,
        oracle_price_usd,
        price_last_updated_ts,
        price_age_secs,
        price_stale,
        available_tokens,
        borrowed_tokens,
        available_usd,
        borrowed_usd,
        utilization_pct,
        ltv_pct,
        liquidation_threshold_pct,
        borrow_factor_pct,
        ctoken_exchange_rate,
        cumulative_borrow_rate,
        is_stable,
        risk_flag,
    })
}

/// Stage-1 filter helper: reads cached debt from the 64-byte slice (`offset 2208..2272`)
/// solely to identify non-empty borrower accounts before full live mark-to-market evaluation.
pub fn decode_slice_cached_debt_usd(slice: &[u8]) -> Result<f64> {
    if slice.len() < 32 {
        bail!(
            "Obligation slice too short: {} bytes (need >= 32)",
            slice.len()
        );
    }
    Ok(sf_to_f64(read_u128_le(slice, 0)?).max(sf_to_f64(read_u128_le(slice, 16)?)))
}

/// Mark-to-market position risk recomputed from raw `Obligation` deposits/borrows
/// and `Reserve` state (fee-adjusted cToken exchange rates, accrued borrow rates,
/// `ElevationGroup` eMode overrides, and `borrow_factor_pct` outside eMode).
#[derive(Debug, Clone, Serialize)]
pub struct PositionRisk {
    pub pubkey: String,
    pub owner: String,
    pub elevation_group: u8,
    pub deposited_usd: f64,
    pub debt_usd: f64,
    pub adj_debt_usd: f64,
    pub unhealthy_borrow_usd: f64,
    pub volatile_collateral_usd: f64,
    pub stable_collateral_usd: f64,
    pub volatile_unhealthy_usd: f64,
    pub stable_unhealthy_usd: f64,
    pub volatile_debt_usd: f64,
    pub stable_debt_usd: f64,
    pub volatile_adj_debt_usd: f64,
    pub stable_adj_debt_usd: f64,
    pub health_factor: f64,
    pub ltv_pct: f64,
    pub bad_debt_usd: f64,
    pub unknown_reserve_refs: usize,
    pub status: String,
}

/// Minimum byte length of a full Kamino `Obligation` account.
pub const MIN_OBLIGATION_LEN: usize = 2288;

/// Classify position risk status from live Health Factor, collateral, and debt.
pub fn classify_risk_status(hf: f64, deposited_usd: f64, debt_usd: f64) -> &'static str {
    if debt_usd > 0.0 && deposited_usd < debt_usd {
        "BAD_DEBT"
    } else if hf < 1.0 {
        "LIQUIDATABLE"
    } else if hf < 1.05 {
        "CRITICAL"
    } else if hf < 1.15 {
        "WATCH"
    } else {
        "HEALTHY"
    }
}

/// Recompute **live mark-to-market** Health Factor, LTV, and Bad Debt directly from raw
/// `Obligation` deposit/borrow slots and live `Reserve` state (never relying on stale cached USD
/// values or borrow-factor-inflated totals).
pub fn evaluate_obligation_live(
    pubkey: &str,
    data: &[u8],
    reserves: &HashMap<String, ReserveMetrics>,
    elevation_lt_overrides: &HashMap<u8, u8>,
) -> Result<PositionRisk> {
    if data.len() < MIN_OBLIGATION_LEN {
        bail!(
            "Full obligation {} too short: {} bytes (need >= {})",
            pubkey,
            data.len(),
            MIN_OBLIGATION_LEN
        );
    }

    let owner = bs58::encode(&data[64..96]).into_string();
    let elevation_group = data[2285];
    let eg_lt_override = if elevation_group > 0 {
        elevation_lt_overrides.get(&elevation_group).copied()
    } else {
        None
    };

    // Decode all 8 ObligationCollateral slots (offset 96, stride 136 bytes)
    let mut volatile_collateral_usd = 0.0;
    let mut stable_collateral_usd = 0.0;
    let mut volatile_unhealthy_usd = 0.0;
    let mut stable_unhealthy_usd = 0.0;
    let mut unknown_reserve_refs = 0usize;
    for i in 0..8 {
        let off = 96 + i * 136;
        let deposited_ctokens = read_u64_le(data, off + 32)?;
        if deposited_ctokens == 0 {
            continue;
        }
        let reserve_pk = bs58::encode(&data[off..off + 32]).into_string();
        if let Some(r) = reserves.get(&reserve_pk) {
            let scale = 10f64.powi(r.decimals as i32);
            let underlying_tokens = (deposited_ctokens as f64) * r.ctoken_exchange_rate / scale;
            let val_usd = underlying_tokens * r.oracle_price_usd;
            let lt_pct = eg_lt_override.unwrap_or(r.liquidation_threshold_pct) as f64;
            let unh_usd = val_usd * (lt_pct / 100.0);
            if r.is_stable {
                stable_collateral_usd += val_usd;
                stable_unhealthy_usd += unh_usd;
            } else {
                volatile_collateral_usd += val_usd;
                volatile_unhealthy_usd += unh_usd;
            }
        } else {
            unknown_reserve_refs += 1;
        }
    }
    let deposited_usd = volatile_collateral_usd + stable_collateral_usd;
    let unhealthy_borrow_usd = volatile_unhealthy_usd + stable_unhealthy_usd;

    // Decode all 5 ObligationLiquidity slots (offset 1208, stride 200 bytes)
    // Per klend: borrow_factor_pct applies to liquidation health outside eMode (elevation_group == 0)
    // and is waived (100%) inside eMode (elevation_group > 0).
    let mut volatile_debt_usd = 0.0;
    let mut stable_debt_usd = 0.0;
    let mut volatile_adj_debt_usd = 0.0;
    let mut stable_adj_debt_usd = 0.0;
    for i in 0..5 {
        let off = 1208 + i * 200;
        let borrowed_amount_sf = read_u128_le(data, off + 88)?;
        if borrowed_amount_sf == 0 {
            continue;
        }
        let reserve_pk = bs58::encode(&data[off..off + 32]).into_string();
        let obl_borrow_rate = sf_to_f64(read_u128_le(data, off + 32)?);
        if let Some(r) = reserves.get(&reserve_pk) {
            let scale = 10f64.powi(r.decimals as i32);
            let rate_ratio = if obl_borrow_rate > 0.0 {
                (r.cumulative_borrow_rate / obl_borrow_rate).max(1.0)
            } else {
                1.0
            };
            let accrued_tokens = (sf_to_f64(borrowed_amount_sf) * rate_ratio) / scale;
            let raw_val_usd = accrued_tokens * r.oracle_price_usd;
            let bf_mult = if elevation_group == 0 {
                (r.borrow_factor_pct.max(100) as f64) / 100.0
            } else {
                1.0
            };
            let adj_val_usd = raw_val_usd * bf_mult;
            if r.is_stable {
                stable_debt_usd += raw_val_usd;
                stable_adj_debt_usd += adj_val_usd;
            } else {
                volatile_debt_usd += raw_val_usd;
                volatile_adj_debt_usd += adj_val_usd;
            }
        } else {
            unknown_reserve_refs += 1;
        }
    }
    let debt_usd = volatile_debt_usd + stable_debt_usd;
    let adj_debt_usd = volatile_adj_debt_usd + stable_adj_debt_usd;

    let health_factor = if adj_debt_usd > 0.0 {
        unhealthy_borrow_usd / adj_debt_usd
    } else {
        999.0
    };
    let ltv_pct = if deposited_usd > 0.0 {
        (debt_usd / deposited_usd) * 100.0
    } else if debt_usd > 0.0 {
        999.9
    } else {
        0.0
    };
    let bad_debt_usd = (debt_usd - deposited_usd).max(0.0);
    let status = if unknown_reserve_refs > 0 {
        "INCOMPLETE".to_string()
    } else {
        classify_risk_status(health_factor, deposited_usd, debt_usd).to_string()
    };

    Ok(PositionRisk {
        pubkey: pubkey.to_string(),
        owner,
        elevation_group,
        deposited_usd,
        debt_usd,
        adj_debt_usd,
        unhealthy_borrow_usd,
        volatile_collateral_usd,
        stable_collateral_usd,
        volatile_unhealthy_usd,
        stable_unhealthy_usd,
        volatile_debt_usd,
        stable_debt_usd,
        volatile_adj_debt_usd,
        stable_adj_debt_usd,
        health_factor,
        ltv_pct,
        bad_debt_usd,
        unknown_reserve_refs,
        status,
    })
}

/// Decode base64 account payload returned by Solana JSON-RPC.
pub fn decode_base64_account(b64: &str) -> Result<Vec<u8>> {
    base64::engine::general_purpose::STANDARD
        .decode(b64)
        .context("failed to base64-decode Solana account payload")
}

/// Shorten a base58 pubkey for clean console tables (`AbCdEf..wXyZ`).
pub fn short_pubkey(pk: &str) -> String {
    if pk.len() <= 12 {
        pk.to_string()
    } else {
        format!("{}..{}", &pk[..6], &pk[pk.len() - 4..])
    }
}

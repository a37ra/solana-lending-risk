use anyhow::{bail, Context, Result};
use serde_json::{json, Value};
use std::collections::HashMap;
use std::time::Duration;

use crate::kamino::{
    decode_base64_account, decode_lending_market_elevation_groups, decode_reserve,
    decode_slice_cached_debt_usd, evaluate_obligation_live, KaminoMarket, PositionRisk,
    ReserveMetrics, KLEND_PROGRAM_ID, OBLIGATION_DISCRIMINATOR_B58, RESERVE_DISCRIMINATOR_B58,
};

pub struct SolanaRpcClient {
    url: String,
    agent: ureq::Agent,
}

impl SolanaRpcClient {
    pub fn new(url: &str) -> Self {
        let agent = ureq::AgentBuilder::new()
            .timeout_connect(Duration::from_secs(10))
            .timeout_read(Duration::from_secs(30))
            .timeout_write(Duration::from_secs(10))
            .build();
        Self {
            url: url.to_string(),
            agent,
        }
    }

    fn call(&self, method: &str, params: Value) -> Result<Value> {
        let body = json!({
            "jsonrpc": "2.0",
            "id": 1,
            "method": method,
            "params": params,
        });

        let mut last_err = None;
        for attempt in 0..3 {
            match self
                .agent
                .post(&self.url)
                .set("Content-Type", "application/json")
                .send_json(body.clone())
            {
                Ok(resp) => {
                    let parsed: Value = resp
                        .into_json()
                        .with_context(|| format!("RPC JSON parse failed for {method}"))?;
                    if let Some(err) = parsed.get("error") {
                        bail!("Solana RPC error in {method}: {err}");
                    }
                    return parsed
                        .get("result")
                        .cloned()
                        .with_context(|| format!("Missing 'result' in RPC response for {method}"));
                }
                Err(ureq::Error::Status(429, _)) if attempt < 2 => {
                    std::thread::sleep(Duration::from_millis(500 * (attempt + 1)));
                    last_err = Some("HTTP 429 rate limited".to_string());
                }
                Err(e) => {
                    last_err = Some(e.to_string());
                    if attempt < 2 {
                        std::thread::sleep(Duration::from_millis(300));
                    }
                }
            }
        }
        bail!(
            "RPC HTTP request failed for {method}: {}",
            last_err.unwrap_or_else(|| "unknown error".to_string())
        )
    }

    pub fn get_slot(&self) -> Result<u64> {
        self.call("getSlot", json!([]))?
            .as_u64()
            .context("getSlot did not return u64")
    }

    pub fn fetch_kamino_elevation_groups(&self, market: KaminoMarket) -> Result<HashMap<u8, u8>> {
        let params = json!([market.address(), { "encoding": "base64" }]);
        let val = self.call("getAccountInfo", params)?;
        let b64 = val["value"]["data"][0].as_str().with_context(|| {
            format!(
                "LendingMarket account {} not found on RPC",
                market.address()
            )
        })?;
        let bytes = decode_base64_account(b64)?;
        decode_lending_market_elevation_groups(&bytes)
    }

    pub fn fetch_kamino_reserves(
        &self,
        market: KaminoMarket,
        now_unix_ts: u64,
    ) -> Result<(Vec<ReserveMetrics>, usize)> {
        let params = json!([
            KLEND_PROGRAM_ID,
            {
                "encoding": "base64",
                "filters": [
                    { "memcmp": { "offset": 0, "bytes": RESERVE_DISCRIMINATOR_B58 } },
                    { "memcmp": { "offset": 32, "bytes": market.address() } }
                ]
            }
        ]);
        let arr = self
            .call("getProgramAccounts", params)?
            .as_array()
            .cloned()
            .context("getProgramAccounts(Reserve) did not return array")?;

        let mut out = Vec::with_capacity(arr.len());
        let mut decode_errors = 0usize;
        for item in arr {
            let pubkey = item["pubkey"].as_str().unwrap_or_default();
            let b64 = item["account"]["data"][0].as_str().unwrap_or_default();
            if pubkey.is_empty() || b64.is_empty() {
                decode_errors += 1;
                continue;
            }
            match decode_base64_account(b64).and_then(|b| decode_reserve(pubkey, &b, now_unix_ts)) {
                Ok(r) => out.push(r),
                Err(_) => decode_errors += 1,
            }
        }
        out.sort_by(|a, b| {
            b.borrowed_usd
                .partial_cmp(&a.borrowed_usd)
                .unwrap_or(std::cmp::Ordering::Equal)
        });
        Ok((out, decode_errors))
    }

    /// Stage-1 fast candidate scan: pulls only the 64-byte slice (`offset 2208..2272`) across all
    /// market obligations to separate active borrowers from empty accounts before full MTM decoding.
    /// Returns `(total_obligations_in_market, active_candidate_pubkeys, dust_candidate_count)`.
    pub fn fetch_kamino_active_pubkeys(
        &self,
        market: KaminoMarket,
        min_debt_usd: f64,
    ) -> Result<(usize, Vec<String>, usize)> {
        let params = json!([
            KLEND_PROGRAM_ID,
            {
                "encoding": "base64",
                "dataSlice": { "offset": 2208, "length": 64 },
                "filters": [
                    { "memcmp": { "offset": 0, "bytes": OBLIGATION_DISCRIMINATOR_B58 } },
                    { "memcmp": { "offset": 32, "bytes": market.address() } }
                ]
            }
        ]);
        let arr = self
            .call("getProgramAccounts", params)?
            .as_array()
            .cloned()
            .context("getProgramAccounts(Obligation slice) did not return array")?;

        let total = arr.len();
        // Use a conservative 0.75x pre-filter threshold so live accrued interest never drops a borderline borrower.
        let prefilter_floor = (min_debt_usd * 0.75).max(1.0);
        let mut active_pks = Vec::new();
        let mut dust_count = 0usize;

        for item in arr {
            let pubkey = item["pubkey"].as_str().unwrap_or_default();
            let b64 = item["account"]["data"][0].as_str().unwrap_or_default();
            if pubkey.is_empty() || b64.is_empty() {
                continue;
            }
            let bytes = decode_base64_account(b64)?;
            if let Ok(cached_debt) = decode_slice_cached_debt_usd(&bytes) {
                if cached_debt >= prefilter_floor {
                    active_pks.push(pubkey.to_string());
                } else if cached_debt > 0.0 {
                    dust_count += 1;
                }
            }
        }
        Ok((total, active_pks, dust_count))
    }

    /// Stage-2 full live mark-to-market evaluation: fetches full `Obligation` accounts in chunks
    /// of 100 via `getMultipleAccounts` and recomputes exact HF, LTV, and Bad Debt.
    /// Returns `(positions, decode_error_count, last_context_slot)`.
    pub fn fetch_kamino_obligations_live(
        &self,
        pubkeys: &[String],
        reserves: &HashMap<String, ReserveMetrics>,
        elevation_lt_overrides: &HashMap<u8, u8>,
    ) -> Result<(Vec<PositionRisk>, usize, u64)> {
        let mut results = Vec::with_capacity(pubkeys.len());
        let mut decode_errors = 0usize;
        let mut last_slot = 0u64;
        for chunk in pubkeys.chunks(100) {
            let params = json!([chunk, { "encoding": "base64" }]);
            let val = self.call("getMultipleAccounts", params)?;
            if let Some(s) = val["context"]["slot"].as_u64() {
                last_slot = last_slot.max(s);
            }
            let accounts = val["value"]
                .as_array()
                .context("getMultipleAccounts missing value array")?;

            for (pk, acc) in chunk.iter().zip(accounts.iter()) {
                if acc.is_null() {
                    continue;
                }
                match acc["data"][0]
                    .as_str()
                    .context("missing base64 data")
                    .and_then(decode_base64_account)
                    .and_then(|b| {
                        evaluate_obligation_live(pk, &b, reserves, elevation_lt_overrides)
                    }) {
                    Ok(pos) => results.push(pos),
                    Err(_) => decode_errors += 1,
                }
            }
        }
        Ok((results, decode_errors, last_slot))
    }
}

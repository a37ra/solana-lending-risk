use std::collections::HashMap;
use std::fs;
use std::path::Path;

use solana_lending_risk::kamino::{decode_reserve, evaluate_obligation_live};

/// Golden integration test using REAL Solana mainnet binary accounts captured at slot 484259686
/// (`Kamino JLP Market`: JLP Reserve, USDC Reserve, and Obligation `1CveXdBWy44PmcHVr2HFgSQ1MqWAbeBqtrwFdXf6r3N`),
/// cross-checked against Kamino's official `refreshedStats` API output saved alongside the fixtures.
#[test]
fn test_golden_mainnet_kamino_binary_matches_official_api() {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures");
    let jlp_bytes = fs::read(dir.join("jlp_reserve.bin")).expect("missing jlp_reserve.bin");
    let usdc_bytes = fs::read(dir.join("usdc_reserve.bin")).expect("missing usdc_reserve.bin");
    let obl_bytes = fs::read(dir.join("jlp_obligation.bin")).expect("missing jlp_obligation.bin");
    let expected: serde_json::Value = serde_json::from_str(
        &fs::read_to_string(dir.join("expected_kamino_api.json"))
            .expect("missing expected_kamino_api.json"),
    )
    .expect("invalid expected_kamino_api.json");

    let jlp_pk = expected["jlp_reserve"].as_str().unwrap();
    let usdc_pk = expected["usdc_reserve"].as_str().unwrap();
    let obl_pk = expected["obligation"].as_str().unwrap();

    // Timestamp around fixture capture (2026-12-21 16:00 UTC)
    let now_ts = 1_797_868_800u64;
    let jlp = decode_reserve(jlp_pk, &jlp_bytes, now_ts).expect("decode real JLP reserve");
    let usdc = decode_reserve(usdc_pk, &usdc_bytes, now_ts).expect("decode real USDC reserve");

    assert_eq!(jlp.symbol, "JLP");
    assert!(!jlp.is_stable);
    assert_eq!(jlp.decimals, 6);
    assert_eq!(jlp.liquidation_threshold_pct, 85);

    assert_eq!(usdc.symbol, "USDC");
    assert!(usdc.is_stable);
    assert_eq!(usdc.decimals, 6);
    assert_eq!(usdc.borrow_factor_pct, 100);

    let mut reserves = HashMap::new();
    reserves.insert(jlp.pubkey.clone(), jlp);
    reserves.insert(usdc.pubkey.clone(), usdc);

    let pos = evaluate_obligation_live(obl_pk, &obl_bytes, &reserves, &HashMap::new())
        .expect("decode real mainnet obligation");

    assert_eq!(pos.unknown_reserve_refs, 0);
    assert_eq!(pos.owner, expected["owner"].as_str().unwrap());

    // Compare against Kamino's official refreshedStats API (allow <=0.75% drift for Reserve-cached vs live Pyth price)
    let api_hf = expected["kamino_api_hf"].as_f64().unwrap();
    let api_ltv = expected["kamino_api_ltv_pct"].as_f64().unwrap();
    let api_debt = expected["kamino_api_borrow_usd"].as_f64().unwrap();

    let hf_rel_err = ((pos.health_factor - api_hf) / api_hf).abs();
    let ltv_rel_err = ((pos.ltv_pct - api_ltv) / api_ltv).abs();
    let debt_rel_err = ((pos.debt_usd - api_debt) / api_debt).abs();

    assert!(
        hf_rel_err < 0.0075,
        "HF drift too large vs Kamino API: rust={:.4} api={:.4} rel_err={:.4}%",
        pos.health_factor,
        api_hf,
        hf_rel_err * 100.0
    );
    assert!(
        ltv_rel_err < 0.0075,
        "LTV drift too large vs Kamino API: rust={:.2}% api={:.2}% rel_err={:.4}%",
        pos.ltv_pct,
        api_ltv,
        ltv_rel_err * 100.0
    );
    assert!(
        debt_rel_err < 0.0075,
        "Debt drift too large vs Kamino API: rust={:.2} api={:.2} rel_err={:.4}%",
        pos.debt_usd,
        api_debt,
        debt_rel_err * 100.0
    );
}

#!/usr/bin/env python3
"""Manual dev cross-check of solana-lending-risk output against Kamino's public API.

NOTE: Intended for manual local cross-validation only (not CI), because it queries
Kamino's undocumented public HTTP endpoint. CI uses the self-contained real-mainnet
binary golden fixture in `tests/golden_mainnet.rs`.

Usage:
  cargo run --release -- --market main --top 150 --json /tmp/main.json
  python scripts/verify_vs_kamino_api.py --report /tmp/main.json --sample 15 --stratified
"""
import argparse
import json
import statistics
import urllib.request


def fetch_kamino_user_obligation(market_addr: str, owner: str, obl_pk: str):
    url = f"https://api.kamino.finance/kamino-market/{market_addr}/users/{owner}/obligations"
    req = urllib.request.Request(url, headers={"User-Agent": "solana-lending-risk-verifier/0.1"})
    with urllib.request.urlopen(req, timeout=15) as resp:
        items = json.loads(resp.read())
    for item in items:
        if item.get("obligationAddress") == obl_pk:
            return item.get("refreshedStats")
    return None


def select_positions(positions, sample: int, stratified: bool):
    if not stratified:
        return positions[:sample]
    per_bucket = max(1, sample // 3)
    bf_non_emode = [
        p for p in positions
        if p["elevation_group"] == 0 and p["adj_debt_usd"] > p["debt_usd"] * 1.001
    ][:per_bucket]
    emode = [p for p in positions if p["elevation_group"] > 0][:per_bucket]
    picked = {p["pubkey"] for p in bf_non_emode + emode}
    rest = [p for p in positions if p["pubkey"] not in picked][: max(0, sample - len(picked))]
    return bf_non_emode + emode + rest


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--report", required=True, help="Path to JSON output from solana-lending-risk --json")
    ap.add_argument("--sample", type=int, default=20, help="Number of positions to cross-check")
    ap.add_argument(
        "--stratified",
        action="store_true",
        help="Mix non-eMode borrow_factor>100%, eMode>0, and near-1.0 HF positions",
    )
    args = ap.parse_args()

    report = json.load(open(args.report, encoding="utf-8"))
    market_addr = report["market_address"]
    positions = select_positions(report["top_risky_positions"], args.sample, args.stratified)

    hf_diffs = []
    ltv_diffs = []
    debt_diffs = []
    adj_debt_diffs = []

    print(f"Cross-validating {len(positions)} positions on {report['market_name']} (slot {report['slot']}..{report['slot_end']}):")
    print(f"{'Obligation':<14} {'Mode':<10} {'Rust HF':>8} {'API HF':>8} {'dHF%':>7} {'Rust LTV':>9} {'API LTV':>9} {'dAdjD%':>7}")
    print("-" * 78)

    for p in positions:
        stats = fetch_kamino_user_obligation(market_addr, p["owner"], p["pubkey"])
        if not stats:
            continue
        api_adj_debt = float(stats["userTotalBorrowBorrowFactorAdjusted"])
        api_liq_lim = float(stats["borrowLiquidationLimit"])
        api_raw_debt = float(stats["userTotalBorrow"])
        if api_adj_debt <= 0:
            continue
        api_hf = api_liq_lim / api_adj_debt
        api_ltv = float(stats["loanToValue"]) * 100.0

        dhf = abs(p["health_factor"] - api_hf) / api_hf * 100.0
        dltv = abs(p["ltv_pct"] - api_ltv)
        ddebt = abs(p["debt_usd"] - api_raw_debt) / max(api_raw_debt, 1e-9) * 100.0
        dadj = abs(p["adj_debt_usd"] - api_adj_debt) / api_adj_debt * 100.0

        hf_diffs.append(dhf)
        ltv_diffs.append(dltv)
        debt_diffs.append(ddebt)
        adj_debt_diffs.append(dadj)

        bf_ratio = p["adj_debt_usd"] / max(p["debt_usd"], 1e-9)
        mode = f"eMode={p['elevation_group']}" if p["elevation_group"] > 0 else f"BF={bf_ratio:.2f}x"
        short = f"{p['pubkey'][:6]}..{p['pubkey'][-4:]}"
        print(
            f"{short:<14} {mode:<10} {p['health_factor']:>8.4f} {api_hf:>8.4f} {dhf:>6.2f}% "
            f"{p['ltv_pct']:>8.2f}% {api_ltv:>8.2f}% {dadj:>6.2f}%"
        )

    if hf_diffs:
        print("-" * 78)
        print(
            f"Verified {len(hf_diffs)} live positions | "
            f"median dHF={statistics.median(hf_diffs):.3f}% max dHF={max(hf_diffs):.3f}% | "
            f"median dLTV={statistics.median(ltv_diffs):.3f}pp | "
            f"median dDebt={statistics.median(debt_diffs):.3f}% | "
            f"median dAdjDebt={statistics.median(adj_debt_diffs):.3f}%"
        )


if __name__ == "__main__":
    main()

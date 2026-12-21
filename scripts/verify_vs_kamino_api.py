#!/usr/bin/env python3
"""Cross-validate solana-lending-risk Rust CLI output against Kamino's official public API.

Usage:
  cargo run --release -- --market jlp --top 25 --json /tmp/jlp.json
  python scripts/verify_vs_kamino_api.py --report /tmp/jlp.json --sample 20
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


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--report", required=True, help="Path to JSON output from solana-lending-risk --json")
    ap.add_argument("--sample", type=int, default=20, help="Number of positions to cross-check")
    args = ap.parse_args()

    report = json.load(open(args.report, encoding="utf-8"))
    market_addr = report["market_address"]
    positions = report["top_risky_positions"][: args.sample]

    hf_diffs = []
    ltv_diffs = []
    debt_diffs = []

    print(f"Cross-validating {len(positions)} positions on {report['market_name']} (slot {report['slot']}..{report['slot_end']}):")
    print(f"{'Obligation':<14} {'Rust HF':>8} {'API HF':>8} {'dHF%':>7} {'Rust LTV':>9} {'API LTV':>9} {'eMode':>5}")
    print("-" * 68)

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

        hf_diffs.append(dhf)
        ltv_diffs.append(dltv)
        debt_diffs.append(ddebt)

        short = f"{p['pubkey'][:6]}..{p['pubkey'][-4:]}"
        print(
            f"{short:<14} {p['health_factor']:>8.4f} {api_hf:>8.4f} {dhf:>6.2f}% "
            f"{p['ltv_pct']:>8.2f}% {api_ltv:>8.2f}% {p['elevation_group']:>5}"
        )

    if hf_diffs:
        print("-" * 68)
        print(
            f"Verified {len(hf_diffs)} live positions | "
            f"median dHF={statistics.median(hf_diffs):.3f}% max dHF={max(hf_diffs):.3f}% | "
            f"median dLTV={statistics.median(ltv_diffs):.3f}pp | "
            f"median dDebt={statistics.median(debt_diffs):.3f}%"
        )


if __name__ == "__main__":
    main()

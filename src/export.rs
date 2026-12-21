use anyhow::{Context, Result};
use std::fs;
use std::path::Path;

use crate::kamino::{short_pubkey, PositionRisk};
use crate::RiskReport;

/// Render all live positions to RFC-4180 CSV.
pub fn render_csv(positions: &[PositionRisk]) -> String {
    let mut out = String::from(
        "pubkey,owner,elevation_group,deposited_usd,debt_usd,health_factor,ltv_pct,bad_debt_usd,status\n",
    );
    for p in positions {
        out.push_str(&format!(
            "{},{},{},{:.2},{:.2},{:.4},{:.2},{:.2},{}\n",
            p.pubkey,
            p.owner,
            p.elevation_group,
            p.deposited_usd,
            p.debt_usd,
            p.health_factor,
            p.ltv_pct,
            p.bad_debt_usd,
            p.status
        ));
    }
    out
}

pub fn write_csv_report(path: &Path, positions: &[PositionRisk]) -> Result<()> {
    if let Some(parent) = path.parent() {
        if !parent.as_os_str().is_empty() {
            fs::create_dir_all(parent)?;
        }
    }
    let csv = render_csv(positions);
    fs::write(path, csv).with_context(|| format!("failed to write CSV to {}", path.display()))
}

/// Escape untrusted on-chain strings before interpolating into HTML (prevents XSS).
pub fn html_escape(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    for ch in input.chars() {
        match ch {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&#39;"),
            _ => out.push(ch),
        }
    }
    out
}

fn fmt_usd_html(val: f64) -> String {
    if val >= 1_000_000.0 {
        format!("${:.2}M", val / 1_000_000.0)
    } else if val >= 1_000.0 {
        format!("${:.1}K", val / 1_000.0)
    } else {
        format!("${:.2}", val)
    }
}

/// Render a sleek, self-contained Solana dark-mode interactive HTML risk dashboard
/// suitable for local viewing or publishing directly via GitHub Pages (`docs/index.html`).
pub fn render_html_dashboard(report: &RiskReport, all_positions: &[PositionRisk]) -> String {
    let mut reserve_rows = String::new();
    for r in &report.reserves {
        let bar_grad = if r.utilization_pct >= 95.0 {
            "linear-gradient(90deg, #ef4444, #fb7185)"
        } else if r.utilization_pct >= 88.0 {
            "linear-gradient(90deg, #d97706, #fbbf24)"
        } else {
            "linear-gradient(90deg, #9945FF, #14F195)"
        };
        let badge_cls = match r.risk_flag.as_str() {
            "ILLIQUID" | "CRITICAL_UTIL" => "badge-red",
            "HIGH_UTIL" | "STALE_RESERVE_PRICE" => "badge-amber",
            "COLLATERAL_ONLY" => "badge-purple",
            _ => "badge-green",
        };
        let age_label = if r.price_last_updated_ts == 0 {
            "n/a".to_string()
        } else {
            format!("{}s", r.price_age_secs)
        };
        reserve_rows.push_str(&format!(
            "<tr>\
             <td><span class=\"asset-sym\">{}</span></td>\
             <td class=\"num\">${:.4} <span class=\"dim\">({})</span></td>\
             <td class=\"num\">{}</td>\
             <td class=\"num\">{}</td>\
             <td><div class=\"util-wrap\"><div class=\"util-bar\"><div class=\"util-fill\" style=\"width:{:.1}%;background:{}\"></div></div><span class=\"num\">{:.1}%</span></div></td>\
             <td class=\"num dim\">{}/{}</td>\
             <td><span class=\"badge {}\">{}</span></td>\
             </tr>\n",
            html_escape(&r.symbol),
            r.oracle_price_usd,
            age_label,
            fmt_usd_html(r.available_usd),
            fmt_usd_html(r.borrowed_usd),
            r.utilization_pct.clamp(0.0, 100.0),
            bar_grad,
            r.utilization_pct,
            r.ltv_pct,
            r.liquidation_threshold_pct,
            badge_cls,
            html_escape(&r.risk_flag)
        ));
    }

    let mut pos_rows = String::new();
    for p in &report.top_risky_positions {
        let badge_cls = match p.status.as_str() {
            "BAD_DEBT" | "LIQUIDATABLE" => "badge-red",
            "CRITICAL" => "badge-amber",
            "WATCH" => "badge-purple",
            _ => "badge-green",
        };
        let hf_cls = if p.health_factor < 1.0 {
            "hf-red"
        } else if p.health_factor < 1.05 {
            "hf-amber"
        } else {
            "hf-norm"
        };
        pos_rows.push_str(&format!(
            "<tr>\
             <td><a class=\"addr\" href=\"https://solscan.io/account/{}\" target=\"_blank\" rel=\"noopener\">{}</a></td>\
             <td class=\"num {}\">{:.4}</td>\
             <td class=\"num\">{:.1}%</td>\
             <td class=\"num\">{}</td>\
             <td class=\"num\">{}</td>\
             <td class=\"num dim\">{}</td>\
             <td><span class=\"badge {}\">{}</span></td>\
             </tr>\n",
            html_escape(&p.pubkey),
            html_escape(&short_pubkey(&p.pubkey)),
            hf_cls,
            p.health_factor,
            p.ltv_pct,
            fmt_usd_html(p.deposited_usd),
            fmt_usd_html(p.debt_usd),
            fmt_usd_html(p.bad_debt_usd),
            badge_cls,
            html_escape(&p.status)
        ));
    }

    // Compact numeric array for correlated client-side drawdown simulation:
    // [vol_coll, stab_coll, vol_unh, stab_unh, vol_debt, stab_debt, vol_adj_debt, stab_adj_debt]
    let compact_positions: Vec<[f64; 8]> = all_positions
        .iter()
        .map(|p| {
            [
                (p.volatile_collateral_usd * 100.0).round() / 100.0,
                (p.stable_collateral_usd * 100.0).round() / 100.0,
                (p.volatile_unhealthy_usd * 100.0).round() / 100.0,
                (p.stable_unhealthy_usd * 100.0).round() / 100.0,
                (p.volatile_debt_usd * 100.0).round() / 100.0,
                (p.stable_debt_usd * 100.0).round() / 100.0,
                (p.volatile_adj_debt_usd * 100.0).round() / 100.0,
                (p.stable_adj_debt_usd * 100.0).round() / 100.0,
            ]
        })
        .collect();
    let positions_json = serde_json::to_string(&compact_positions).unwrap_or_else(|_| "[]".into());
    let s = &report.summary;
    let liq_color = if s.bad_debt_usd > 0.0 || s.liquidatable_count > 0 {
        "var(--red)"
    } else {
        "var(--green)"
    };

    format!(
        r##"<!DOCTYPE html>
<html lang="en">
<head>
<meta charset="UTF-8" />
<meta name="viewport" content="width=device-width, initial-scale=1.0" />
<title>Solana Lending Risk Monitor | {market_name}</title>
<style>
  :root {{
    --bg: #07090f;
    --surface: rgba(16, 20, 31, 0.78);
    --surface-solid: #10141f;
    --surface-inset: rgba(9, 12, 20, 0.85);
    --border: rgba(255, 255, 255, 0.075);
    --border-hover: rgba(153, 69, 255, 0.38);
    --text: #eef2f7;
    --muted: #8b95a7;
    --dim: #647084;
    --purple: #9945FF;
    --green: #14F195;
    --amber: #f5b041;
    --red: #f87171;
  }}
  * {{ box-sizing: border-box; }}
  html {{ scroll-behavior: smooth; }}
  body {{
    margin: 0;
    font-family: Inter, ui-sans-serif, system-ui, -apple-system, 'Segoe UI', Roboto, sans-serif;
    background: var(--bg);
    background-image:
      radial-gradient(60% 42% at 12% -5%, rgba(153, 69, 255, 0.14), transparent 65%),
      radial-gradient(50% 38% at 88% 0%, rgba(20, 241, 149, 0.08), transparent 65%);
    background-attachment: fixed;
    color: var(--text);
    line-height: 1.5;
    -webkit-font-smoothing: antialiased;
  }}
  .container {{ max-width: 1120px; margin: 0 auto; padding: 32px 20px 64px; }}

  @keyframes fadeUp {{
    from {{ opacity: 0; transform: translateY(10px); }}
    to {{ opacity: 1; transform: translateY(0); }}
  }}
  @keyframes pulseDot {{
    0%, 100% {{ opacity: 1; box-shadow: 0 0 0 0 rgba(20, 241, 149, 0.55); }}
    50% {{ opacity: 0.7; box-shadow: 0 0 0 6px rgba(20, 241, 149, 0); }}
  }}

  header {{
    display: flex; flex-wrap: wrap; justify-content: space-between; align-items: flex-start;
    gap: 16px; padding-bottom: 22px; margin-bottom: 24px;
    border-bottom: 1px solid var(--border);
    animation: fadeUp 0.45s ease-out both;
  }}
  .brand {{ display: flex; align-items: center; gap: 12px; }}
  .sol-mark {{
    width: 34px; height: 34px; border-radius: 10px;
    background: linear-gradient(135deg, rgba(153,69,255,0.22), rgba(20,241,149,0.18));
    border: 1px solid rgba(255,255,255,0.12);
    display: grid; place-items: center; flex-shrink: 0;
  }}
  h1 {{
    margin: 0; font-size: 1.55rem; font-weight: 700; letter-spacing: -0.025em;
    background: linear-gradient(95deg, #f3f4f6 15%, #c4b5fd 62%, #6ee7b7 100%);
    -webkit-background-clip: text; -webkit-text-fill-color: transparent;
  }}
  .meta {{ color: var(--muted); font-size: 0.85rem; margin-top: 4px; }}
  .meta code {{
    font-family: ui-monospace, SFMono-Regular, Menlo, Consolas, monospace;
    color: #cbd5e1; background: rgba(255,255,255,0.05);
    padding: 1px 6px; border-radius: 5px; font-size: 0.82rem;
  }}
  .status-group {{ display: flex; align-items: center; gap: 8px; flex-wrap: wrap; }}
  .chip {{
    display: inline-flex; align-items: center; gap: 7px;
    padding: 6px 12px; border-radius: 999px; font-size: 0.78rem; font-weight: 500;
    background: rgba(255, 255, 255, 0.035);
    border: 1px solid var(--border); color: #cbd5e1;
    backdrop-filter: blur(8px);
  }}
  .chip-dot {{
    width: 7px; height: 7px; border-radius: 50%; background: var(--green);
    animation: pulseDot 2.4s ease-in-out infinite;
  }}
  .chip-link {{
    color: #cbd5e1; text-decoration: none; transition: border-color 0.2s, color 0.2s, background 0.2s;
  }}
  .chip-link:hover {{ border-color: var(--border-hover); color: #fff; background: rgba(153,69,255,0.12); }}

  .grid {{
    display: grid; grid-template-columns: repeat(auto-fit, minmax(230px, 1fr));
    gap: 14px; margin-bottom: 22px;
  }}
  .card {{
    background: var(--surface);
    border: 1px solid var(--border);
    border-radius: 14px; padding: 18px 20px;
    backdrop-filter: blur(12px);
    transition: transform 0.22s ease, border-color 0.22s ease, box-shadow 0.22s ease;
    animation: fadeUp 0.5s ease-out both;
  }}
  .card:nth-child(2) {{ animation-delay: 0.05s; }}
  .card:nth-child(3) {{ animation-delay: 0.1s; }}
  .card:nth-child(4) {{ animation-delay: 0.15s; }}
  .card:hover {{
    transform: translateY(-2px);
    border-color: var(--border-hover);
    box-shadow: 0 10px 30px -12px rgba(153, 69, 255, 0.22);
  }}
  .kpi-label {{
    color: var(--muted); font-size: 0.74rem; font-weight: 600;
    text-transform: uppercase; letter-spacing: 0.06em;
  }}
  .kpi-val {{
    font-size: 1.55rem; font-weight: 700; margin-top: 6px; letter-spacing: -0.02em;
    font-variant-numeric: tabular-nums;
  }}
  .kpi-sub {{ color: var(--muted); font-size: 0.8rem; margin-top: 4px; }}

  section {{
    background: var(--surface);
    border: 1px solid var(--border);
    border-radius: 14px; padding: 20px 22px; margin-bottom: 20px;
    backdrop-filter: blur(12px);
    overflow-x: auto;
    animation: fadeUp 0.55s ease-out both;
  }}
  .sec-head {{
    display: flex; flex-wrap: wrap; justify-content: space-between; align-items: center;
    gap: 10px; margin-bottom: 16px;
  }}
  h2 {{ margin: 0; font-size: 1.02rem; font-weight: 600; color: #f8fafc; letter-spacing: -0.01em; }}
  .sec-sub {{ color: var(--muted); font-size: 0.8rem; }}

  .presets {{ display: flex; gap: 6px; flex-wrap: wrap; }}
  .preset-btn {{
    background: rgba(255,255,255,0.04); color: var(--muted);
    border: 1px solid var(--border); border-radius: 8px;
    padding: 4px 10px; font-size: 0.78rem; font-weight: 600;
    cursor: pointer; transition: all 0.18s ease;
    font-variant-numeric: tabular-nums;
  }}
  .preset-btn:hover {{ color: #fff; border-color: rgba(153,69,255,0.45); }}
  .preset-btn.active {{
    background: linear-gradient(135deg, rgba(153,69,255,0.28), rgba(20,241,149,0.16));
    color: #fff; border-color: rgba(153,69,255,0.65);
  }}

  .slider-row {{
    display: flex; flex-wrap: wrap; align-items: center; gap: 16px; margin-bottom: 16px;
  }}
  .slider-label {{ color: var(--muted); font-size: 0.86rem; font-weight: 500; }}
  input[type=range] {{
    -webkit-appearance: none; appearance: none; flex: 1; min-width: 220px; height: 7px;
    border-radius: 999px; outline: none; cursor: pointer;
    background: rgba(255,255,255,0.09);
  }}
  input[type=range]::-webkit-slider-thumb {{
    -webkit-appearance: none; appearance: none;
    width: 18px; height: 18px; border-radius: 50%;
    background: #fff; border: 3px solid var(--purple);
    box-shadow: 0 0 14px rgba(153, 69, 255, 0.7);
    transition: transform 0.15s ease, box-shadow 0.15s ease;
  }}
  input[type=range]::-webkit-slider-thumb:hover {{
    transform: scale(1.16);
    box-shadow: 0 0 20px rgba(20, 241, 149, 0.75);
  }}
  input[type=range]::-moz-range-thumb {{
    width: 18px; height: 18px; border-radius: 50%;
    background: #fff; border: 3px solid var(--purple);
    box-shadow: 0 0 14px rgba(153, 69, 255, 0.7);
  }}
  .shock-val {{
    font-size: 1.3rem; font-weight: 700; min-width: 68px; text-align: right;
    font-variant-numeric: tabular-nums;
    background: linear-gradient(90deg, #c084fc, #fbbf24);
    -webkit-background-clip: text; -webkit-text-fill-color: transparent;
  }}

  .stress-grid {{
    display: grid; grid-template-columns: repeat(auto-fit, minmax(190px, 1fr)); gap: 12px;
  }}
  .stress-box {{
    background: var(--surface-inset); border: 1px solid var(--border);
    border-radius: 10px; padding: 14px 16px;
    transition: border-color 0.2s ease;
  }}
  .stress-box:hover {{ border-color: rgba(255,255,255,0.14); }}
  .risk-meter {{
    margin-top: 14px; height: 5px; border-radius: 999px;
    background: rgba(255,255,255,0.06); overflow: hidden;
  }}
  .risk-meter-fill {{
    height: 100%; width: 0%; border-radius: 999px;
    background: linear-gradient(90deg, var(--purple), #f59e0b, var(--red));
    transition: width 0.25s ease;
  }}
  .model-note {{
    color: var(--dim); font-size: 0.79rem; margin-top: 12px; line-height: 1.45;
  }}

  table {{ width: 100%; border-collapse: collapse; font-size: 0.88rem; }}
  th, td {{
    padding: 10px 10px; text-align: left;
    border-bottom: 1px solid rgba(255,255,255,0.055); white-space: nowrap;
  }}
  th {{
    color: var(--dim); font-weight: 600; font-size: 0.73rem;
    text-transform: uppercase; letter-spacing: 0.06em;
  }}
  tbody tr {{ transition: background 0.15s ease; }}
  tbody tr:hover {{ background: rgba(153, 69, 255, 0.055); }}
  tbody tr:last-child td {{ border-bottom: none; }}
  .asset-sym {{ font-weight: 600; color: #f8fafc; }}
  .num {{ font-variant-numeric: tabular-nums; }}
  .dim {{ color: var(--muted); }}
  .hf-red {{ font-weight: 700; color: var(--red); }}
  .hf-amber {{ font-weight: 700; color: var(--amber); }}
  .hf-norm {{ font-weight: 600; color: #e2e8f0; }}

  a.addr {{
    color: #a5b4fc; text-decoration: none;
    font-family: ui-monospace, SFMono-Regular, Menlo, Consolas, monospace; font-size: 0.84rem;
    transition: color 0.15s ease;
  }}
  a.addr:hover {{ color: var(--green); text-decoration: underline; }}

  .badge {{
    display: inline-block; padding: 3px 8px; border-radius: 6px;
    font-size: 0.72rem; font-weight: 600; letter-spacing: 0.03em;
  }}
  .badge-green {{ background: rgba(20,241,149,0.12); color: #34d399; border: 1px solid rgba(20,241,149,0.22); }}
  .badge-amber {{ background: rgba(245,176,65,0.12); color: #fbbf24; border: 1px solid rgba(245,176,65,0.24); }}
  .badge-red {{ background: rgba(248,113,113,0.12); color: #f87171; border: 1px solid rgba(248,113,113,0.24); }}
  .badge-purple {{ background: rgba(153,69,255,0.14); color: #c4b5fd; border: 1px solid rgba(153,69,255,0.28); }}

  .util-wrap {{ display: flex; align-items: center; gap: 10px; }}
  .util-bar {{
    width: 82px; height: 6px; background: rgba(255,255,255,0.07);
    border-radius: 999px; overflow: hidden;
  }}
  .util-fill {{ height: 100%; border-radius: 999px; transition: width 0.4s ease; }}

  footer {{
    text-align: center; color: var(--dim); font-size: 0.8rem; margin-top: 28px;
  }}
  footer a {{ color: #94a3b8; text-decoration: none; }}
  footer a:hover {{ color: var(--green); }}
</style>
</head>
<body>
<div class="container">
  <header>
    <div>
      <div class="brand">
        <div class="sol-mark" aria-hidden="true">
          <svg width="18" height="15" viewBox="0 0 397 311" fill="none">
            <defs>
              <linearGradient id="solGrad" x1="360" y1="-37" x2="141" y2="383" gradientUnits="userSpaceOnUse">
                <stop offset="0%" stop-color="#00FFA3"/>
                <stop offset="100%" stop-color="#DC1FFF"/>
              </linearGradient>
            </defs>
            <path d="M64.6 237.9c2.4-2.4 5.7-3.8 9.2-3.8h317.4c5.8 0 8.7 7 4.6 11.1l-62.7 62.7c-2.4 2.4-5.7 3.8-9.2 3.8H6.5c-5.8 0-8.7-7-4.6-11.1l62.7-62.7z" fill="url(#solGrad)"/>
            <path d="M64.6 3.8C67.1 1.4 70.4 0 73.8 0h317.4c5.8 0 8.7 7 4.6 11.1l-62.7 62.7c-2.4 2.4-5.7 3.8-9.2 3.8H6.5c-5.8 0-8.7-7-4.6-11.1L64.6 3.8z" fill="url(#solGrad)"/>
            <path d="M333.1 120.1c-2.4-2.4-5.7-3.8-9.2-3.8H6.5c-5.8 0-8.7 7-4.6 11.1l62.7 62.7c2.4 2.4 5.7 3.8 9.2 3.8h317.4c5.8 0 8.7-7 4.6-11.1l-62.7-62.7z" fill="url(#solGrad)"/>
          </svg>
        </div>
        <h1>Solana Lending Risk Monitor</h1>
      </div>
      <div class="meta">{protocol} &middot; <strong>{market_name}</strong> ({market_short}) &middot; Slot <code>{slot}</code> &middot; {timestamp}</div>
    </div>
    <div class="status-group">
      <span class="chip"><span class="chip-dot"></span>Mainnet Snapshot</span>
      <a class="chip chip-link" href="https://github.com/a37ra/solana-lending-risk" target="_blank" rel="noopener">MIT Open Source &rarr;</a>
    </div>
  </header>

  <div class="grid">
    <div class="card">
      <div class="kpi-label">Active Collateral</div>
      <div class="kpi-val">{total_coll}</div>
      <div class="kpi-sub">{active_borrowers} active borrowers ({total_obls} scanned)</div>
    </div>
    <div class="card">
      <div class="kpi-label">Active Borrowed Debt</div>
      <div class="kpi-val">{total_debt}</div>
      <div class="kpi-sub">Filter: debt &ge; ${min_debt:.0}</div>
    </div>
    <div class="card">
      <div class="kpi-label">Liquidatable / Bad Debt</div>
      <div class="kpi-val" style="color:{liq_color}">{liq_debt} / {bad_debt}</div>
      <div class="kpi-sub">{liq_cnt} liquidatable &middot; {bad_cnt} bad debt</div>
    </div>
    <div class="card">
      <div class="kpi-label">Critical + Watch Exposure</div>
      <div class="kpi-val" style="color:var(--amber)">{cw_debt}</div>
      <div class="kpi-sub">{crit_cnt} critical (1.00-1.05) &middot; {watch_cnt} watch (1.05-1.15)</div>
    </div>
  </div>

  <section>
    <div class="sec-head">
      <div>
        <h2>Correlated Drawdown Stress-Test</h2>
        <div class="sec-sub">Instant client-side simulation across all {active_borrowers} active borrowers</div>
      </div>
      <div class="presets">
        <button class="preset-btn" data-drop="5">-5%</button>
        <button class="preset-btn" data-drop="10">-10%</button>
        <button class="preset-btn" data-drop="20">-20%</button>
        <button class="preset-btn" data-drop="30">-30%</button>
      </div>
    </div>
    <div class="slider-row">
      <span class="slider-label">Non-Stablecoin Shock</span>
      <input id="dropSlider" type="range" min="0" max="40" step="1" value="{init_drop}" />
      <span id="dropLabel" class="shock-val">-{init_drop}%</span>
    </div>
    <div class="stress-grid">
      <div class="stress-box"><div class="kpi-label">Positions at Risk (&lt;1.0 HF)</div><div id="stPos" class="kpi-val">-</div></div>
      <div class="stress-box"><div class="kpi-label">Debt Entering Liquidation</div><div id="stDebt" class="kpi-val">-</div></div>
      <div class="stress-box"><div class="kpi-label">Share of Market Debt</div><div id="stShare" class="kpi-val">-</div></div>
      <div class="stress-box"><div class="kpi-label">Lower-Bound Bad Debt</div><div id="stBad" class="kpi-val">-</div></div>
    </div>
    <div class="risk-meter"><div id="riskMeterFill" class="risk-meter-fill"></div></div>
    <div class="model-note">Correlated non-stablecoin shock: volatile collateral &amp; debt scale together while stablecoins remain pegged at $1.00. Lower-bound bad debt is the instant gap max(0, debt - collateral) before liquidation bonus &amp; slippage. Reserve prices reflect the latest on-chain Reserve refresh (STALE_RESERVE_PRICE marks cache age &gt;300s, not an oracle outage).</div>
  </section>

  <section>
    <div class="sec-head">
      <h2>Reserve Utilization &amp; Liquidity</h2>
      <span class="sec-sub">{res_count} reserves &middot; Reserve-cached oracle price &amp; age</span>
    </div>
    <table>
      <thead><tr><th>Asset</th><th>Reserve Price (Age)</th><th>Available</th><th>Borrowed</th><th>Utilization</th><th>LTV / LT</th><th>Status</th></tr></thead>
      <tbody>{reserve_rows}</tbody>
    </table>
  </section>

  <section>
    <div class="sec-head">
      <h2>Top-{top_count} Highest-Risk Positions</h2>
      <span class="sec-sub">klend fee-adjusted cToken rate, borrow_factor &amp; eMode MTM</span>
    </div>
    <table>
      <thead><tr><th>Obligation</th><th>Health Factor</th><th>LTV%</th><th>Collateral</th><th>Debt</th><th>Bad Debt</th><th>Status</th></tr></thead>
      <tbody>{pos_rows}</tbody>
    </table>
  </section>

  <footer>
    Static mainnet snapshot generated by <a href="https://github.com/a37ra/solana-lending-risk" target="_blank" rel="noopener">solana-lending-risk</a> (MIT Open Source). Automated multi-protocol refresh &amp; historical charts planned for v1.0.
  </footer>
</div>

<script>
  const POSITIONS = {positions_json};
  const slider = document.getElementById('dropSlider');
  const presetBtns = document.querySelectorAll('.preset-btn');

  function fmtUsd(v) {{
    if (v >= 1e6) return '$' + (v / 1e6).toFixed(2) + 'M';
    if (v >= 1e3) return '$' + (v / 1e3).toFixed(1) + 'K';
    return '$' + v.toFixed(2);
  }}

  function paintSlider(val) {{
    const pct = (val / 40) * 100;
    slider.style.background = `linear-gradient(90deg, #9945FF 0%, #14F195 ${{pct}}%, rgba(255,255,255,0.09) ${{pct}}%)`;
    presetBtns.forEach(b => b.classList.toggle('active', Number(b.dataset.drop) === val));
  }}

  function updateStress(dropPct) {{
    paintSlider(dropPct);
    const factor = 1 - dropPct / 100;
    let totalDebt = 0, atRisk = 0, riskDebt = 0, badDebt = 0;
    for (let i = 0; i < POSITIONS.length; i++) {{
      const [vc, sc, vu, su, vd, sd, vad, sad] = POSITIONS[i];
      totalDebt += (vd + sd);
      const stressedUnh = su + vu * factor;
      const stressedAdj = sad + vad * factor;
      const stressedHf = stressedAdj > 0 ? (stressedUnh / stressedAdj) : 999;
      if (stressedHf < 1.0) {{
        atRisk++;
        const stressedRawDebt = sd + vd * factor;
        const stressedColl = sc + vc * factor;
        riskDebt += stressedRawDebt;
        if (stressedColl < stressedRawDebt) badDebt += (stressedRawDebt - stressedColl);
      }}
    }}
    const sharePct = totalDebt > 0 ? (riskDebt / totalDebt) * 100 : 0;
    document.getElementById('dropLabel').textContent = '-' + dropPct + '%';
    document.getElementById('stPos').textContent = atRisk.toLocaleString();
    document.getElementById('stDebt').textContent = fmtUsd(riskDebt);
    document.getElementById('stShare').textContent = sharePct.toFixed(1) + '%';
    const badEl = document.getElementById('stBad');
    badEl.textContent = fmtUsd(badDebt);
    badEl.style.color = badDebt > 0 ? 'var(--red)' : 'var(--text)';
    document.getElementById('riskMeterFill').style.width = Math.min(100, sharePct).toFixed(1) + '%';
  }}

  slider.addEventListener('input', (e) => updateStress(Number(e.target.value)));
  presetBtns.forEach(btn => btn.addEventListener('click', () => {{
    slider.value = btn.dataset.drop;
    updateStress(Number(btn.dataset.drop));
  }}));
  updateStress(Number(slider.value));
</script>
</body>
</html>
"##,
        market_name = html_escape(&report.market_name),
        protocol = html_escape(report.protocol),
        market_short = html_escape(&short_pubkey(&report.market_address)),
        slot = report.slot,
        timestamp = html_escape(&report.timestamp_utc),
        total_coll = fmt_usd_html(s.total_collateral_usd),
        active_borrowers = s.active_borrowers,
        total_obls = s.total_obligations,
        total_debt = fmt_usd_html(s.total_borrowed_usd),
        min_debt = report.min_debt_usd,
        liq_color = liq_color,
        liq_debt = fmt_usd_html(s.liquidatable_debt_usd),
        bad_debt = fmt_usd_html(s.bad_debt_usd),
        liq_cnt = s.liquidatable_count,
        bad_cnt = s.bad_debt_count,
        cw_debt = fmt_usd_html(s.critical_debt_usd + s.watch_debt_usd),
        crit_cnt = s.critical_count,
        watch_cnt = s.watch_count,
        init_drop = report.stress_test.collateral_drop_pct.round() as u32,
        res_count = report.reserves.len(),
        reserve_rows = reserve_rows,
        top_count = report.top_risky_positions.len(),
        pos_rows = pos_rows,
        positions_json = positions_json,
    )
}

pub fn write_html_dashboard(
    path: &Path,
    report: &RiskReport,
    all_positions: &[PositionRisk],
) -> Result<()> {
    if let Some(parent) = path.parent() {
        if !parent.as_os_str().is_empty() {
            fs::create_dir_all(parent)?;
        }
    }
    let html = render_html_dashboard(report, all_positions);
    fs::write(path, html).with_context(|| format!("failed to write HTML to {}", path.display()))
}

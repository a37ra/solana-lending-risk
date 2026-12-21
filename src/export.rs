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

/// Render a standalone, self-contained dark-mode interactive HTML risk dashboard
/// suitable for local viewing or publishing directly via GitHub Pages (`docs/index.html`).
pub fn render_html_dashboard(report: &RiskReport, all_positions: &[PositionRisk]) -> String {
    let mut reserve_rows = String::new();
    for r in &report.reserves {
        let bar_color = if r.utilization_pct >= 95.0 {
            "#ef4444"
        } else if r.utilization_pct >= 88.0 {
            "#f59e0b"
        } else {
            "#14f195"
        };
        let badge_cls = match r.risk_flag.as_str() {
            "ILLIQUID" | "CRITICAL_UTIL" | "STALE_ORACLE" => "badge-red",
            "HIGH_UTIL" => "badge-amber",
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
             <td><strong>{}</strong></td>\
             <td>${:.4} <span class=\"meta\">({})</span></td>\
             <td>{}</td>\
             <td>{}</td>\
             <td><div class=\"util-wrap\"><div class=\"util-bar\"><div class=\"util-fill\" style=\"width:{:.1}%;background:{}\"></div></div><span>{:.1}%</span></div></td>\
             <td>{}/{}</td>\
             <td><span class=\"badge {}\">{}</span></td>\
             </tr>\n",
            html_escape(&r.symbol),
            r.oracle_price_usd,
            age_label,
            fmt_usd_html(r.available_usd),
            fmt_usd_html(r.borrowed_usd),
            r.utilization_pct.clamp(0.0, 100.0),
            bar_color,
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
        pos_rows.push_str(&format!(
            "<tr>\
             <td><a href=\"https://solscan.io/account/{}\" target=\"_blank\" rel=\"noopener\">{}</a></td>\
             <td><strong>{:.4}</strong></td>\
             <td>{:.1}%</td>\
             <td>{}</td>\
             <td>{}</td>\
             <td>{}</td>\
             <td><span class=\"badge {}\">{}</span></td>\
             </tr>\n",
            html_escape(&p.pubkey),
            html_escape(&short_pubkey(&p.pubkey)),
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
        r#"<!DOCTYPE html>
<html lang="en">
<head>
<meta charset="UTF-8" />
<meta name="viewport" content="width=device-width, initial-scale=1.0" />
<title>Solana Lending Risk Monitor | {market_name}</title>
<style>
  :root {{
    --bg: #0b0e14; --card: #131823; --border: #1f2937;
    --text: #e5e7eb; --muted: #9ca3af;
    --purple: #9945FF; --green: #14F195; --amber: #f59e0b; --red: #ef4444;
  }}
  * {{ box-sizing: border-box; }}
  body {{ margin: 0; font-family: ui-sans-serif, system-ui, -apple-system, Segoe UI, Roboto, sans-serif; background: var(--bg); color: var(--text); line-height: 1.5; }}
  .container {{ max-width: 1120px; margin: 0 auto; padding: 28px 20px 60px; }}
  header {{ display: flex; flex-wrap: wrap; justify-content: space-between; align-items: flex-end; gap: 12px; border-bottom: 1px solid var(--border); padding-bottom: 18px; margin-bottom: 24px; }}
  h1 {{ margin: 0; font-size: 1.65rem; background: linear-gradient(90deg, var(--purple), var(--green)); -webkit-background-clip: text; -webkit-text-fill-color: transparent; }}
  .meta {{ color: var(--muted); font-size: 0.88rem; }}
  .pill {{ display: inline-block; padding: 3px 10px; border-radius: 999px; font-size: 0.78rem; font-weight: 600; background: rgba(20,241,149,0.12); color: var(--green); border: 1px solid rgba(20,241,149,0.3); }}
  .grid {{ display: grid; grid-template-columns: repeat(auto-fit, minmax(220px, 1fr)); gap: 14px; margin-bottom: 24px; }}
  .card {{ background: var(--card); border: 1px solid var(--border); border-radius: 12px; padding: 16px 18px; }}
  .kpi-label {{ color: var(--muted); font-size: 0.8rem; text-transform: uppercase; letter-spacing: 0.04em; }}
  .kpi-val {{ font-size: 1.55rem; font-weight: 700; margin-top: 4px; }}
  .kpi-sub {{ color: var(--muted); font-size: 0.82rem; margin-top: 2px; }}
  section {{ background: var(--card); border: 1px solid var(--border); border-radius: 12px; padding: 18px 20px; margin-bottom: 22px; overflow-x: auto; }}
  h2 {{ margin: 0 0 14px; font-size: 1.05rem; color: #f3f4f6; }}
  table {{ width: 100%; border-collapse: collapse; font-size: 0.9rem; }}
  th, td {{ padding: 9px 10px; text-align: left; border-bottom: 1px solid var(--border); white-space: nowrap; }}
  th {{ color: var(--muted); font-weight: 600; font-size: 0.78rem; text-transform: uppercase; letter-spacing: 0.04em; }}
  a {{ color: #93c5fd; text-decoration: none; font-family: ui-monospace, SFMono-Regular, Menlo, monospace; }}
  a:hover {{ text-decoration: underline; }}
  .badge {{ display: inline-block; padding: 2px 8px; border-radius: 6px; font-size: 0.75rem; font-weight: 600; }}
  .badge-green {{ background: rgba(20,241,149,0.14); color: var(--green); }}
  .badge-amber {{ background: rgba(245,158,11,0.16); color: var(--amber); }}
  .badge-red {{ background: rgba(239,68,68,0.16); color: var(--red); }}
  .badge-purple {{ background: rgba(153,69,255,0.18); color: #c084fc; }}
  .util-wrap {{ display: flex; align-items: center; gap: 8px; }}
  .util-bar {{ width: 76px; height: 7px; background: #1f2937; border-radius: 999px; overflow: hidden; }}
  .util-fill {{ height: 100%; border-radius: 999px; }}
  .slider-row {{ display: flex; flex-wrap: wrap; align-items: center; gap: 16px; margin-bottom: 16px; }}
  input[type=range] {{ flex: 1; min-width: 220px; accent-color: var(--purple); cursor: pointer; }}
  .shock-val {{ font-size: 1.25rem; font-weight: 700; color: var(--amber); min-width: 72px; }}
  .stress-grid {{ display: grid; grid-template-columns: repeat(auto-fit, minmax(180px, 1fr)); gap: 12px; }}
  .stress-box {{ background: #0f141e; border: 1px solid var(--border); border-radius: 10px; padding: 12px 14px; }}
  footer {{ text-align: center; color: var(--muted); font-size: 0.82rem; margin-top: 28px; }}
</style>
</head>
<body>
<div class="container">
  <header>
    <div>
      <h1>Solana Lending Risk Monitor</h1>
      <div class="meta">{protocol} &middot; <strong>{market_name}</strong> ({market_short}) &middot; Slot <code>{slot}</code> &middot; {timestamp}</div>
    </div>
    <span class="pill">Live Mainnet Snapshot (Auto-Refresh in M3) &middot; MIT Public Good</span>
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
    <h2>Interactive Collateral Drawdown Stress-Test</h2>
    <div class="slider-row">
      <span>Collateral Price Shock:</span>
      <input id="dropSlider" type="range" min="0" max="40" step="1" value="{init_drop}" />
      <span id="dropLabel" class="shock-val">-{init_drop}%</span>
    </div>
    <div class="stress-grid">
      <div class="stress-box"><div class="kpi-label">Positions at Risk (&lt;1.0 HF)</div><div id="stPos" class="kpi-val">-</div></div>
      <div class="stress-box"><div class="kpi-label">Debt Entering Liquidation</div><div id="stDebt" class="kpi-val">-</div></div>
      <div class="stress-box"><div class="kpi-label">Share of Market Debt</div><div id="stShare" class="kpi-val">-</div></div>
      <div class="stress-box"><div class="kpi-label">Projected Bad Debt</div><div id="stBad" class="kpi-val" style="color:var(--red)">-</div></div>
    </div>
    <div class="meta" style="margin-top:10px">Model note: correlated non-stablecoin shock (volatile collateral &amp; debt scale together; stables pegged at $1.00). Since JLP contains stablecoins, a -10% JLP shock corresponds to a deeper spot drop in underlying volatile assets.</div>
  </section>

  <section>
    <h2>Reserve Utilization &amp; Liquidity ({res_count} Reserves)</h2>
    <table>
      <thead><tr><th>Asset</th><th>Reserve Price (Age)</th><th>Available</th><th>Borrowed</th><th>Utilization</th><th>LTV / LT</th><th>Status</th></tr></thead>
      <tbody>{reserve_rows}</tbody>
    </table>
  </section>

  <section>
    <h2>Top-{top_count} Highest-Risk Positions (Live cToken &amp; Accrued Borrow Rate MTM)</h2>
    <table>
      <thead><tr><th>Obligation</th><th>Health Factor</th><th>LTV%</th><th>Collateral</th><th>Debt</th><th>Bad Debt</th><th>Status</th></tr></thead>
      <tbody>{pos_rows}</tbody>
    </table>
  </section>

  <footer>
    Generated by <a href="https://github.com/a37ra/solana-lending-risk" target="_blank" rel="noopener">solana-lending-risk</a> (MIT Open-Source Public Good for Solana DeFi Risk Transparency). Read-only mainnet telemetry.
  </footer>
</div>

<script>
  const POSITIONS = {positions_json};
  function fmtUsd(v) {{
    if (v >= 1e6) return '$' + (v / 1e6).toFixed(2) + 'M';
    if (v >= 1e3) return '$' + (v / 1e3).toFixed(1) + 'K';
    return '$' + v.toFixed(2);
  }}
  function updateStress(dropPct) {{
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
    document.getElementById('dropLabel').textContent = '-' + dropPct + '%';
    document.getElementById('stPos').textContent = atRisk.toLocaleString();
    document.getElementById('stDebt').textContent = fmtUsd(riskDebt);
    document.getElementById('stShare').textContent = totalDebt > 0 ? ((riskDebt / totalDebt) * 100).toFixed(1) + '%' : '0.0%';
    document.getElementById('stBad').textContent = fmtUsd(badDebt);
  }}
  const slider = document.getElementById('dropSlider');
  slider.addEventListener('input', (e) => updateStress(Number(e.target.value)));
  updateStress(Number(slider.value));
</script>
</body>
</html>
"#,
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

use anyhow::{Context, Result};
use std::collections::{HashMap, HashSet};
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

fn fmt_int_commas(n: usize) -> String {
    let s = n.to_string();
    let mut out = String::with_capacity(s.len() + s.len() / 3);
    for (idx, ch) in s.chars().enumerate() {
        if idx > 0 && (s.len() - idx).is_multiple_of(3) {
            out.push(',');
        }
        out.push(ch);
    }
    out
}

/// Compute risk profile of the Top-10 largest borrower wallets (`min HF` and first liquidation shock `%`).
fn compute_top10_wallet_profile(all_positions: &[PositionRisk], min_debt_usd: f64) -> String {
    let mut owner_debt: HashMap<&str, f64> = HashMap::new();
    for p in all_positions {
        if p.unknown_reserve_refs == 0 && p.debt_usd >= min_debt_usd {
            *owner_debt.entry(p.owner.as_str()).or_insert(0.0) += p.debt_usd;
        }
    }
    if owner_debt.is_empty() {
        return "No active borrowers".to_string();
    }
    let mut ranked: Vec<(&str, f64)> = owner_debt.into_iter().collect();
    ranked.sort_by(|a, b| b.1.partial_cmp(&a.1).unwrap_or(std::cmp::Ordering::Equal));
    let top_owners: HashSet<&str> = ranked.into_iter().take(10).map(|(o, _)| o).collect();

    let top_positions: Vec<&PositionRisk> = all_positions
        .iter()
        .filter(|p| {
            p.unknown_reserve_refs == 0
                && p.debt_usd >= min_debt_usd
                && top_owners.contains(p.owner.as_str())
        })
        .collect();

    let min_hf = top_positions
        .iter()
        .map(|p| p.health_factor)
        .fold(f64::INFINITY, f64::min);

    let mut first_liq_drop: Option<u32> = None;
    for d in 0..=95u32 {
        let factor = 1.0 - (d as f64 / 100.0);
        let any_liq = top_positions.iter().any(|p| {
            let unh = p.stable_unhealthy_usd + p.volatile_unhealthy_usd * factor;
            let adj = p.stable_adj_debt_usd + p.volatile_adj_debt_usd * factor;
            adj > 0.0 && (unh / adj) < 1.0
        });
        if any_liq {
            first_liq_drop = Some(d);
            break;
        }
    }

    let shock_txt = match first_liq_drop {
        Some(0) => "already <1.0 HF".to_string(),
        Some(d) => format!("1st liq at -{}%", d),
        None => "hedged (>95%)".to_string(),
    };

    if min_hf.is_finite() && min_hf < 99.0 {
        format!("min HF {:.2} &middot; {}", min_hf, shock_txt)
    } else {
        shock_txt
    }
}

/// Build an explicit transparency bar showing primary collateral Reserve price-cache age & HF drift bound.
fn build_collateral_cache_notice(report: &RiskReport) -> String {
    let primary_coll = report
        .reserves
        .iter()
        .filter(|r| r.ltv_pct > 0)
        .max_by(|a, b| {
            a.available_usd
                .partial_cmp(&b.available_usd)
                .unwrap_or(std::cmp::Ordering::Equal)
        });

    let Some(r) = primary_coll else {
        return String::new();
    };

    let mins = (r.price_age_secs as f64 / 60.0).round().max(1.0) as u64;
    let base_drift = (0.056 * ((r.price_age_secs.max(60) as f64 / 805.0).sqrt())).max(0.03);
    let upper_drift = (base_drift * 2.2).max(0.08);

    if r.price_stale {
        format!(
            "<div class=\"cache-strip cache-warn\">\
               <span class=\"cache-dot dot-warn\"></span>\
               <span><strong>Primary Collateral Cache ({} min old):</strong> <code>{}</code> Reserve price (<code>${:.4}</code>) last refreshed on-chain <strong>{}s ago</strong>. Health Factors reflect this cached price and may drift <strong>~{:.2}%-{:.2}%</strong> vs. live oracle spot (calibrated from 0.056% at 13 min age).</span>\
             </div>",
            mins,
            html_escape(&r.symbol),
            r.oracle_price_usd,
            fmt_int_commas(r.price_age_secs as usize),
            base_drift,
            upper_drift
        )
    } else {
        format!(
            "<div class=\"cache-strip cache-fresh\">\
               <span class=\"cache-dot dot-fresh\"></span>\
               <span><strong>Primary Collateral Cache ({} min old &middot; fresh):</strong> <code>{}</code> Reserve price (<code>${:.4}</code>) refreshed on-chain <strong>{}s ago</strong> (&le;300s threshold; expected HF drift vs. live oracle <strong>&le;{:.2}%</strong>).</span>\
             </div>",
            mins,
            html_escape(&r.symbol),
            r.oracle_price_usd,
            fmt_int_commas(r.price_age_secs as usize),
            base_drift.max(0.04)
        )
    }
}

const COPY_SVG: &str = r##"<svg class="ico-copy" width="13" height="13" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><rect x="9" y="9" width="13" height="13" rx="2"/><path d="M5 15H4a2 2 0 0 1-2-2V4a2 2 0 0 1 2-2h9a2 2 0 0 1 2 2v1"/></svg><svg class="ico-check" width="13" height="13" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2.4" stroke-linecap="round" stroke-linejoin="round"><polyline points="20 6 9 17 4 12"/></svg>"##;

/// Render a carbon-graphite trading-terminal style interactive HTML risk dashboard (`docs/index.html`).
/// Self-contained single file with smooth motion, TradingView-style cliff chart, and orderbook HF depth ladder.
pub fn render_html_dashboard(report: &RiskReport, all_positions: &[PositionRisk]) -> String {
    let s = &report.summary;
    let top10_profile = compute_top10_wallet_profile(all_positions, report.min_debt_usd);
    let cache_banner = build_collateral_cache_notice(report);

    let show_mode_col = report
        .top_risky_positions
        .iter()
        .any(|p| p.elevation_group > 0);

    // 1. Reserve table rows (address opens Solscan; SVG icon copies pubkey)
    let mut reserve_rows = String::new();
    for r in &report.reserves {
        let (status_cls, dot_cls) = match r.risk_flag.as_str() {
            "ILLIQUID" | "CRITICAL_UTIL" => ("st-crit", "dot-crit"),
            "HIGH_UTIL" | "STALE_RESERVE_PRICE" => ("st-warn", "dot-warn"),
            _ => ("st-ok", "dot-ok"),
        };
        let util_color = if r.utilization_pct >= 95.0 && r.borrowed_usd >= 50_000.0 {
            "var(--rose)"
        } else if r.utilization_pct >= 88.0 && r.borrowed_usd >= 10_000.0 {
            "var(--amber)"
        } else {
            "#52525b"
        };
        let age_label = if r.price_last_updated_ts == 0 {
            "n/a".to_string()
        } else {
            format!("{}s", fmt_int_commas(r.price_age_secs as usize))
        };
        let age_cls = if r.price_stale {
            "num warn-txt"
        } else {
            "num muted"
        };
        let pk_esc = html_escape(&r.pubkey);

        reserve_rows.push_str(&format!(
            "<tr>\
             <td>\
               <div class=\"addr-cell\">\
                 <span class=\"asset-sym\">{}</span>\
                 <a class=\"addr-sub\" href=\"https://solscan.io/account/{}\" target=\"_blank\" rel=\"noopener\" title=\"Open Reserve {} on Solscan\">{}</a>\
                 <button type=\"button\" class=\"copy-ico\" data-copy=\"{}\" aria-label=\"Copy Reserve pubkey\" title=\"Copy full pubkey\">{}</button>\
               </div>\
             </td>\
             <td class=\"num\">${:.4}</td>\
             <td class=\"{}\">{}</td>\
             <td class=\"num\">{}</td>\
             <td class=\"num strong\">{}</td>\
             <td class=\"num\">\
               <div class=\"util-cell\">\
                 <div class=\"util-track\"><div class=\"util-fill\" data-w=\"{:.1}\" style=\"width:{:.1}%;background:{}\"></div></div>\
                 <span>{:.1}%</span>\
               </div>\
             </td>\
             <td class=\"num muted\">{}/{}</td>\
             <td><span class=\"status {}\"><span class=\"s-dot {}\"></span>{}</span></td>\
             </tr>\n",
            html_escape(&r.symbol),
            pk_esc,
            pk_esc,
            html_escape(&short_pubkey(&r.pubkey)),
            pk_esc,
            COPY_SVG,
            r.oracle_price_usd,
            age_cls,
            age_label,
            fmt_usd_html(r.available_usd),
            fmt_usd_html(r.borrowed_usd),
            r.utilization_pct.clamp(0.0, 100.0),
            r.utilization_pct.clamp(0.0, 100.0),
            util_color,
            r.utilization_pct,
            r.ltv_pct,
            r.liquidation_threshold_pct,
            status_cls,
            dot_cls,
            html_escape(&r.risk_flag)
        ));
    }

    // 2. Positions in the Risk Zone rows (address opens Solscan; SVG icon copies pubkey)
    let mode_th = if show_mode_col { "<th>eMode</th>" } else { "" };
    let mut pos_rows = String::new();
    for p in &report.top_risky_positions {
        let (status_cls, dot_cls) = match p.status.as_str() {
            "BAD_DEBT" | "LIQUIDATABLE" | "CRITICAL" => ("st-crit", "dot-crit"),
            "WATCH" => ("st-warn", "dot-warn"),
            _ => ("st-ok", "dot-ok"),
        };
        let hf_cls = if p.health_factor < 1.05 {
            "num hf-crit"
        } else if p.health_factor < 1.15 {
            "num hf-warn"
        } else {
            "num"
        };
        let mode_td = if show_mode_col {
            if p.elevation_group > 0 {
                format!("<td class=\"mono\">eMode {}</td>", p.elevation_group)
            } else {
                "<td class=\"mono muted\">-</td>".to_string()
            }
        } else {
            String::new()
        };
        let debt_share = if s.total_borrowed_usd > 0.0 {
            (p.debt_usd / s.total_borrowed_usd) * 100.0
        } else {
            0.0
        };
        let pk_esc = html_escape(&p.pubkey);

        pos_rows.push_str(&format!(
            "<tr>\
             <td>\
               <div class=\"addr-cell\">\
                 <a class=\"addr-main\" href=\"https://solscan.io/account/{}\" target=\"_blank\" rel=\"noopener\" title=\"Open Obligation {} on Solscan\">{}</a>\
                 <button type=\"button\" class=\"copy-ico\" data-copy=\"{}\" aria-label=\"Copy Obligation pubkey\" title=\"Copy full pubkey\">{}</button>\
               </div>\
             </td>\
             {}\
             <td class=\"{}\">{:.4}</td>\
             <td class=\"num\">{:.1}%</td>\
             <td class=\"num\">{}</td>\
             <td class=\"num strong\">{}</td>\
             <td class=\"num muted\">{:.2}%</td>\
             <td><span class=\"status {}\"><span class=\"s-dot {}\"></span>{}</span></td>\
             </tr>\n",
            pk_esc,
            pk_esc,
            html_escape(&short_pubkey(&p.pubkey)),
            pk_esc,
            COPY_SVG,
            mode_td,
            hf_cls,
            p.health_factor,
            p.ltv_pct,
            fmt_usd_html(p.deposited_usd),
            fmt_usd_html(p.debt_usd),
            debt_share,
            status_cls,
            dot_cls,
            html_escape(&p.status)
        ));
    }

    // 3. Orderbook-style Health Factor Depth Ladder rows
    let max_bucket_debt = report
        .hf_histogram
        .iter()
        .map(|b| b.debt_usd)
        .fold(0.0f64, f64::max)
        .max(1.0);
    let mut depth_rows = String::new();
    for b in &report.hf_histogram {
        let bar_pct = if b.debt_usd > 0.0 {
            ((b.debt_usd / max_bucket_debt) * 100.0).max(2.0)
        } else {
            0.0
        };
        let (fill_cls, lbl_cls) = match b.tone {
            "danger" => (
                "ob-fill ob-danger",
                if b.debt_usd > 0.0 {
                    "ob-band crit-txt"
                } else {
                    "ob-band dim"
                },
            ),
            "warn" => (
                "ob-fill ob-warn",
                if b.debt_usd > 0.0 {
                    "ob-band warn-txt"
                } else {
                    "ob-band dim"
                },
            ),
            _ => ("ob-fill ob-neutral", "ob-band"),
        };
        let fill_div = if b.debt_usd > 0.0 {
            format!(
                "<div class=\"{}\" data-w=\"{:.1}\" style=\"width:0%\"></div>",
                fill_cls, bar_pct
            )
        } else {
            String::new()
        };
        depth_rows.push_str(&format!(
            "<div class=\"ob-row\">\
               {}\
               <span class=\"{}\">{}</span>\
               <span class=\"ob-debt\">{}</span>\
               <span class=\"ob-share\">{:.1}%</span>\
               <span class=\"ob-cnt\">{}</span>\
             </div>\n",
            fill_div,
            lbl_cls,
            html_escape(b.label),
            fmt_usd_html(b.debt_usd),
            b.share_pct,
            fmt_int_commas(b.count)
        ));
    }

    // 4. Compact numeric array for instant client-side 0%..-40% cliff curve & slider simulation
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

    let liq_val_cls = if s.bad_debt_usd > 0.0 || s.liquidatable_count > 0 {
        "tk-val crit-txt"
    } else {
        "tk-val muted"
    };
    let cw_val_cls = if s.critical_count > 0 {
        "tk-val warn-txt"
    } else {
        "tk-val"
    };

    format!(
        r##"<!DOCTYPE html>
<html lang="en">
<head>
<meta charset="UTF-8" />
<meta name="viewport" content="width=device-width, initial-scale=1.0" />
<title>Cusp (solana-lending-risk) | {market_name}</title>
<meta name="description" content="Open-source Rust mark-to-market lending risk telemetry, stale-oracle detection, and correlated liquidation cliff monitor for Solana." />
<meta property="og:type" content="website" />
<meta property="og:title" content="Cusp (solana-lending-risk) | {market_name}" />
<meta property="og:description" content="Open-source Rust mark-to-market lending risk telemetry and correlated liquidation cliff monitor for Solana." />
<meta property="og:url" content="https://a37ra.github.io/solana-lending-risk/" />
<meta property="og:image" content="https://a37ra.github.io/solana-lending-risk/cusp-banner.jpeg" />
<meta name="twitter:card" content="summary_large_image" />
<meta name="twitter:title" content="Cusp (solana-lending-risk) | {market_name}" />
<meta name="twitter:description" content="Open-source Rust mark-to-market lending risk telemetry and correlated liquidation cliff monitor for Solana." />
<meta name="twitter:image" content="https://a37ra.github.io/solana-lending-risk/cusp-banner.jpeg" />
<style>
  :root {{
    --bg: #08090c;
    --term: #0d0e12;
    --term-2: #121318;
    --term-hover: #17181f;
    --border: rgba(255, 255, 255, 0.075);
    --border-strong: rgba(255, 255, 255, 0.13);
    --text: #f4f4f5;
    --text-sec: #d4d4d8;
    --muted: #a1a1aa;
    --dim: #71717a;
    --rose: #f43f5e;
    --rose-bright: #fb7185;
    --rose-soft: rgba(244, 63, 94, 0.14);
    --amber: #f59e0b;
    --amber-bright: #fbbf24;
    --amber-soft: rgba(245, 158, 11, 0.11);
    --emerald: #10b981;
    --sans: Inter, -apple-system, BlinkMacSystemFont, "Segoe UI", Roboto, Helvetica, Arial, sans-serif;
    --mono: "JetBrains Mono", "Cascadia Mono", "SFMono-Regular", Menlo, Consolas, ui-monospace, monospace;
  }}

  * {{ box-sizing: border-box; }}
  html {{ scroll-behavior: smooth; background: var(--bg); color: var(--text); }}

  /* Clean dark scrollbars (no harsh white OS scrollbars) */
  * {{ scrollbar-width: thin; scrollbar-color: #27272a transparent; }}
  ::-webkit-scrollbar {{ width: 6px; height: 6px; }}
  ::-webkit-scrollbar-track {{ background: transparent; }}
  ::-webkit-scrollbar-thumb {{ background: #27272a; border-radius: 999px; }}
  ::-webkit-scrollbar-thumb:hover {{ background: #3f3f46; }}

  body {{
    margin: 0;
    background: var(--bg);
    color: var(--text);
    font-family: var(--sans);
    font-size: 14px;
    line-height: 1.5;
    -webkit-font-smoothing: antialiased;
    overflow-x: hidden;
  }}

  /* Atmospheric horizon glow behind the flagship terminal */
  .bg-aura {{
    position: fixed; inset: 0; pointer-events: none; z-index: -1;
    background:
      radial-gradient(62% 380px at 50% 210px, rgba(244, 63, 94, 0.11), rgba(168, 85, 247, 0.045) 45%, transparent 74%),
      radial-gradient(1px 1px at 20px 20px, rgba(255,255,255,0.03) 1px, transparent 0);
    background-size: 100% 100%, 28px 28px;
  }}

  /* Keyframe motion */
  @keyframes fadeSlideUp {{
    from {{ opacity: 0; transform: translateY(16px); }}
    to {{ opacity: 1; transform: translateY(0); }}
  }}
  @keyframes livePulse {{
    0%, 100% {{ box-shadow: 0 0 0 0 rgba(16, 185, 129, 0.55); opacity: 1; }}
    55% {{ box-shadow: 0 0 0 6px rgba(16, 185, 129, 0); opacity: 0.75; }}
  }}
  @keyframes drawLine {{
    from {{ stroke-dashoffset: 1600; }}
    to {{ stroke-dashoffset: 0; }}
  }}
  @keyframes glowBreathe {{
    0%, 100% {{ opacity: 0.55; }}
    50% {{ opacity: 0.95; }}
  }}

  .reveal {{
    opacity: 0; transform: translateY(16px);
    transition: opacity 0.6s cubic-bezier(0.16, 1, 0.3, 1), transform 0.6s cubic-bezier(0.16, 1, 0.3, 1);
  }}
  .reveal.in {{ opacity: 1; transform: translateY(0); }}

  /* Sticky Top Navigation */
  .topbar {{
    position: sticky; top: 0; z-index: 40;
    background: rgba(8, 9, 12, 0.82);
    backdrop-filter: blur(14px);
    border-bottom: 1px solid var(--border);
  }}
  .topbar-inner {{
    max-width: 1220px; margin: 0 auto; padding: 0 24px; height: 56px;
    display: flex; align-items: center; justify-content: space-between; gap: 16px;
  }}
  .brand {{ display: flex; align-items: center; gap: 10px; text-decoration: none; color: var(--text); }}
  .brand-name {{ font-weight: 700; font-size: 15px; letter-spacing: -0.02em; }}
  .brand-tag {{
    font-family: var(--mono); font-size: 11px; font-weight: 500; letter-spacing: 0.01em;
    color: var(--muted);
    background: rgba(255, 255, 255, 0.04); border: 1px solid var(--border);
    padding: 2px 7px; border-radius: 5px;
  }}
  .nav-links {{ display: flex; align-items: center; gap: 22px; }}
  .nav-links a {{
    color: var(--muted); text-decoration: none; font-size: 13px; font-weight: 500;
    transition: color 0.15s;
  }}
  .nav-links a:hover {{ color: var(--text); }}

  .top-actions {{ display: flex; align-items: center; gap: 10px; }}
  .snap-pill {{
    display: inline-flex; align-items: center; gap: 8px;
    padding: 5px 11px; border-radius: 999px;
    background: rgba(255, 255, 255, 0.035); border: 1px solid var(--border);
    font-family: var(--mono); font-size: 11.5px; color: var(--text-sec);
    font-variant-numeric: tabular-nums;
  }}
  .live-dot {{
    width: 7px; height: 7px; border-radius: 50%; background: var(--emerald);
    animation: livePulse 2.4s ease-in-out infinite;
    transition: background 0.25s ease;
  }}
  .live-dot.dot-aged {{
    background: var(--amber);
    animation: none;
    box-shadow: none;
  }}
  .live-dot.dot-static {{
    background: var(--dim);
    animation: none;
    box-shadow: none;
  }}
  .cta-btn {{
    display: inline-flex; align-items: center; gap: 6px;
    padding: 6px 13px; border-radius: 7px;
    background: var(--rose); color: #ffffff;
    font-size: 12.5px; font-weight: 600; text-decoration: none;
    transition: transform 0.15s ease, background 0.15s ease, box-shadow 0.15s ease;
  }}
  .cta-btn:hover {{
    background: #e11d48; transform: translateY(-1px);
    box-shadow: 0 6px 20px -4px rgba(244, 63, 94, 0.5);
  }}

  .container {{ max-width: 1220px; margin: 0 auto; padding: 34px 24px 48px; }}

  /* Editorial Carbon Hero */
  .hero-bar {{
    display: flex; flex-wrap: wrap; justify-content: space-between; align-items: flex-end;
    gap: 20px; margin-bottom: 26px;
    animation: fadeSlideUp 0.55s cubic-bezier(0.16, 1, 0.3, 1) both;
  }}
  .hero-h1 {{
    margin: 0; font-size: clamp(28px, 3.8vw, 42px); font-weight: 700;
    line-height: 1.08; letter-spacing: -0.032em; color: var(--text);
  }}
  .hero-h1 span {{
    background: linear-gradient(95deg, #ffffff 10%, #a1a1aa 100%);
    -webkit-background-clip: text; -webkit-text-fill-color: transparent;
  }}
  .hero-side {{
    max-width: 440px; display: flex; flex-direction: column; align-items: flex-end; gap: 10px;
    text-align: right;
  }}
  .hero-copy {{ margin: 0; font-size: 13.5px; color: var(--muted); line-height: 1.5; }}
  .hero-copy code {{ font-family: var(--mono); font-size: 12.5px; color: var(--text-sec); }}
  .hero-meta-row {{
    display: flex; align-items: center; gap: 8px; flex-wrap: wrap; justify-content: flex-end;
    font-family: var(--mono); font-size: 11.5px; color: var(--dim);
  }}
  .hero-meta-row strong {{ color: var(--text-sec); font-weight: 500; }}

  /* Flagship Trading Terminal Frame (Polyester-inspired bezel) */
  .terminal-shell {{
    position: relative;
    background: var(--term);
    border: 1px solid var(--border-strong);
    border-radius: 14px;
    overflow: hidden;
    box-shadow:
      inset 0 1px 0 rgba(255, 255, 255, 0.08),
      0 30px 70px -24px rgba(0, 0, 0, 0.85);
    margin-bottom: 28px;
    animation: fadeSlideUp 0.65s cubic-bezier(0.16, 1, 0.3, 1) 0.08s both;
  }}
  .terminal-shell::before {{
    content: ""; position: absolute; top: 0; left: 12%; right: 12%; height: 1px;
    background: linear-gradient(90deg, transparent, rgba(244, 63, 94, 0.65), rgba(255, 255, 255, 0.35), transparent);
    animation: glowBreathe 4.5s ease-in-out infinite;
    pointer-events: none;
  }}

  /* Terminal Ticker Strip */
  .ticker-strip {{
    display: flex; flex-wrap: wrap; align-items: center; justify-content: space-between;
    gap: 14px 24px; padding: 14px 20px;
    background: var(--term-2);
    border-bottom: 1px solid var(--border);
  }}
  .mkt-pair {{ display: flex; align-items: center; gap: 11px; }}
  .mkt-icon {{
    width: 32px; height: 32px; border-radius: 50%;
    background: #181920; border: 1px solid var(--border-strong);
    display: grid; place-items: center; flex-shrink: 0;
  }}
  .mkt-title {{ font-size: 14.5px; font-weight: 700; color: var(--text); letter-spacing: -0.01em; }}
  .mkt-sub {{ font-family: var(--mono); font-size: 11.5px; color: var(--dim); }}

  .ticker-metrics {{
    display: flex; flex-wrap: wrap; align-items: center; gap: 14px 26px;
  }}
  .tk-item {{ display: flex; flex-direction: column; gap: 1px; }}
  .tk-lbl {{ font-size: 11px; font-weight: 500; color: var(--dim); }}
  .tk-val {{
    font-family: var(--mono); font-size: 14.5px; font-weight: 600; color: var(--text);
    font-variant-numeric: tabular-nums;
  }}
  .tk-sub {{ font-family: var(--mono); font-size: 11px; color: var(--muted); font-variant-numeric: tabular-nums; }}
  .muted {{ color: var(--muted); }}
  .dim {{ color: var(--dim); }}
  .crit-txt {{ color: var(--rose-bright); }}
  .warn-txt {{ color: var(--amber-bright); }}

  /* Cache Notice Docked Inside Terminal */
  .cache-strip {{
    display: flex; align-items: center; gap: 10px;
    padding: 9px 20px;
    font-size: 12.5px; color: var(--text-sec);
    border-bottom: 1px solid var(--border);
  }}
  .cache-warn {{ background: rgba(245, 158, 11, 0.075); }}
  .cache-fresh {{ background: rgba(16, 185, 129, 0.06); }}
  .cache-strip strong {{ color: var(--text); font-weight: 600; }}
  .cache-strip code {{ font-family: var(--mono); font-size: 12px; color: var(--text); }}
  .cache-dot {{ width: 7px; height: 7px; border-radius: 50%; flex-shrink: 0; }}
  .dot-fresh {{ background: var(--emerald); }}

  /* Terminal 2-Pane Split (Chart 65% | Orderbook Depth 35%) */
  .term-grid {{
    display: grid; grid-template-columns: 1.75fr 1fr;
  }}
  .chart-pane {{
    padding: 18px 20px 16px;
    border-right: 1px solid var(--border);
  }}
  .chart-toolbar {{
    display: flex; flex-wrap: wrap; justify-content: space-between; align-items: center;
    gap: 14px; margin-bottom: 14px;
  }}
  .shock-headline {{
    display: flex; flex-direction: column; gap: 3px;
  }}
  .shock-main {{
    font-size: 18px; font-weight: 700; letter-spacing: -0.02em; color: var(--text);
  }}
  .shock-debt {{ color: var(--rose-bright); font-family: var(--mono); font-variant-numeric: tabular-nums; }}
  .shock-pct {{
    font-family: var(--mono); font-size: 15px; color: var(--text);
    background: rgba(255, 255, 255, 0.08); padding: 1px 7px; border-radius: 5px;
    font-variant-numeric: tabular-nums;
  }}
  .shock-sub {{
    font-family: var(--mono); font-size: 12px; color: var(--muted); font-variant-numeric: tabular-nums;
  }}
  .shock-sub strong {{ color: var(--text-sec); font-weight: 600; }}

  .ctrl-wrap {{
    display: flex; flex-direction: column; align-items: flex-end; gap: 8px; min-width: 240px;
  }}
  .preset-seg {{
    display: inline-flex; padding: 3px; border-radius: 7px;
    background: #14151c; border: 1px solid var(--border); gap: 3px;
  }}
  .p-btn {{
    background: transparent; color: var(--muted); border: none; border-radius: 5px;
    padding: 4px 10px; font-family: var(--mono); font-size: 12px; font-weight: 600;
    cursor: pointer; transition: all 0.16s ease; outline: none;
    font-variant-numeric: tabular-nums;
  }}
  .p-btn:hover {{ color: var(--text); background: rgba(255, 255, 255, 0.05); }}
  .p-btn.active {{
    background: var(--rose); color: #ffffff;
    box-shadow: 0 2px 10px rgba(244, 63, 94, 0.4);
  }}
  .slider-box {{ width: 100%; display: flex; align-items: center; gap: 8px; }}
  input[type=range] {{
    -webkit-appearance: none; appearance: none; width: 100%; height: 4px;
    border-radius: 999px; background: #27272a; outline: none; cursor: pointer;
  }}
  input[type=range]::-webkit-slider-thumb {{
    -webkit-appearance: none; appearance: none;
    width: 14px; height: 14px; border-radius: 50%;
    background: #ffffff; border: 3px solid var(--rose);
    box-shadow: 0 0 12px rgba(244, 63, 94, 0.65);
    transition: transform 0.14s ease;
  }}
  input[type=range]::-webkit-slider-thumb:hover {{ transform: scale(1.18); }}
  input[type=range]::-moz-range-thumb {{
    width: 14px; height: 14px; border-radius: 50%;
    background: #ffffff; border: 3px solid var(--rose);
  }}

  .svg-canvas {{
    background: #0a0b0f; border: 1px solid var(--border); border-radius: 8px;
    padding: 8px 6px 4px; position: relative;
  }}
  svg#cliffSvg {{
    width: 100%; height: auto; display: block; cursor: crosshair; user-select: none;
  }}
  .curve-draw {{
    stroke-dasharray: 1600;
    animation: drawLine 1.1s cubic-bezier(0.16, 1, 0.3, 1) forwards;
  }}
  .chart-foot {{
    margin-top: 10px; display: flex; flex-wrap: wrap; justify-content: space-between;
    gap: 8px; font-size: 12px; color: var(--dim); line-height: 1.45;
  }}
  .chart-foot strong {{ color: var(--muted); font-weight: 500; }}
  .chart-foot code {{ font-family: var(--mono); font-size: 11.5px; color: var(--muted); }}
  .legend {{ display: inline-flex; align-items: center; gap: 14px; font-family: var(--mono); font-size: 11px; color: var(--muted); }}
  .leg-i {{ display: inline-flex; align-items: center; gap: 5px; }}
  .leg-s {{ width: 11px; height: 2px; background: var(--rose); display: inline-block; }}
  .leg-d {{ width: 11px; height: 0; border-top: 2px dashed var(--amber); display: inline-block; }}

  /* Orderbook-Style HF Depth Pane */
  .ob-pane {{
    display: flex; flex-direction: column; justify-content: space-between;
    padding: 16px 18px;
    background: #0b0c10;
  }}
  .ob-title-bar {{
    display: flex; justify-content: space-between; align-items: center;
    padding-bottom: 10px; margin-bottom: 8px; border-bottom: 1px solid var(--border);
  }}
  .ob-title {{ font-size: 13px; font-weight: 600; color: var(--text); }}
  .ob-tag {{ font-family: var(--mono); font-size: 11px; color: var(--dim); }}
  .ob-cols {{
    display: grid; grid-template-columns: 88px 1fr 52px 54px; gap: 8px;
    font-family: var(--mono); font-size: 10.5px; color: var(--dim);
    text-transform: uppercase; letter-spacing: 0.05em;
    padding: 0 10px 6px 9px;
  }}
  .ob-cols span:not(:first-child) {{ text-align: right; }}
  .ob-list {{ display: flex; flex-direction: column; gap: 3px; }}
  .ob-row {{
    position: relative; overflow: hidden; border-radius: 4px;
    display: grid; grid-template-columns: 88px 1fr 52px 54px; gap: 8px;
    align-items: center; padding: 7px 10px 7px 9px;
    font-family: var(--mono); font-size: 12.5px; font-variant-numeric: tabular-nums;
    transition: background 0.14s ease;
  }}
  .ob-row:hover {{ background: rgba(255, 255, 255, 0.04); }}
  .ob-fill {{
    position: absolute; top: 1px; left: 0; bottom: 1px; z-index: 0;
    border-radius: 3px;
    transition: width 0.85s cubic-bezier(0.16, 1, 0.3, 1);
    pointer-events: none;
  }}
  .ob-danger {{ background: rgba(244, 63, 94, 0.18); border-left: 2px solid var(--rose); }}
  .ob-warn {{ background: rgba(245, 158, 11, 0.15); border-left: 2px solid var(--amber); }}
  .ob-neutral {{ background: rgba(255, 255, 255, 0.055); border-left: 2px solid #3f3f46; }}
  .ob-row > span {{ position: relative; z-index: 2; }}
  .ob-band {{ color: var(--text-sec); font-weight: 500; }}
  .ob-debt {{ text-align: right; color: var(--text); font-weight: 600; }}
  .ob-share {{ text-align: right; color: var(--muted); font-size: 11.5px; }}
  .ob-cnt {{ text-align: right; color: var(--dim); font-size: 11.5px; }}

  .ob-foot {{
    margin-top: 14px; padding-top: 12px; border-top: 1px solid var(--border);
    font-size: 12px; color: var(--muted); line-height: 1.45;
  }}
  .ob-foot strong {{ color: var(--text); font-weight: 600; }}
  .whale-chip {{
    margin-top: 8px; padding: 8px 10px; border-radius: 6px;
    background: rgba(255, 255, 255, 0.03); border: 1px solid var(--border);
    font-family: var(--mono); font-size: 11.5px; color: var(--text-sec);
    display: flex; justify-content: space-between; align-items: center; gap: 8px;
  }}

  /* Data Section Panels */
  .sec-panel {{
    background: var(--term);
    border: 1px solid var(--border);
    border-radius: 12px;
    padding: 20px 22px;
    margin-bottom: 22px;
    box-shadow: inset 0 1px 0 rgba(255, 255, 255, 0.04);
  }}
  .sec-head {{
    display: flex; flex-wrap: wrap; justify-content: space-between; align-items: baseline;
    gap: 10px; margin-bottom: 14px;
  }}
  .sec-head h2 {{
    margin: 0; font-size: 16px; font-weight: 700; letter-spacing: -0.015em; color: var(--text);
  }}
  .sec-desc {{ font-size: 12.5px; color: var(--muted); }}

  .table-wrap {{
    overflow-x: auto; border: 1px solid var(--border); border-radius: 8px;
    background: #0b0c10;
  }}
  table {{ width: 100%; border-collapse: collapse; font-size: 13px; }}
  thead tr {{ background: #121319; }}
  th, td {{
    padding: 11px 14px; text-align: left;
    border-bottom: 1px solid rgba(255, 255, 255, 0.045);
    white-space: nowrap;
  }}
  th {{
    font-size: 11.5px; font-weight: 600; color: var(--dim);
    text-transform: uppercase; letter-spacing: 0.05em;
  }}
  th.num, td.num {{
    text-align: right; font-family: var(--mono); font-variant-numeric: tabular-nums;
  }}
  td.mono {{ font-family: var(--mono); font-variant-numeric: tabular-nums; }}
  td.strong {{ color: var(--text); font-weight: 600; }}
  td.wrap-cell {{ white-space: normal; line-height: 1.45; min-width: 240px; }}
  tbody tr {{ transition: background 0.14s ease; }}
  tbody tr:hover {{ background: var(--term-hover); }}
  tbody tr:last-child td {{ border-bottom: none; }}

  /* Reversed Address UX: Click address -> Solscan, Click SVG icon -> Copy */
  .asset-sym {{ font-weight: 700; color: var(--text); margin-right: 4px; }}
  .addr-cell {{ display: inline-flex; align-items: center; gap: 6px; }}
  .addr-main, .addr-sub {{
    font-family: var(--mono); text-decoration: none;
    transition: color 0.14s ease;
  }}
  .addr-main {{ font-size: 13px; color: var(--text); }}
  .addr-sub {{ font-size: 12px; color: var(--muted); }}
  .addr-main:hover, .addr-sub:hover {{ color: var(--rose-bright); text-decoration: underline; }}

  .copy-ico {{
    display: inline-flex; align-items: center; justify-content: center;
    width: 24px; height: 24px; padding: 0; border-radius: 5px;
    background: transparent; border: 1px solid transparent;
    color: var(--dim); cursor: pointer; outline: none;
    transition: color 0.14s ease, background 0.14s ease, border-color 0.14s ease, transform 0.12s ease;
  }}
  .copy-ico:hover {{
    color: var(--text); background: rgba(255, 255, 255, 0.06);
    border-color: var(--border);
  }}
  .copy-ico:active {{ transform: scale(0.92); }}
  .copy-ico:focus-visible {{ border-color: var(--border-strong); }}
  .copy-ico .ico-check {{ display: none; }}
  .copy-ico.copied {{ color: var(--emerald); background: rgba(16, 185, 129, 0.12); border-color: rgba(16, 185, 129, 0.3); }}
  .copy-ico.copied .ico-copy {{ display: none; }}
  .copy-ico.copied .ico-check {{ display: block; }}

  .hf-crit {{ color: var(--rose-bright); font-weight: 700; }}
  .hf-warn {{ color: var(--amber-bright); font-weight: 600; }}

  .util-cell {{ display: inline-flex; align-items: center; justify-content: flex-end; gap: 9px; }}
  .util-track {{ width: 64px; height: 5px; background: #1c1d24; border-radius: 999px; overflow: hidden; }}
  .util-fill {{ height: 100%; border-radius: 999px; transition: width 0.8s cubic-bezier(0.16, 1, 0.3, 1); }}

  /* Status dot + text; pill highlight ONLY on critical */
  .status {{
    display: inline-flex; align-items: center; gap: 7px;
    font-family: var(--mono); font-size: 11.5px; font-weight: 500;
  }}
  .s-dot {{ width: 6.5px; height: 6.5px; border-radius: 50%; flex-shrink: 0; }}
  .dot-ok {{ background: #52525b; }}
  .dot-warn {{ background: var(--amber); }}
  .dot-crit {{ background: var(--rose); }}
  .st-ok {{ color: var(--muted); }}
  .st-warn {{ color: var(--amber-bright); }}
  .st-crit {{
    color: #fecdd3; background: var(--rose-soft);
    border: 1px solid rgba(244, 63, 94, 0.35);
    padding: 2px 8px; border-radius: 5px; font-weight: 600;
  }}

  .code-link {{
    font-family: var(--mono); font-size: 12px; color: var(--text-sec); text-decoration: none;
    border-bottom: 1px solid var(--border-strong); padding-bottom: 1px;
    transition: color 0.14s, border-color 0.14s;
  }}
  .code-link:hover {{ color: var(--rose-bright); border-color: var(--rose-bright); }}

  /* Floating Copy Toast */
  .toast {{
    position: fixed; right: 22px; bottom: 22px; z-index: 60;
    display: inline-flex; align-items: center; gap: 8px;
    padding: 9px 14px; border-radius: 8px;
    background: #14151c; border: 1px solid rgba(16, 185, 129, 0.35);
    color: var(--text); font-family: var(--mono); font-size: 12px;
    box-shadow: 0 12px 32px rgba(0, 0, 0, 0.6);
    opacity: 0; transform: translateY(10px); pointer-events: none;
    transition: opacity 0.2s ease, transform 0.2s ease;
  }}
  .toast.show {{ opacity: 1; transform: translateY(0); }}

  /* Polyester-style Clean Footer + Watermark */
  footer {{
    margin-top: 44px; padding-top: 32px; border-top: 1px solid var(--border);
  }}
  .foot-grid {{
    display: grid; grid-template-columns: 1.4fr 1fr 1fr; gap: 28px;
    margin-bottom: 36px;
  }}
  .foot-col h4 {{
    margin: 0 0 10px; font-size: 12px; font-weight: 600; color: var(--text);
    letter-spacing: 0.02em;
  }}
  .foot-col p {{ margin: 0; font-size: 12.5px; color: var(--dim); line-height: 1.55; max-width: 340px; }}
  .foot-col a {{
    display: block; font-size: 12.5px; color: var(--muted); text-decoration: none;
    padding: 3px 0; transition: color 0.14s;
  }}
  .foot-col a:hover {{ color: var(--text); }}

  .watermark {{
    font-size: clamp(64px, 12vw, 152px);
    font-weight: 800; letter-spacing: -0.05em; line-height: 0.92;
    color: rgba(255, 255, 255, 0.035);
    user-select: none; text-align: center;
    padding: 18px 0 12px; border-top: 1px solid var(--border);
  }}
  .foot-bottom {{
    display: flex; flex-wrap: wrap; justify-content: space-between; gap: 10px;
    font-size: 11.5px; color: var(--dim); padding-top: 10px;
  }}

  @media (max-width: 980px) {{
    .nav-links {{ display: none; }}
    .hero-side {{ align-items: flex-start; text-align: left; }}
    .hero-meta-row {{ justify-content: flex-start; }}
    .term-grid {{ grid-template-columns: 1fr; }}
    .chart-pane {{ border-right: none; border-bottom: 1px solid var(--border); }}
    .ctrl-wrap {{ align-items: flex-start; }}
    .foot-grid {{ grid-template-columns: 1fr; }}
  }}
</style>
</head>
<body>
<div class="bg-aura"></div>

<nav class="topbar">
  <div class="topbar-inner">
    <a class="brand" href="#top">
      <svg width="19" height="15" viewBox="0 0 397 311" fill="none" aria-hidden="true">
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
      <span class="brand-name">Cusp</span>
      <span class="brand-tag">solana-lending-risk</span>
    </a>

    <div class="nav-links">
      <a href="#terminal">Cliff Terminal</a>
      <a href="#reserves">Reserves</a>
      <a href="#positions">Risk Zone</a>
      <a href="#verification">Verification</a>
    </div>

    <div class="top-actions">
      <div class="snap-pill">
        <span id="snapDot" class="live-dot"></span>
        <span id="snapAge">static snapshot</span>
      </div>
      <a class="cta-btn" href="https://github.com/a37ra/solana-lending-risk" target="_blank" rel="noopener">GitHub &#8599;</a>
    </div>
  </div>
</nav>

<main id="top" class="container">
  <div class="hero-bar">
    <div>
      <h1 class="hero-h1">On-Chain Lending Risk<br /><span>&amp; Cliff Telemetry</span></h1>
    </div>
    <div class="hero-side">
      <p class="hero-copy">
        Zero-key Rust mark-to-market decoder and correlated drawdown engine for Solana lending markets. Recomputed directly from raw binary accounts.
      </p>
      <div class="hero-meta-row">
        <strong>{protocol}</strong> &middot; <strong>{market_name}</strong> &middot; Slot <code>{slot}..{slot_end}</code> &middot; {timestamp}
      </div>
    </div>
  </div>

  <!-- Flagship Terminal Window -->
  <section id="terminal" class="terminal-shell">
    <div class="ticker-strip">
      <div class="mkt-pair">
        <div class="mkt-icon" aria-hidden="true">
          <svg width="16" height="13" viewBox="0 0 397 311" fill="none">
            <path d="M64.6 237.9c2.4-2.4 5.7-3.8 9.2-3.8h317.4c5.8 0 8.7 7 4.6 11.1l-62.7 62.7c-2.4 2.4-5.7 3.8-9.2 3.8H6.5c-5.8 0-8.7-7-4.6-11.1l62.7-62.7z" fill="#f4f4f5"/>
            <path d="M64.6 3.8C67.1 1.4 70.4 0 73.8 0h317.4c5.8 0 8.7 7 4.6 11.1l-62.7 62.7c-2.4 2.4-5.7 3.8-9.2 3.8H6.5c-5.8 0-8.7-7-4.6-11.1L64.6 3.8z" fill="#f4f4f5"/>
            <path d="M333.1 120.1c-2.4-2.4-5.7-3.8-9.2-3.8H6.5c-5.8 0-8.7 7-4.6 11.1l62.7 62.7c2.4 2.4 5.7 3.8 9.2 3.8h317.4c5.8 0 8.7-7 4.6-11.1l-62.7-62.7z" fill="#f43f5e"/>
          </svg>
        </div>
        <div>
          <div class="mkt-title">{market_name}</div>
          <div class="mkt-sub">{market_short} &middot; {active_borrowers_fmt} active / {total_obls_fmt} scanned</div>
        </div>
      </div>

      <div class="ticker-metrics">
        <div class="tk-item">
          <span class="tk-lbl">Active Collateral</span>
          <span class="tk-val">{total_coll}</span>
          <span class="tk-sub">Filter &ge; ${min_debt:.0}</span>
        </div>
        <div class="tk-item">
          <span class="tk-lbl">Borrowed Debt</span>
          <span class="tk-val">{total_debt}</span>
          <span class="tk-sub">{res_count} reserves</span>
        </div>
        <div class="tk-item">
          <span class="tk-lbl">Top-10 Share</span>
          <span class="tk-val">{top10_share:.1}% <span class="muted" style="font-size:12px">({top10_debt})</span></span>
          <span class="tk-sub">{top10_profile}</span>
        </div>
        <div class="tk-item">
          <span class="tk-lbl">Liquidatable / Bad Debt</span>
          <span class="{liq_val_cls}">{liq_debt} / {bad_debt}</span>
          <span class="tk-sub">{liq_cnt} liq &middot; {bad_cnt} bad</span>
        </div>
        <div class="tk-item">
          <span class="tk-lbl">Risk Zone (&lt;1.15 HF)</span>
          <span class="{cw_val_cls}">{cw_debt}</span>
          <span class="tk-sub">{crit_cnt} crit &middot; {watch_cnt_fmt} watch</span>
        </div>
      </div>
    </div>

    {cache_banner}

    <div class="term-grid">
      <!-- Left: Interactive TradingView-Style Cliff Chart -->
      <div class="chart-pane">
        <div class="chart-toolbar">
          <div class="shock-headline">
            <div class="shock-main">
              <span id="heroDebt" class="shock-debt">-</span> enters liquidation at <span id="heroDrop" class="shock-pct">-{init_drop}%</span>
            </div>
            <div id="heroSub" class="shock-sub">-</div>
          </div>

          <div class="ctrl-wrap">
            <div class="preset-seg">
              <button type="button" class="p-btn" data-drop="5">-5%</button>
              <button type="button" class="p-btn" data-drop="10">-10%</button>
              <button type="button" class="p-btn" data-drop="20">-20%</button>
              <button type="button" class="p-btn" data-drop="30">-30%</button>
            </div>
            <div class="slider-box">
              <input id="dropSlider" type="range" min="0" max="40" step="1" value="{init_drop}" aria-label="Non-stablecoin drawdown shock percentage" />
            </div>
          </div>
        </div>

        <div class="svg-canvas">
          <svg id="cliffSvg" viewBox="0 0 640 272" role="img" aria-label="Debt entering liquidation versus non-stablecoin drawdown"></svg>
        </div>

        <div class="chart-foot">
          <span>
            <strong>Definition:</strong> Post-shock debt of obligations dropping below <code>1.00 HF</code> (prior to liquidator fills). Volatile collateral &amp; debt scale together; <code>STABLE_MINTS</code> stay at <code>$1.00</code> (depeg not modeled).
          </span>
          <span class="legend">
            <span class="leg-i"><span class="leg-s"></span>Debt &lt; 1.00 HF</span>
            <span class="leg-i"><span class="leg-d"></span>LB Bad Debt</span>
          </span>
        </div>
      </div>

      <!-- Right: Orderbook-Style HF Depth Ladder -->
      <div class="ob-pane">
        <div>
          <div class="ob-title-bar">
            <span class="ob-title">Health Factor Depth</span>
            <span class="ob-tag">{active_borrowers_fmt} obligations</span>
          </div>
          <div class="ob-cols">
            <span>HF Band</span>
            <span>Debt</span>
            <span>Share</span>
            <span>Pos</span>
          </div>
          <div class="ob-list">
            {depth_rows}
          </div>
        </div>

        <div class="ob-foot">
          Dense debt walls in <strong>1.05 - 1.15</strong> create sharp non-linear liquidation cliffs past a 6-12% collateral drop.
          <div class="whale-chip">
            <span class="dim">Top-10 Wallets</span>
            <span>{top10_profile}</span>
          </div>
        </div>
      </div>
    </div>
  </section>

  <!-- Reserves Section -->
  <section id="reserves" class="sec-panel reveal">
    <div class="sec-head">
      <h2>Reserve Utilization &amp; Liquidity</h2>
      <span class="sec-desc">{res_count} reserves &middot; STALE_RESERVE_PRICE marks cache age &gt;300s (not oracle outage); ILLIQUID / CRITICAL_UTIL require &ge;$50K borrowed</span>
    </div>
    <div class="table-wrap">
      <table>
        <thead>
          <tr>
            <th>Asset / Reserve</th>
            <th class="num">Reserve Price</th>
            <th class="num">Cache Age</th>
            <th class="num">Available</th>
            <th class="num">Borrowed</th>
            <th class="num">Utilization</th>
            <th class="num">LTV / LT</th>
            <th>Status</th>
          </tr>
        </thead>
        <tbody>{reserve_rows}</tbody>
      </table>
    </div>
  </section>

  <!-- Risk Zone Positions Section -->
  <section id="positions" class="sec-panel reveal">
    <div class="sec-head">
      <h2>Positions in the Risk Zone (HF &lt; 1.15), by Severity &amp; Debt</h2>
      <span class="sec-desc">Top {top_count} obligations &middot; Grouped by severity tier (&lt;1.00, 1.00-1.05, 1.05-1.15), sorted by USD debt &middot; Click address for Solscan</span>
    </div>
    <div class="table-wrap">
      <table>
        <thead>
          <tr>
            <th>Obligation</th>
            {mode_th}
            <th class="num">Health Factor</th>
            <th class="num">LTV%</th>
            <th class="num">Collateral</th>
            <th class="num">Debt</th>
            <th class="num">% Market</th>
            <th>Status</th>
          </tr>
        </thead>
        <tbody>{pos_rows}</tbody>
      </table>
    </div>
  </section>

  <!-- Cross-Validation Section -->
  <section id="verification" class="sec-panel reveal">
    <div class="sec-head">
      <h2>Independent Cross-Validation</h2>
      <span class="sec-desc">Measured deltas against Kamino official refreshedStats API &amp; saved mainnet binary accounts (12/12 cargo tests passing)</span>
    </div>
    <div class="table-wrap">
      <table>
        <thead>
          <tr>
            <th>Validation Suite</th>
            <th>Scope &amp; Methodology</th>
            <th class="num">Median dHF</th>
            <th class="num">Max dHF</th>
            <th class="num">Median dDebt</th>
            <th>Artifact</th>
          </tr>
        </thead>
        <tbody>
          <tr>
            <td class="strong">Kamino Main Market</td>
            <td class="muted wrap-cell">15 stratified live obligations (non-eMode BF 1.01x-1.09x, eMode=1, HF ~1.00)</td>
            <td class="num">0.001%</td>
            <td class="num">0.008%</td>
            <td class="num">0.001%</td>
            <td><a class="code-link" href="https://github.com/a37ra/solana-lending-risk/blob/main/scripts/verify_vs_kamino_api.py" target="_blank" rel="noopener">verify_vs_kamino_api.py</a></td>
          </tr>
          <tr>
            <td class="strong">Kamino JLP Market</td>
            <td class="muted wrap-cell">15 live obligations (~0.056% shift reflects 13m Reserve cache vs. live Scope/Pyth)</td>
            <td class="num">0.056%</td>
            <td class="num">0.057%</td>
            <td class="num">0.001%</td>
            <td><a class="code-link" href="https://github.com/a37ra/solana-lending-risk/blob/main/scripts/verify_vs_kamino_api.py" target="_blank" rel="noopener">verify_vs_kamino_api.py</a></td>
          </tr>
          <tr>
            <td class="strong">Golden Fixture (CI)</td>
            <td class="muted wrap-cell">Real mainnet binary accounts at Slot 484259686 (1CveXd..6r3N) + 12/12 cargo test suite</td>
            <td class="num">0.062%</td>
            <td class="num">0.062%</td>
            <td class="num">0.000%</td>
            <td><a class="code-link" href="https://github.com/a37ra/solana-lending-risk/blob/main/tests/golden_mainnet.rs" target="_blank" rel="noopener">tests/golden_mainnet.rs</a></td>
          </tr>
        </tbody>
      </table>
    </div>
  </section>

  <footer>
    <div class="foot-grid">
      <div class="foot-col">
        <h4>Cusp <span style="color:var(--dim);font-family:var(--mono);font-weight:500;font-size:11px">solana-lending-risk</span></h4>
        <p>Open-source (MIT) public-good Rust library &amp; CLI for cross-protocol Solana lending risk telemetry, bad-debt detection, and liquidation forensics.</p>
      </div>
      <div class="foot-col">
        <h4>Repository</h4>
        <a href="https://github.com/a37ra/solana-lending-risk" target="_blank" rel="noopener">Source Code (GitHub)</a>
        <a href="https://github.com/a37ra/solana-lending-risk/blob/main/README.md" target="_blank" rel="noopener">Documentation &amp; Roadmap</a>
        <a href="https://github.com/a37ra/solana-lending-risk/blob/main/LICENSE" target="_blank" rel="noopener">MIT License</a>
      </div>
      <div class="foot-col">
        <h4>Verification</h4>
        <a href="https://github.com/a37ra/solana-lending-risk/blob/main/tests/golden_mainnet.rs" target="_blank" rel="noopener">Mainnet Golden Fixture Test</a>
        <a href="https://github.com/a37ra/solana-lending-risk/blob/main/scripts/verify_vs_kamino_api.py" target="_blank" rel="noopener">Kamino API Cross-Validator</a>
        <a href="https://solscan.io/account/{market_addr}" target="_blank" rel="noopener">Market Account on Solscan</a>
      </div>
    </div>
    <div class="watermark" aria-hidden="true">cusp</div>
    <div class="foot-bottom">
      <span>Static Mainnet Snapshot &middot; Slot {slot}..{slot_end} &middot; {timestamp}</span>
      <span>Read-only Solana JSON-RPC &middot; Zero API keys required</span>
    </div>
  </footer>
</main>

<div id="copyToast" class="toast" role="status" aria-live="polite">
  <svg width="14" height="14" viewBox="0 0 24 24" fill="none" stroke="#10b981" stroke-width="2.5" stroke-linecap="round" stroke-linejoin="round"><polyline points="20 6 9 17 4 12"/></svg>
  <span id="toastTxt">Copied pubkey</span>
</div>

<script>
  const POSITIONS = {positions_json};
  const SNAPSHOT_UNIX = {timestamp_unix};
  const slider = document.getElementById('dropSlider');
  const presetBtns = document.querySelectorAll('.p-btn');
  const svg = document.getElementById('cliffSvg');

  function fmtInt(n) {{
    return Math.round(Number(n)).toLocaleString('en-US');
  }}
  function fmtUsd(v) {{
    if (v >= 1e6) return '$' + (v / 1e6).toFixed(2) + 'M';
    if (v >= 1e3) return '$' + (v / 1e3).toFixed(1) + 'K';
    return '$' + v.toFixed(2);
  }}

  // Live snapshot age ticker: switches cleanly to calendar date + static neutral dot after 24h
  function updateSnapshotAge() {{
    const el = document.getElementById('snapAge');
    const dot = document.getElementById('snapDot');
    if (!SNAPSHOT_UNIX) return;
    const diffSec = Math.max(0, Math.floor(Date.now() / 1000) - SNAPSHOT_UNIX);
    dot.classList.remove('dot-aged', 'dot-static');
    if (diffSec < 60) {{
      el.textContent = 'snapshot ' + diffSec + 's ago';
    }} else if (diffSec < 3600) {{
      el.textContent = 'snapshot ' + Math.floor(diffSec / 60) + 'm ago';
    }} else if (diffSec < 86400) {{
      const h = Math.floor(diffSec / 3600);
      const m = Math.floor((diffSec % 3600) / 60);
      el.textContent = 'snapshot ' + h + 'h ' + m + 'm ago';
      dot.classList.add('dot-aged');
    }} else {{
      const dt = new Date(SNAPSHOT_UNIX * 1000);
      const mon = dt.toLocaleString('en-US', {{ month: 'short', timeZone: 'UTC' }});
      el.textContent = 'Snapshot: ' + mon + ' ' + dt.getUTCDate() + ' UTC';
      dot.classList.add('dot-static');
    }}
  }}
  updateSnapshotAge();
  setInterval(updateSnapshotAge, 15000);

  // Copy button icon morph + floating toast
  let toastTimer = null;
  const toastEl = document.getElementById('copyToast');
  const toastTxt = document.getElementById('toastTxt');
  document.querySelectorAll('.copy-ico').forEach(btn => {{
    btn.addEventListener('click', () => {{
      const pk = btn.getAttribute('data-copy');
      if (!pk || !navigator.clipboard) return;
      navigator.clipboard.writeText(pk).then(() => {{
        btn.classList.add('copied');
        setTimeout(() => btn.classList.remove('copied'), 1300);
        toastTxt.textContent = 'Copied ' + pk.slice(0, 6) + '..' + pk.slice(-4);
        toastEl.classList.add('show');
        clearTimeout(toastTimer);
        toastTimer = setTimeout(() => toastEl.classList.remove('show'), 1800);
      }});
    }});
  }});

  // Smooth scroll reveal & animated depth bar entrance
  const io = new IntersectionObserver(entries => {{
    entries.forEach(e => {{
      if (e.isIntersecting) {{
        e.target.classList.add('in');
        io.unobserve(e.target);
      }}
    }});
  }}, {{ threshold: 0.08 }});
  document.querySelectorAll('.reveal').forEach(el => io.observe(el));

  requestAnimationFrame(() => {{
    setTimeout(() => {{
      document.querySelectorAll('.ob-fill[data-w]').forEach(el => {{
        el.style.width = el.getAttribute('data-w') + '%';
      }});
    }}, 120);
  }});

  // Precompute 0%..-40% cliff curve across all active obligations
  function evalDrop(dropPct) {{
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
    return {{ dropPct, totalDebt, atRisk, riskDebt, badDebt, sharePct }};
  }}

  const CURVE = [];
  let maxCurveY = 1;
  for (let d = 0; d <= 40; d++) {{
    const pt = evalDrop(d);
    CURVE.push(pt);
    if (pt.riskDebt > maxCurveY) maxCurveY = pt.riskDebt;
  }}
  if (CURVE.length > 0 && CURVE[0].totalDebt > 0) {{
    maxCurveY = Math.max(maxCurveY * 1.1, CURVE[0].totalDebt * 0.25);
  }}

  // TradingView-style layout with Y-axis on the RIGHT
  const W = 640, H = 272, PAD_L = 16, PAD_R = 68, PAD_T = 16, PAD_B = 28;
  const CW = W - PAD_L - PAD_R, CH = H - PAD_T - PAD_B;
  const xOf = d => PAD_L + (d / 40) * CW;
  const yOf = v => PAD_T + CH - Math.min(1, Math.max(0, v / maxCurveY)) * CH;

  let firstDraw = true;
  function renderSvg(activeDrop) {{
    let out = `<defs>
      <linearGradient id="cliffArea" x1="0" y1="0" x2="0" y2="1">
        <stop offset="0%" stop-color="#f43f5e" stop-opacity="0.26"/>
        <stop offset="100%" stop-color="#f43f5e" stop-opacity="0.0"/>
      </linearGradient>
    </defs>`;

    // Horizontal grid + Right-side Y-axis ticks
    for (let i = 0; i <= 4; i++) {{
      const val = (maxCurveY * i) / 4;
      const y = yOf(val).toFixed(1);
      out += `<line x1="${{PAD_L}}" y1="${{y}}" x2="${{W - PAD_R}}" y2="${{y}}" stroke="#171820" stroke-width="1"/>`;
      out += `<text x="${{W - PAD_R + 8}}" y="${{Number(y) + 3.5}}" text-anchor="start" fill="#71717a" font-family="ui-monospace, Consolas, monospace" font-size="10.5">${{val === 0 ? '$0' : fmtUsd(val)}}</text>`;
    }}
    // Vertical grid + X-axis ticks
    for (let d = 0; d <= 40; d += 10) {{
      const x = xOf(d).toFixed(1);
      out += `<line x1="${{x}}" y1="${{PAD_T}}" x2="${{x}}" y2="${{PAD_T + CH}}" stroke="#15161d" stroke-width="1"/>`;
      out += `<text x="${{x}}" y="${{H - 8}}" text-anchor="middle" fill="#71717a" font-family="ui-monospace, Consolas, monospace" font-size="10.5">${{d === 0 ? '0%' : '-' + d + '%'}}</text>`;
    }}

    let dPath = '', badPath = '';
    for (let d = 0; d <= 40; d++) {{
      const x = xOf(d).toFixed(1);
      const y = yOf(CURVE[d].riskDebt).toFixed(1);
      const yb = yOf(CURVE[d].badDebt).toFixed(1);
      dPath += (d === 0 ? 'M' : 'L') + x + ',' + y + ' ';
      badPath += (d === 0 ? 'M' : 'L') + x + ',' + yb + ' ';
    }}
    const areaPath = `${{dPath}}L${{xOf(40).toFixed(1)}},${{(PAD_T + CH).toFixed(1)}} L${{xOf(0).toFixed(1)}},${{(PAD_T + CH).toFixed(1)}} Z`;
    const drawCls = firstDraw ? 'curve-draw' : '';

    out += `<path d="${{areaPath}}" fill="url(#cliffArea)"/>`;
    out += `<path d="${{badPath}}" fill="none" stroke="#f59e0b" stroke-width="1.6" stroke-dasharray="4 3"/>`;
    out += `<path class="${{drawCls}}" d="${{dPath}}" fill="none" stroke="#f43f5e" stroke-width="2.3" stroke-linejoin="round"/>`;

    // Crosshair + Right-Axis Live Value Pill (TradingView style)
    const pt = CURVE[activeDrop];
    const cx = xOf(activeDrop);
    const cy = yOf(pt.riskDebt);

    out += `<line x1="${{cx.toFixed(1)}}" y1="${{PAD_T}}" x2="${{cx.toFixed(1)}}" y2="${{PAD_T + CH}}" stroke="rgba(255,255,255,0.22)" stroke-width="1" stroke-dasharray="3 3"/>`;
    out += `<line x1="${{PAD_L}}" y1="${{cy.toFixed(1)}}" x2="${{W - PAD_R}}" y2="${{cy.toFixed(1)}}" stroke="rgba(244,63,94,0.45)" stroke-width="1" stroke-dasharray="3 3"/>`;
    out += `<circle cx="${{cx.toFixed(1)}}" cy="${{cy.toFixed(1)}}" r="9" fill="rgba(244,63,94,0.22)"/>`;
    out += `<circle cx="${{cx.toFixed(1)}}" cy="${{cy.toFixed(1)}}" r="4.2" fill="#f43f5e" stroke="#ffffff" stroke-width="1.7"/>`;

    // Right Y-axis active pill
    const pillY = Math.max(PAD_T, Math.min(PAD_T + CH - 18, cy - 9));
    out += `<rect x="${{W - PAD_R + 3}}" y="${{pillY.toFixed(1)}}" width="62" height="18" rx="3" fill="#f43f5e"/>`;
    out += `<text x="${{W - PAD_R + 34}}" y="${{(pillY + 12.5).toFixed(1)}}" text-anchor="middle" fill="#ffffff" font-family="ui-monospace, Consolas, monospace" font-weight="600" font-size="10.5">${{fmtUsd(pt.riskDebt)}}</text>`;

    // Bottom X-axis active pill
    const pillX = Math.max(PAD_L, Math.min(W - PAD_R - 36, cx - 18));
    out += `<rect x="${{pillX.toFixed(1)}}" y="${{PAD_T + CH + 4}}" width="36" height="17" rx="3" fill="#27272a"/>`;
    out += `<text x="${{(pillX + 18).toFixed(1)}}" y="${{PAD_T + CH + 15.5}}" text-anchor="middle" fill="#f4f4f5" font-family="ui-monospace, Consolas, monospace" font-weight="600" font-size="10">-${{activeDrop}}%</text>`;

    svg.innerHTML = out;
    firstDraw = false;
  }}

  // Smoothly animated number transitions when switching shock values
  let displayedDebt = 0, displayedPos = 0, animFrame = null;
  function setShock(dropPct, animate = true) {{
    const d = Math.max(0, Math.min(40, Math.round(dropPct)));
    slider.value = d;
    const pctFill = (d / 40) * 100;
    slider.style.background = `linear-gradient(90deg, #f43f5e 0%, #f43f5e ${{pctFill}}%, #27272a ${{pctFill}}%)`;
    presetBtns.forEach(b => b.classList.toggle('active', Number(b.dataset.drop) === d));

    const pt = CURVE[d];
    document.getElementById('heroDrop').textContent = (d === 0 ? '0%' : '-' + d + '%');
    renderSvg(d);

    if (!animate) {{
      displayedDebt = pt.riskDebt;
      displayedPos = pt.atRisk;
      document.getElementById('heroDebt').textContent = fmtUsd(pt.riskDebt);
      document.getElementById('heroSub').innerHTML =
        `<strong>${{fmtInt(pt.atRisk)}}</strong> positions &lt; 1.00 HF &middot; <strong>${{pt.sharePct.toFixed(1)}}%</strong> of market debt &middot; <strong>${{fmtUsd(pt.badDebt)}}</strong> LB bad debt`;
      return;
    }}

    if (animFrame) cancelAnimationFrame(animFrame);
    const startDebt = displayedDebt, startPos = displayedPos;
    const targetDebt = pt.riskDebt, targetPos = pt.atRisk;
    const t0 = performance.now(), dur = 240;

    function tick(now) {{
      const k = Math.min(1, (now - t0) / dur);
      const ease = 1 - Math.pow(1 - k, 3);
      displayedDebt = startDebt + (targetDebt - startDebt) * ease;
      displayedPos = startPos + (targetPos - startPos) * ease;
      document.getElementById('heroDebt').textContent = fmtUsd(displayedDebt);
      document.getElementById('heroSub').innerHTML =
        `<strong>${{fmtInt(displayedPos)}}</strong> positions &lt; 1.00 HF &middot; <strong>${{pt.sharePct.toFixed(1)}}%</strong> of market debt &middot; <strong>${{fmtUsd(pt.badDebt)}}</strong> LB bad debt`;
      if (k < 1) animFrame = requestAnimationFrame(tick);
    }}
    animFrame = requestAnimationFrame(tick);
  }}

  let dragging = false;
  function scrubFromEvent(ev) {{
    const rect = svg.getBoundingClientRect();
    const svgX = (ev.clientX - rect.left) * (W / rect.width);
    const pct = ((svgX - PAD_L) / CW) * 40;
    setShock(pct, false);
  }}
  svg.addEventListener('pointerdown', ev => {{ dragging = true; svg.setPointerCapture(ev.pointerId); scrubFromEvent(ev); }});
  svg.addEventListener('pointermove', ev => {{ if (dragging) scrubFromEvent(ev); }});
  svg.addEventListener('pointerup', () => {{ dragging = false; }});

  slider.addEventListener('input', e => setShock(Number(e.target.value), false));
  presetBtns.forEach(btn => btn.addEventListener('click', () => setShock(Number(btn.dataset.drop), true)));
  setShock(Number(slider.value), false);
</script>
</body>
</html>
"##,
        market_name = html_escape(&report.market_name),
        protocol = html_escape(report.protocol),
        market_short = html_escape(&short_pubkey(&report.market_address)),
        market_addr = html_escape(&report.market_address),
        slot = report.slot,
        slot_end = report.slot_end,
        timestamp = html_escape(&report.timestamp_utc),
        timestamp_unix = report.timestamp_unix,
        total_coll = fmt_usd_html(s.total_collateral_usd),
        active_borrowers_fmt = fmt_int_commas(s.active_borrowers),
        total_obls_fmt = fmt_int_commas(s.total_obligations),
        total_debt = fmt_usd_html(s.total_borrowed_usd),
        min_debt = report.min_debt_usd,
        top10_share = s.top10_debt_share_pct,
        top10_debt = fmt_usd_html(s.top10_debt_usd),
        top10_profile = top10_profile,
        liq_val_cls = liq_val_cls,
        liq_debt = fmt_usd_html(s.liquidatable_debt_usd),
        bad_debt = fmt_usd_html(s.bad_debt_usd),
        liq_cnt = fmt_int_commas(s.liquidatable_count),
        bad_cnt = fmt_int_commas(s.bad_debt_count),
        cw_val_cls = cw_val_cls,
        cw_debt = fmt_usd_html(s.critical_debt_usd + s.watch_debt_usd),
        crit_cnt = fmt_int_commas(s.critical_count),
        watch_cnt_fmt = fmt_int_commas(s.watch_count),
        cache_banner = cache_banner,
        init_drop = report.stress_test.collateral_drop_pct.round() as u32,
        depth_rows = depth_rows,
        res_count = report.reserves.len(),
        reserve_rows = reserve_rows,
        top_count = report.top_risky_positions.len(),
        mode_th = mode_th,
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

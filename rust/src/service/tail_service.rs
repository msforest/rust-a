//! 尾盘买入服务编排：大盘一票否决 -> 候选池/雷区 -> L1 硬筛 -> Step4 尾盘强度 -> Markdown。
//! 每个数据源失败降级为空，保证报告总能产出。
use crate::datasource::{eastmoney as em, tencent, tail, DataSources};
use crate::domain::tail::*;
use crate::error::AppResult;
use crate::service::report_service::ProgressCallback;
use std::collections::{HashMap, HashSet};

pub async fn generate(
    ds: &DataSources,
    date: &str,
    cb: &dyn ProgressCallback,
) -> AppResult<String> {
    let http = &ds.ctx.http;
    let mut data = TailData { date: date.to_string(), ..Default::default() };

    let total_steps = 10u32;
    let mut step = 0u32;
    macro_rules! progress {
        ($msg:expr) => {{
            step += 1;
            cb.on_progress(step * 100 / total_steps, $msg.to_string());
        }};
    }

    // ── Step 0 大盘与情绪过滤（一票否决） ──
    progress!("正在检查大盘环境");
    let idx = tencent::stock_quotes(
        http,
        &["sh000001".to_string(), "sz399006".to_string()],
    ).await.unwrap_or_default();
    data.sh_pct = idx.get("sh000001").map(|q| q.pct).unwrap_or(0.0);
    data.cyb_pct = idx.get("sz399006").map(|q| q.pct).unwrap_or(0.0);
    let breadth = em::market_breadth(http).await.unwrap_or_default();
    data.rising = breadth.up;

    if data.sh_pct > -1.5 {
        data.env_notes.push(format!("上证 {:.2}% 通过（> -1.5%）", data.sh_pct));
    } else {
        data.env_notes.push(format!("上证 {:.2}% ≤ -1.5% 硬停", data.sh_pct));
    }
    if data.cyb_pct > -1.5 {
        data.env_notes.push(format!("创业板 {:.2}% 通过（> -1.5%）", data.cyb_pct));
    } else {
        data.env_notes.push(format!("创业板 {:.2}% ≤ -1.5% 硬停", data.cyb_pct));
    }
    data.env_notes.push(format!("全市场上涨家数 {} 家（门槛 ≥ {}）",
        data.rising.map(|v| v.to_string()).unwrap_or_else(|| "未知".into()),
        MIN_RISE_STOCKS));

    data.env_passed = env_ok(data.sh_pct, data.cyb_pct, data.rising);
    if !data.env_passed {
        data.drop_reason = "大盘环境不满足一票否决条件".to_string();
        cb.on_progress(100, "数据汇总完成".to_string());
        return Ok(render(&data));
    }

    // ── Step 1 盘前准备（雷区缓存） ──
    progress!("正在缓存减持/解禁/龙虎榜/监控池");
    let reduce_set = em::recent_reduce_set(http, 5).await.unwrap_or_default();
    let unlock_map = em::upcoming_unlock(http, 3).await.unwrap_or_default();
    let monitor_set = tail::em_monitor_anomaly_codes(http).await.unwrap_or_default();
    // 昨日龙虎榜卖出标的集合（datacenter 全量，失败则空）
    let yesterday = {
        use chrono::{Duration, NaiveDate};
        NaiveDate::parse_from_str(date, "%Y-%m-%d")
            .map(|d| (d - Duration::days(1)).format("%Y-%m-%d").to_string())
            .unwrap_or_else(|_| date.to_string())
    };
    let dt_filter = format!("(TRADE_DATE>='{}')(TRADE_DATE<='{}')", yesterday, yesterday);
    let dt_codes: HashSet<String> = em::datacenter(
        http, "RPT_DAILYBILLBOARD_DETAILSNEW", &dt_filter, 500, "BILLBOARD_NET_AMT"
    ).await.unwrap_or_default().iter()
        .map(|r| em::ss(r.get("SECURITY_CODE")))
        .filter(|c| !c.is_empty()).collect();

    data.reduce_cnt = reduce_set.len();
    data.mon_cnt = monitor_set.len();

    // ── Step 2-3 候选池构建与雷区扫描 ──
    progress!("正在构建候选池与雷区扫描");
    let mut candidate_codes: HashSet<String> = HashSet::new();
    if let Ok(codes) = tail::ths_harden_codes(http, date).await {
        candidate_codes.extend(codes);
    }
    if let Ok(rows) = tail::em_gainers_clist(http, 100).await {
        for (code, _, _) in rows { candidate_codes.insert(code); }
    }
    if let Ok(flow) = em::board_fund_flow(http, "industry").await {
        for row in flow.inflow.iter().take(5) {
            if let Some(full) = tencent::name_to_code(http, &row.leader).await {
                let code6: String = full.chars().filter(|c| c.is_ascii_digit()).collect();
                if !code6.is_empty() { candidate_codes.insert(code6); }
            }
        }
    }

    // 剔除雷区 + ST（名称含 ST，Rust 端不依赖 baostock）
    let mut st_names: HashSet<String> = HashSet::new();
    candidate_codes.retain(|c| {
        !reduce_set.contains(c) && !dt_codes.contains(c)
            && !monitor_set.contains(c) && !unlock_map.contains_key(c)
    });
    let codes_t: Vec<String> = candidate_codes.iter().map(|c| tail::tencent_full_code(c)).collect();
    let quotes = tencent::stock_quotes(http, &codes_t).await.unwrap_or_default();
    let mut quote_map: HashMap<String, crate::domain::sector_leader::StockSnap> = HashMap::new();
    for (full, snap) in quotes {
        let code6: String = full.chars().filter(|c| c.is_ascii_digit()).collect();
        if !code6.is_empty() { quote_map.insert(code6, snap); }
    }
    // 名称含 ST 剔除并计数
    candidate_codes.retain(|c| {
        if let Some(q) = quote_map.get(c) {
            if q.name.to_uppercase().contains("ST") {
                st_names.insert(q.name.clone());
                return false;
            }
        }
        true
    });
    data.st_cnt = st_names.len();
    data.candidates_n = candidate_codes.len();

    // ── L1 硬性初筛 ──
    progress!("正在进行 L1 硬性初筛");
    let mut survivors: Vec<TailCandidate> = Vec::new();
    let mut fallbacks: Vec<TailCandidate> = Vec::new();
    let mut drop_reason_parts: Vec<String> = Vec::new();
    let mut sorted_codes: Vec<String> = candidate_codes.into_iter().collect();
    sorted_codes.sort();

    for code in sorted_codes {
        let q = match quote_map.get(&code) { Some(v) => v, None => continue };
        let full = tail::tencent_full_code(&code);
        let gain5 = {
            let bars = tencent::stock_kline(http, &full, 7).await;
            if bars.len() >= 6 {
                let base = bars[bars.len() - 6].1;
                if base > 0.0 {
                    Some(((bars[bars.len() - 1].1 / base - 1.0) * 1000.0).round() / 10.0)
                } else { None }
            } else { None }
        };
        let reasons = l1_reasons(&code, q.pct, q.turnover, q.float_mv_yi, gain5);
        let mut cand = TailCandidate {
            code: code.clone(),
            name: q.name.clone(),
            seg: am_segment(&code).to_string(),
            change_pct: q.pct,
            turnover: q.turnover,
            float_mv_yi: q.float_mv_yi,
            gain5,
            ..Default::default()
        };
        if !reasons.is_empty() {
            drop_reason_parts.push(format!("{}({}): {}", q.name, code, reasons.join("; ")));
            cand.reasons = reasons;
            fallbacks.push(cand);
        } else {
            survivors.push(cand);
        }
    }
    data.l1_n = survivors.len();
    data.fallback_stocks = fallbacks.into_iter().take(2).collect();

    // ── Step 4 尾盘强度确认（逐只，最多 20 只防止移动端耗时过长） ──
    progress!("正在确认尾盘强度");
    let mut finalists: Vec<TailCandidate> = Vec::new();
    for mut s in survivors.into_iter().take(20) {
        let full = tail::tencent_full_code(&s.code);

        // 4.1 尾盘30根1分钟K现价 > MA30（腾讯接口忽略 count，需显式截最后30根）
        let ma_ok = match tail::tencent_minute_kline(http, &full, "m1", 30).await {
            Ok(bars) if bars.len() >= 30 => {
                let tail = &bars[bars.len() - 30..];
                let closes: Vec<f64> = tail.iter().map(|b| b.close).filter(|c| *c > 0.0).collect();
                if closes.is_empty() { false } else {
                    let ma30 = closes.iter().sum::<f64>() / closes.len() as f64;
                    closes.last().map(|last| *last > ma30).unwrap_or(false)
                }
            }
            _ => false,
        };

        // 4.2 距日内高点回撤 ≤ 2%（腾讯日K最高收盘口径）
        let retreat_ok = {
            let bars = tencent::stock_kline(http, &full, 2).await;
            let high = bars.iter().map(|b| b.1).filter(|v| *v > 0.0).fold(0.0f64, f64::max);
            high > 0.0 && retreat_pct(&quote_map, &s.code, high) <= 2.0
        };

        // 4.3 尾盘30分钟主力净流入 > 0
        let (funds_ok, tail30_yi) = match tail::em_stock_minute_flow(http, &s.code).await {
            Ok(flow) if flow.len() >= 30 => {
                let sum: f64 = flow[flow.len() - 30..].iter().sum();
                (sum > 0.0, sum / 1e8)
            }
            _ => (false, 0.0),
        };
        s.tail30_main_net_yi = (tail30_yi * 100.0).round() / 100.0;

        // 4.4 尾盘5分钟涨速 > 0（最后5根 m5 收盘价单调不减；接口忽略 count，显式截断）
        let speed_ok = match tail::tencent_minute_kline(http, &full, "m5", 5).await {
            Ok(bars) if bars.len() >= 5 => {
                let tail = &bars[bars.len() - 5..];
                let prices: Vec<f64> = tail.iter().map(|b| b.close).filter(|c| *c > 0.0).collect();
                prices.len() == 5 && prices.windows(2).all(|w| w[0] <= w[1])
            }
            _ => false,
        };

        // 4.5 相对强度：个股涨幅 − 板块涨幅 > 0
        let board_chg = tail::em_stock_board_change(http, &s.code).await.unwrap_or(0.0);
        s.board_chg = (board_chg * 100.0).round() / 100.0;
        let strength_ok = s.change_pct - s.board_chg > 0.0;

        if step4_pass(ma_ok, retreat_ok, funds_ok, speed_ok, strength_ok) {
            s.rel_strength = ((s.change_pct - s.board_chg) * 100.0).round() / 100.0;
            finalists.push(s);
        }
    }
    data.step4_n = finalists.len();

    // 补充当日主力净流入（东财批量快照，失败则 0）
    if !finalists.is_empty() {
        let codes6: Vec<String> = finalists.iter().map(|s| s.code.clone()).collect();
        let snap = em::stocks_snapshot(http, &codes6).await.unwrap_or_default();
        for s in &mut finalists {
            s.day_main_net_yi = snap.get(&s.code)
                .and_then(|v| v.main_net)
                .map(|v| (v / 1e8 * 100.0).round() / 100.0)
                .unwrap_or(0.0);
        }
    }

    finalists.sort_by(|a, b| b.tail30_main_net_yi.partial_cmp(&a.tail30_main_net_yi)
        .unwrap_or(std::cmp::Ordering::Equal));
    data.top_stocks = finalists.into_iter().take(3).collect();
    data.drop_reason = if drop_reason_parts.is_empty() {
        "无".to_string()
    } else {
        drop_reason_parts.iter().take(6).cloned().collect::<Vec<_>>().join("；")
    };

    progress!("正在组装尾盘报告");
    cb.on_progress(100, "数据汇总完成".to_string());
    Ok(render(&data))
}

/// 距日内高点回撤百分比：(high - price) / high * 100
fn retreat_pct(quote_map: &HashMap<String, crate::domain::sector_leader::StockSnap>, code: &str, high: f64) -> f64 {
    let price = quote_map.get(code).map(|q| q.price).unwrap_or(0.0);
    if price <= 0.0 { 999.0 } else { (high - price) / high * 100.0 }
}

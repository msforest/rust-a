//! 板块龙头服务编排：取数 -> 三步漏斗计算 -> 生成 Markdown 报告。
//! 每一步失败都降级为空，保证报告总能产出（与复盘脚本一致的容错风格）。
use crate::datasource::{cls, eastmoney as em, tencent, ths, DataSources};
use crate::domain::sector_leader as sl;
use crate::domain::sector_leader::*;
use crate::error::AppResult;
use crate::service::report_service::ProgressCallback;
use std::collections::{HashMap, HashSet};

/// 采集全部数据并跑三步漏斗，返回 Markdown。
pub async fn generate(
    ds: &DataSources,
    date: &str,
    cb: &dyn ProgressCallback,
) -> AppResult<String> {
    let http = &ds.ctx.http;
    let date_ymd: String = date.chars().filter(|c| *c != '-').collect();
    let mut data = SectorLeaderData::default();
    data.date = date.to_string();
    data.pool_date = date_ymd.clone();

    let total_steps = 14u32;
    let mut step = 0u32;
    macro_rules! progress {
        ($msg:expr) => {{
            step += 1;
            cb.on_progress(step * 100 / total_steps, $msg.to_string());
        }};
    }

    // ── 盘面环境 ──
    progress!("正在获取指数行情");
    if let Ok(quotes) = tencent::stock_quotes(
        http,
        &["sh000001".to_string(), "sh000300".to_string(), "sz399006".to_string()],
    ).await {
        for (label, code) in [("上证指数", "sh000001"), ("沪深300", "sh000300"), ("创业板指", "sz399006")] {
            if let Some(q) = quotes.get(code) {
                data.indices.push(IndQuote { label: label.to_string(), price: q.price, pct: q.pct });
            }
        }
    }
    let sh_pct = data.indices.iter().find(|q| q.label == "上证指数").map(|q| q.pct).unwrap_or(0.0);

    progress!("正在获取涨停/炸板池");
    let zt_raw = em::zt_pool(http, &date_ymd).await.unwrap_or_default();
    let zb_raw = em::zb_pool(http, &date_ymd).await.unwrap_or_default();
    // 把东财 LimitPoolRow 转成板匹配的 Member
    let zt_members: Vec<Member> = zt_raw.iter().map(|r| Member {
        code: r.code.clone(), name: r.name.clone(), is_zt: true,
        limit_days: r.limit_days, industry: r.industry.clone(),
        reason: String::new(), roles: vec!["涨停".to_string()],
    }).collect();
    let zb_members: Vec<Member> = zb_raw.iter().filter_map(|v| {
        let c = v.get("c")?.as_str()?.to_string();
        let n = v.get("n")?.as_str()?.to_string();
        let ind = v.get("hybk").and_then(|x| x.as_str()).unwrap_or("").to_string();
        Some(Member {
            code: c, name: n, is_zt: false, limit_days: 0,
            industry: ind, reason: String::new(), roles: vec!["炸板".to_string()],
        })
    }).collect();
    // 涨停池换手率回退：LimitPoolRow 无换手字段，回退交给快照；这里留空 map
    let zt_turnover: HashMap<String, f64> = HashMap::new();
    // 情绪
    let zb_n = zb_raw.len();
    let zt_n = zt_raw.len();
    let break_rate = if zt_n + zb_n > 0 {
        ((zb_n as f64 / (zt_n + zb_n) as f64 * 1000.0).round()) / 10.0
    } else { 0.0 };
    let max_height = zt_raw.iter().map(|r| r.limit_days).max().unwrap_or(0);
    let mut ladder: Vec<(i32, usize)> = Vec::new();
    for r in &zt_raw {
        if let Some(pair) = ladder.iter_mut().find(|(k, _)| *k == r.limit_days) {
            pair.1 += 1;
        } else {
            ladder.push((r.limit_days, 1));
        }
    }
    ladder.sort_by(|a, b| a.0.cmp(&b.0));
    data.sentiment = SentimentInfo {
        zt_count: zt_n, zb_count: zb_n, break_rate, max_height, ladder,
    };

    progress!("正在获取昨涨停池");
    let yzt_members: Vec<Member> = match em::yesterday_pool(http, &date_ymd).await {
        Ok(rows) => rows.iter().filter_map(|v| {
            let c = v.get("c")?.as_str()?.to_string();
            let n = v.get("n")?.as_str()?.to_string();
            let ind = v.get("hybk").and_then(|x| x.as_str()).unwrap_or("").to_string();
            Some(Member {
                code: c, name: n, is_zt: false, limit_days: 0,
                industry: ind, reason: String::new(), roles: vec!["昨涨停".to_string()],
            })
        }).collect(),
        Err(_) => Vec::new(),
    };

    progress!("正在获取资金面环境");
    if let Ok(nb) = ths::northbound(http).await {
        data.hsgt = Some((nb.hgt_close, nb.sgt_close));
    }
    if let Ok(m) = em::margin_balance(http).await {
        data.margin = Some((m.date, m.balance_yi, m.chg_yi));
    }

    // ── Layer 1 资金共识 ──
    progress!("正在获取板块资金流(今日/5日/10日)");
    let ind_rows = em::board_fund_flow_multi(http, "industry").await.unwrap_or_default();
    let gn_rows = em::board_fund_flow_multi(http, "concept").await.unwrap_or_default();
    let ths_src = ind_rows.is_empty() || ind_rows.first().map(|r| r.src == "ths").unwrap_or(false);
    data.ths_src = ths_src;

    let cand_boards = sl::select_candidate_boards(&ind_rows, &gn_rows, MIN_NET_YI, KEEP_BOARDS);
    // 淘汰明细（每个类型取净额排名靠前但未入选的）
    let picked_names: HashSet<String> = cand_boards.iter().map(|b| b.name.clone()).collect();
    let mut dropped: Vec<BoardFundRow> = Vec::new();
    for (typ, rows) in [("行业", &ind_rows), ("概念", &gn_rows)] {
        let mut sorted = rows.clone();
        sorted.sort_by(|a, b| b.net1.partial_cmp(&a.net1).unwrap_or(std::cmp::Ordering::Equal));
        let mut rank = 0usize;
        for r in sorted {
            if picked_names.contains(&r.name) { continue; }
            rank += 1;
            if rank > KEEP_BOARDS { break; }
            let why = if r.net1 < MIN_NET_YI * 1e8 {
                format!("净流入<{:.0}亿", MIN_NET_YI)
            } else if r.net5.map(|v| v <= 0.0).unwrap_or(false) {
                "单日脉冲(5日净额≤0)".to_string()
            } else {
                "净额排名在候选名额之外".to_string()
            };
            let mut d = r.clone();
            d.btype = typ.to_string();
            d.why = why;
            dropped.push(d);
        }
    }
    dropped.sort_by(|a, b| b.net1.partial_cmp(&a.net1).unwrap_or(std::cmp::Ordering::Equal));
    data.dropped_l1 = dropped.into_iter().take(5).collect();

    // ── Layer 1 补强：领涨股代码 + 两融连增 ──
    progress!("正在解析领涨股与两融连增");
    let mut cand_boards = cand_boards;
    for b in &mut cand_boards {
        b.leader_code = tencent::name_to_code(http, &b.leader).await;
        if let Some(lc) = &b.leader_code {
            let code6: String = lc.chars().filter(|c| c.is_ascii_digit()).collect();
            b.margin_ok = em::margin_streak(http, &code6, 3).await.ok().flatten().map(|m| m.ok);
        }
    }

    // ── 候选池构建 + 快照 ──
    progress!("正在构建候选股池与批量快照");
    let ths_lu = ths::limit_up_stocks(http, &date_ymd).await.unwrap_or_default();
    let mut members_by_board: HashMap<String, HashMap<String, Member>> = HashMap::new();
    for b in &cand_boards {
        let members = sl::board_members(b, &zt_members, &zb_members, &yzt_members, &ths_lu);
        members_by_board.insert(b.name.clone(), members);
    }
    // 每板块候选池截幅
    for members in members_by_board.values_mut() {
        if members.len() > sl::POOL_CAP_PER_BOARD {
            let mut ordered: Vec<(String, Member)> = members.drain().collect();
            ordered.sort_by(|a, b| {
                let ka = (!a.1.is_zt, -a.1.limit_days);
                let kb = (!b.1.is_zt, -b.1.limit_days);
                ka.cmp(&kb)
            });
            ordered.truncate(sl::POOL_CAP_PER_BOARD);
            for (k, v) in ordered {
                members.insert(k, v);
            }
        }
    }
    let all_codes: Vec<String> = {
        let mut s: HashSet<String> = HashSet::new();
        for m in members_by_board.values() {
            for c in m.keys() { s.insert(c.clone()); }
        }
        let mut v: Vec<String> = s.into_iter().collect();
        v.sort();
        v
    };
    let mut snap = em::stocks_snapshot(http, &all_codes).await.unwrap_or_default();
    if snap.is_empty() && !all_codes.is_empty() {
        // 腾讯兜底
        let codes_t: Vec<String> = all_codes.iter().map(|c| {
            format!("{}{}", if c.starts_with('6') || c.starts_with('9') { "sh" } else { "sz" }, c)
        }).collect();
        if let Ok(q) = tencent::stock_quotes(http, &codes_t).await {
            for (ct, qv) in q {
                let c6: String = ct.chars().filter(|c| c.is_ascii_digit()).collect();
                snap.insert(c6, qv);
            }
        }
    }

    // ── Layer 2 打分 ──
    progress!("正在进行板块打分");
    for b in &cand_boards {
        let members = members_by_board.get(&b.name).cloned().unwrap_or_default();
        let mut sc = sl::score_board(b, &members, &snap, sh_pct);
        sc.kept = sc.total >= SCORE_GATE;
        if !sc.kept {
            sc.why = format!("三可量化维合计 {}<{}", sc.total, SCORE_GATE);
        }
        data.scores.push((b.name.clone(), sc));
    }
    let mut kept: Vec<BoardFundRow> = cand_boards.iter()
        .filter(|b| data.scores.iter().find(|(n, _)| n == &b.name).map(|(_, s)| s.kept).unwrap_or(false))
        .cloned()
        .collect();
    kept.sort_by(|a, b| {
        let sa = data.scores.iter().find(|(n, _)| n == &a.name).map(|(_, s)| s.total).unwrap_or(0);
        let sb = data.scores.iter().find(|(n, _)| n == &b.name).map(|(_, s)| s.total).unwrap_or(0);
        sb.cmp(&sa)
    });
    kept.truncate(MAX_PICKS);
    data.cand_boards = cand_boards;

    // ── Layer 3 龙头锁定 ──
    progress!("正在锁定龙头(逐股取K线与资金流)");
    let reduce_set = em::recent_reduce_set(http, 7).await.unwrap_or_default();
    let unlock = em::upcoming_unlock(http, 90).await.unwrap_or_default();
    let mut flows: HashMap<String, StockFlow> = HashMap::new();
    let mut gain5_map: HashMap<String, Option<f64>> = HashMap::new();
    for code in &all_codes {
        if let Ok(Some(f)) = em::stock_main_flow(http, code, 5).await {
            flows.insert(code.clone(), f);
        }
        let full = format!("{}{}", if code.starts_with('6') || code.starts_with('9') { "sh" } else { "sz" }, code);
        let bars = tencent::stock_kline(http, &full, 8).await;
        gain5_map.insert(code.clone(), sl::gain_over_days(&bars, 5));
    }
    let mut picks = sl::pick_leaders(
        &kept, &members_by_board, &snap, &flows, &gain5_map,
        &reduce_set, &unlock, &zt_turnover,
    );
    // 最终候选的两融证据（控制调用次数）
    for (_, res) in &mut picks {
        if let Some(p) = res.pick.as_mut() {
            if let Ok(Some(m)) = em::margin_streak(http, &p.code, 3).await {
                p.margin_ok = Some(m.ok);
            }
        }
    }
    data.picks = picks;

    // ── 催化参考 ──
    progress!("正在获取财联社快讯");
    data.news = cls::telegraph(http, 12).await.unwrap_or_default();

    cb.on_progress(100, "数据汇总完成".to_string());
    Ok(sl::render_sector_leader(&data))
}

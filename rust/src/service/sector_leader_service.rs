//! 板块龙头服务编排：取数 -> 第 0 层环境门控 -> 三步漏斗 -> 生成 Markdown。
//! 每一步失败都降级为空，保证报告总能产出（与复盘脚本一致的容错风格），
//! 同时通过 DataQuality 仪表显式暴露接口成败与字段缺失，避免静默淘汰误导用户。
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
    let mut quality = DataQuality::default();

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
    let idx_res = tencent::stock_quotes(
        http,
        &["sh000001".to_string(), "sh000300".to_string(), "sz399006".to_string()],
    ).await;
    quality.checks.push(("指数行情".into(), idx_res.is_ok()));
    if let Ok(quotes) = idx_res {
        for (label, code) in [("上证指数", "sh000001"), ("沪深300", "sh000300"), ("创业板指", "sz399006")] {
            if let Some(q) = quotes.get(code) {
                data.indices.push(IndQuote { label: label.to_string(), price: q.price, pct: q.pct });
            }
        }
    }
    let sh_pct = data.indices.iter().find(|q| q.label == "上证指数").map(|q| q.pct).unwrap_or(0.0);

    progress!("正在获取涨停/炸板池");
    let zt_res = em::zt_pool(http, &date_ymd).await;
    quality.checks.push(("涨停池".into(), zt_res.is_ok()));
    let zt_raw = zt_res.unwrap_or_default();
    let zb_res = em::zb_pool(http, &date_ymd).await;
    quality.checks.push(("炸板池".into(), zb_res.is_ok()));
    let zb_raw = zb_res.unwrap_or_default();
    // 把东财 LimitPoolRow 转成板匹配的 Member，保留首次封板时间与几天几板
    let zt_members: Vec<Member> = zt_raw.iter().map(|r| Member {
        code: r.code.clone(), name: r.name.clone(), is_zt: true,
        limit_days: r.limit_days, industry: r.industry.clone(),
        reason: String::new(), roles: vec!["涨停".to_string()],
        first_seal: r.first_seal.clone(), zt_stat: r.zt_stat.clone(),
    }).collect();
    let zb_members: Vec<Member> = zb_raw.iter().filter_map(|v| {
        let c = v.get("c")?.as_str()?.to_string();
        let n = v.get("n")?.as_str()?.to_string();
        let ind = v.get("hybk").and_then(|x| x.as_str()).unwrap_or("").to_string();
        Some(Member {
            code: c, name: n, is_zt: false, limit_days: 0,
            industry: ind, reason: String::new(), roles: vec!["炸板".to_string()],
            ..Default::default()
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
    let yzt_res = em::yesterday_pool(http, &date_ymd).await;
    quality.checks.push(("昨涨停池".into(), yzt_res.is_ok()));
    let yzt_members: Vec<Member> = yzt_res.unwrap_or_default().iter().filter_map(|v| {
        let c = v.get("c")?.as_str()?.to_string();
        let n = v.get("n")?.as_str()?.to_string();
        let ind = v.get("hybk").and_then(|x| x.as_str()).unwrap_or("").to_string();
        Some(Member {
            code: c, name: n, is_zt: false, limit_days: 0,
            industry: ind, reason: String::new(), roles: vec!["昨涨停".to_string()],
            ..Default::default()
        })
    }).collect();

    // 广度（市场状态与门控用）
    let breadth_res = em::market_breadth(http).await;
    quality.checks.push(("市场广度".into(), breadth_res.is_ok()));
    let breadth = breadth_res.ok().and_then(|b| match (b.up, b.down) {
        (Some(u), Some(d)) => Some((u, d)),
        _ => None,
    });
    data.breadth = breadth;
    let (regime, regime_notes) = sl::classify_market_regime(sh_pct, &data.sentiment, breadth);
    data.regime = regime.clone();
    data.regime_notes = regime_notes;
    data.gated = regime == "防守";
    let (max_picks, score_gate) = sl::regime_limits(&regime);

    progress!("正在获取资金面环境");
    let nb_res = ths::northbound(http).await;
    quality.checks.push(("北向资金".into(), nb_res.is_ok()));
    if let Ok(nb) = nb_res {
        data.hsgt = Some((nb.hgt_close, nb.sgt_close));
    }
    let margin_res = em::margin_balance(http).await;
    quality.checks.push(("两融余额".into(), margin_res.is_ok()));
    if let Ok(m) = margin_res {
        data.margin = Some((m.date, m.balance_yi, m.chg_yi));
    }

    // ── Layer 1 资金共识 ──
    progress!("正在获取板块资金流(今日/5日/10日)");
    let ind_res = em::board_fund_flow_multi(http, "industry").await;
    let gn_res = em::board_fund_flow_multi(http, "concept").await;
    quality.checks.push(("板块资金流".into(), ind_res.is_ok() && gn_res.is_ok()));
    let ind_rows = ind_res.unwrap_or_default();
    let gn_rows = gn_res.unwrap_or_default();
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
    let ths_lu_res = ths::limit_up_stocks(http, &date_ymd).await;
    quality.checks.push(("涨停题材归因".into(), ths_lu_res.is_ok()));
    let ths_lu = ths_lu_res.unwrap_or_default();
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
    let snap_res = em::stocks_snapshot(http, &all_codes).await;
    let mut snap = snap_res.unwrap_or_default();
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
    quality.checks.push(("个股批量快照".into(), !all_codes.is_empty() && snap.len() * 2 >= all_codes.len()));

    // ── Layer 2 打分 ──
    progress!("正在进行板块打分");
    for b in &cand_boards {
        let members = members_by_board.get(&b.name).cloned().unwrap_or_default();
        let mut sc = sl::score_board(b, &members, &snap, sh_pct);
        sc.kept = sc.total >= score_gate;
        if !sc.kept {
            sc.why = format!("三可量化维合计 {}<{}", sc.total, score_gate);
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
    kept.truncate(max_picks);
    data.cand_boards = cand_boards;

    // ── Layer 3 龙头锁定 ──
    progress!("正在锁定龙头(逐股取K线与资金流)");
    let reduce_res = em::recent_reduce_set(http, 7).await;
    quality.checks.push(("减持公告".into(), reduce_res.is_ok()));
    let reduce_set = reduce_res.unwrap_or_default();
    let unlock_res = em::upcoming_unlock(http, 90).await;
    quality.checks.push(("解禁表".into(), unlock_res.is_ok()));
    let unlock = unlock_res.unwrap_or_default();
    let mut flows: HashMap<String, StockFlow> = HashMap::new();
    let mut gain5_map: HashMap<String, Option<f64>> = HashMap::new();
    let mut detail_ok = 0usize;
    for code in &all_codes {
        if let Ok(Some(f)) = em::stock_main_flow(http, code, 5).await {
            flows.insert(code.clone(), f);
        }
        let full = format!("{}{}", if code.starts_with('6') || code.starts_with('9') { "sh" } else { "sz" }, code);
        let bars = tencent::stock_kline(http, &full, 8).await;
        let g5 = sl::gain_over_days(&bars, 5);
        if flows.contains_key(code) && g5.is_some() {
            detail_ok += 1;
        }
        gain5_map.insert(code.clone(), g5);
    }
    quality.checks.push(("个股K线与资金流".into(), all_codes.is_empty() || detail_ok * 2 >= all_codes.len()));
    quality.candidate_stocks = all_codes.len();
    quality.missing_gain5 = gain5_map.values().filter(|v| v.is_none()).count();
    quality.missing_flow = all_codes.iter().filter(|c| !flows.contains_key(*c)).count();
    quality.missing_snap = all_codes.iter().filter(|c| !snap.contains_key(*c)).count();

    let mut picks = sl::pick_leaders(
        &kept, &members_by_board, &snap, &flows, &gain5_map,
        &reduce_set, &unlock, &zt_turnover,
    );
    // 最终候选的两融证据（控制调用次数）
    for (_, res) in &mut picks {
        for role in [&mut res.roles.emotion, &mut res.roles.midcap, &mut res.roles.laggard]
            .into_iter().flatten()
        {
            if let Ok(Some(m)) = em::margin_streak(http, &role.code, 3).await {
                role.margin_ok = Some(m.ok);
            }
        }
    }
    data.picks = picks;

    // ── 催化参考 ──
    progress!("正在获取财联社快讯");
    let news_res = cls::telegraph(http, 12).await;
    quality.checks.push(("财联社快讯".into(), news_res.is_ok()));
    data.news = news_res.unwrap_or_default();
    data.quality = quality;

    cb.on_progress(100, "数据汇总完成".to_string());
    Ok(sl::render_sector_leader(&data))
}

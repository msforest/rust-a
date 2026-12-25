//! 东方财富数据源：涨停池、龙虎榜、板块列表、资金流、涨跌家数、两融、解禁、新股。
//! 所有请求走 em_get 统一节流+重试（HttpClient::get_eastmoney）。
use crate::config;
use crate::domain::model::*;
use crate::error::{AppError, AppResult};
use crate::infra::http::HttpClient;
use serde_json::Value;

pub(crate) fn sf(v: Option<&Value>) -> f64 {
    match v {
        Some(Value::Number(n)) => n.as_f64().unwrap_or(0.0),
        Some(Value::String(s)) => s.trim().parse().unwrap_or(0.0),
        _ => 0.0,
    }
}

pub(crate) fn ss(v: Option<&Value>) -> String {
    match v {
        Some(Value::String(s)) => s.clone(),
        Some(Value::Number(n)) => n.to_string(),
        _ => String::new(),
    }
}

/// 可空数值：'-'/''/缺失 -> None，否则 Some(f64)
pub(crate) fn so(v: Option<&Value>) -> Option<f64> {
    match v {
        Some(Value::Number(n)) => n.as_f64(),
        Some(Value::String(s)) => {
            let t = s.trim();
            if t.is_empty() || t == "-" || t == "--" { None } else { t.parse().ok() }
        }
        _ => None,
    }
}

/// 涨停板行情中心通用请求（push2ex）
async fn zt_api(
    http: &HttpClient,
    endpoint: &str,
    sort: &str,
    date_ymd: &str,
) -> AppResult<Vec<Value>> {
    let url = format!("https://push2ex.eastmoney.com/{}", endpoint);
    let params = vec![
        ("ut", config::ZTB_UT.to_string()),
        ("dpt", "wz.ztzt".to_string()),
        ("Pageindex", "0".to_string()),
        ("pagesize", "10000".to_string()),
        ("sort", sort.to_string()),
        ("date", date_ymd.to_string()),
    ];
    let text = http
        .get_eastmoney(&url, &params, "https://quote.eastmoney.com/")
        .await?;
    let json: Value = serde_json::from_str(&text)?;
    let pool = &json["data"]["pool"];
    Ok(pool.as_array().cloned().unwrap_or_default())
}

fn fmt_zt_time(ts: Option<&Value>) -> String {
    let t = match ts {
        Some(Value::Number(n)) => n.as_i64().unwrap_or(0),
        Some(Value::String(s)) => s.parse().unwrap_or(0),
        _ => return String::new(),
    };
    if t == 0 {
        return String::new();
    }
    let h = t / 10000;
    let m = (t % 10000) / 100;
    let s = t % 100;
    format!("{:02}:{:02}:{:02}", h, m, s)
}

/// 涨停池
pub async fn zt_pool(http: &HttpClient, date_ymd: &str) -> AppResult<Vec<LimitPoolRow>> {
    let rows = zt_api(http, "getTopicZTPool", "fbt:asc", date_ymd).await?;
    Ok(rows.iter().map(|p| LimitPoolRow {
        code: ss(p.get("c")),
        name: ss(p.get("n")),
        pct: (sf(p.get("zdp")) * 100.0).round() / 100.0,
        limit_days: sf(p.get("lbc")) as i32,
        first_seal: fmt_zt_time(p.get("fbt")),
        industry: ss(p.get("hybk")),
        zt_stat: format!(
            "{}天{}板",
            ss(p["zttj"].get("days")),
            ss(p["zttj"].get("ct"))
        ),
    }).collect())
}

/// 炸板池（用于数量与炸板率）
pub async fn zb_pool(http: &HttpClient, date_ymd: &str) -> AppResult<Vec<Value>> {
    zt_api(http, "getTopicZBPool", "fbt:asc", date_ymd).await
}

/// 跌停池（用于数量）
pub async fn dt_pool(http: &HttpClient, date_ymd: &str) -> AppResult<Vec<Value>> {
    zt_api(http, "getTopicDTPool", "fund:asc", date_ymd).await
}

/// 昨日涨停池原始行（供板块龙头候选池成员匹配）
pub async fn yesterday_pool(http: &HttpClient, date_ymd: &str) -> AppResult<Vec<Value>> {
    zt_api(http, "getYesterdayZTPool", "zs:desc", date_ymd).await
}

/// 昨日涨停池（晋级率）
pub async fn yesterday_zt(http: &HttpClient, date_ymd: &str) -> AppResult<YesterdayFollow> {
    let rows = zt_api(http, "getYesterdayZTPool", "zs:desc", date_ymd).await?;
    if rows.is_empty() {
        return Ok(YesterdayFollow::default());
    }
    // 用「现价 p >= 涨停价 ztp」判定仍涨停，兼容 10cm/20cm/5cm(ST)，
    // 避免 zdp >= 9.8 把涨 9.9% 未封板算晋级、漏掉 ST 涨停。
    let still_zt = rows.iter().filter(|p| {
        let price = sf(p.get("p"));
        let limit = sf(p.get("ztp"));
        price > 0.0 && limit > 0.0 && price >= limit
    }).count();
    let rate = (still_zt as f64 / rows.len() as f64 * 1000.0).round() / 10.0;
    Ok(YesterdayFollow {
        count: rows.len(),
        advance_rate: rate,
        up_count: still_zt,
    })
}

/// 板块列表（行业 t:2 / 概念 t:3），按涨跌幅降序
pub async fn board_list(http: &HttpClient, board_type: &str) -> AppResult<BoardSet> {
    let fs = if board_type == "industry" { "m:90+t:2" } else { "m:90+t:3" };
    let cfg = config::DataSourceConfig::default();
    let url = format!("{}/api/qt/clist/get", cfg.push2_host);
    let params = vec![
        ("pn", "1".to_string()),
        ("pz", "200".to_string()),
        ("po", "1".to_string()),
        ("np", "1".to_string()),
        ("fltt", "2".to_string()),
        ("invt", "2".to_string()),
        ("fid", "f3".to_string()),
        ("fs", fs.to_string()),
        ("fields", "f12,f14,f3,f6".to_string()),
    ];
    let text = http.get_eastmoney(&url, &params, "https://quote.eastmoney.com/").await?;
    let json: Value = serde_json::from_str(&text)?;
    let diff = json["data"]["diff"].as_array().cloned().unwrap_or_default();
    if diff.is_empty() {
        return Err(AppError::DataSource("板块列表返回空".into()));
    }

    let mut rows: Vec<BoardRow> = diff.iter().map(|it| {
        // f37 对板块恒返回 "-"，成交额用 f6（元）
        let raw = sf(it.get("f6"));
        BoardRow {
            code: ss(it.get("f12")),
            name: ss(it.get("f14")),
            change_pct: sf(it.get("f3")),
            turnover_yi: if raw > 0.0 { Some(raw / 1e8) } else { None },
            src: None,
        }
    }).collect();
    rows.sort_by(|a, b| b.change_pct.partial_cmp(&a.change_pct).unwrap_or(std::cmp::Ordering::Equal));

    let n = rows.len();
    let avg = rows.iter().map(|r| r.change_pct).sum::<f64>() / n as f64;
    let top_n = if board_type == "industry" { 5 } else { 10 };
    let top = rows.iter().take(top_n).cloned().collect();
    let bottom = if n >= top_n {
        rows.iter().skip(n - top_n).cloned().collect()
    } else {
        rows.clone()
    };
    let leader = rows.first().cloned();

    Ok(BoardSet {
        top,
        bottom,
        leader,
        all_count: n,
        avg_change: Some((avg * 100.0).round() / 100.0),
        degraded: false,
    })
}

/// 板块主力资金流（行业 t:2 / 概念 t:3），按 net 降序
pub async fn board_fund_flow(http: &HttpClient, board_type: &str) -> AppResult<FundFlow> {
    let fs = if board_type == "industry" { "m:90+t:2" } else { "m:90+t:3" };
    let cfg = config::DataSourceConfig::default();
    let url = format!("{}/api/qt/clist/get", cfg.push2_host);
    let params = vec![
        ("pn", "1".to_string()),
        ("pz", "1000".to_string()),
        ("po", "1".to_string()),
        ("np", "1".to_string()),
        ("fltt", "2".to_string()),
        ("invt", "2".to_string()),
        ("fid", "f62".to_string()),
        ("fs", fs.to_string()),
        ("fields", "f12,f14,f3,f62,f184,f204".to_string()),
    ];
    let text = http.get_eastmoney(&url, &params, "https://data.eastmoney.com/").await?;
    let json: Value = serde_json::from_str(&text)?;
    let diff = json["data"]["diff"].as_array().cloned().unwrap_or_default();
    if diff.is_empty() {
        return Err(AppError::DataSource("资金流列表返回空".into()));
    }

    let mut rows: Vec<FundRow> = diff.iter().map(|it| FundRow {
        code: ss(it.get("f12")),
        name: ss(it.get("f14")),
        change_pct: sf(it.get("f3")),
        main_net: sf(it.get("f62")),
        main_pct: it.get("f184").and_then(|v| match v {
            Value::Number(n) => n.as_f64(),
            Value::String(s) => s.parse::<f64>().ok(),
            _ => None,
        }),
        leader: ss(it.get("f204")),
    }).collect();
    rows.sort_by(|a, b| b.main_net.partial_cmp(&a.main_net).unwrap_or(std::cmp::Ordering::Equal));

    let in_count = rows.iter().filter(|r| r.main_net > 0.0).count();
    let out_count = rows.iter().filter(|r| r.main_net < 0.0).count();
    let inflow = rows.iter().take(10).cloned().collect();
    let outflow = rows.iter().rev().take(5).cloned().collect();

    Ok(FundFlow { inflow, outflow, in_count, out_count, degraded: false })
}

/// 全市场涨跌家数（push2 指数快照 f104/f105）
pub async fn market_breadth(http: &HttpClient) -> AppResult<Breadth> {
    let cfg = config::DataSourceConfig::default();
    let hosts = [
        cfg.push2_host.clone(),
        "https://push2delay.eastmoney.com".to_string(),
    ];
    for host in hosts {
        let url = format!("{}/api/qt/ulist.np/get", host);
        let params = vec![
            ("fltt", "2".to_string()),
            ("invt", "2".to_string()),
            ("secids", "1.000001,0.399001".to_string()),
            ("fields", "f12,f14,f104,f105".to_string()),
        ];
        if let Ok(text) = http.get_eastmoney(&url, &params, "https://quote.eastmoney.com/").await {
            if let Ok(json) = serde_json::from_str::<Value>(&text) {
                let diff = json["data"]["diff"].as_array().cloned().unwrap_or_default();
                if !diff.is_empty() {
                    let up: usize = diff.iter().map(|x| sf(x.get("f104")) as usize).sum();
                    let down: usize = diff.iter().map(|x| sf(x.get("f105")) as usize).sum();
                    return Ok(Breadth { up: Some(up), down: Some(down) });
                }
            }
        }
    }
    Ok(Breadth::default())
}

/// 全市场龙虎榜（datacenter）
pub async fn dragon_tiger(http: &HttpClient, date: &str) -> AppResult<Vec<DragonTigerRow>> {
    let cfg = config::DataSourceConfig::default();
    let filter = format!("(TRADE_DATE>='{}')(TRADE_DATE<='{}')", date, date);
    let params = vec![
        ("reportName", "RPT_DAILYBILLBOARD_DETAILSNEW".to_string()),
        ("columns", "ALL".to_string()),
        ("filter", filter),
        ("pageNumber", "1".to_string()),
        ("pageSize", "500".to_string()),
        ("sortColumns", "BILLBOARD_NET_AMT".to_string()),
        ("sortTypes", "-1".to_string()),
        ("source", "WEB".to_string()),
        ("client", "WEB".to_string()),
    ];
    let text = http.get_eastmoney(&cfg.em_base, &params, "https://data.eastmoney.com/").await?;
    let json: Value = serde_json::from_str(&text)?;
    let data = json["result"]["data"].as_array().cloned().unwrap_or_default();
    Ok(data.iter().map(|row| DragonTigerRow {
        code: ss(row.get("SECURITY_CODE")),
        name: ss(row.get("SECURITY_NAME_ABBR")),
        reason: ss(row.get("EXPLANATION")),
        change_pct: (sf(row.get("CHANGE_RATE")) * 100.0).round() / 100.0,
        net_buy_wan: (sf(row.get("BILLBOARD_NET_AMT")) / 10000.0 * 10.0).round() / 10.0,
    }).take(10).collect())
}

/// 通用 datacenter 查询
pub(crate) async fn datacenter(
    http: &HttpClient,
    report: &str,
    filter: &str,
    page_size: usize,
    sort_col: &str,
) -> AppResult<Vec<Value>> {
    let cfg = config::DataSourceConfig::default();
    let params = vec![
        ("reportName", report.to_string()),
        ("columns", "ALL".to_string()),
        ("filter", filter.to_string()),
        ("pageNumber", "1".to_string()),
        ("pageSize", page_size.to_string()),
        ("sortColumns", sort_col.to_string()),
        ("sortTypes", "-1".to_string()),
        ("source", "WEB".to_string()),
        ("client", "WEB".to_string()),
    ];
    let text = http.get_eastmoney(&cfg.em_base, &params, "https://data.eastmoney.com/").await?;
    let json: Value = serde_json::from_str(&text)?;
    Ok(json["result"]["data"].as_array().cloned().unwrap_or_default())
}

/// 两融余额
pub async fn margin_balance(http: &HttpClient) -> AppResult<Margin> {
    let rows = datacenter(http, "RPTA_RZRQ_LSHJ", "", 2, "DIM_DATE").await?;
    if rows.len() < 2 {
        return Err(AppError::DataSource("两融数据不足".into()));
    }
    let balance = sf(rows[0].get("RZRQYE")) / 1e8;
    let prev = sf(rows[1].get("RZRQYE")) / 1e8;
    let rzjme = sf(rows[0].get("RZJME")) / 1e8;
    Ok(Margin {
        date: ss(rows[0].get("DIM_DATE")).chars().take(10).collect(),
        balance_yi: balance.round(),
        chg_yi: ((balance - prev) * 10.0).round() / 10.0,
        rzjme_yi: (rzjme * 10.0).round() / 10.0,
    })
}

/// 明日解禁
pub async fn lift_stocks(http: &HttpClient, date: &str) -> AppResult<Vec<LiftRow>> {
    let filter = format!("(FREE_DATE>='{}')(FREE_DATE<='{}')", date, date);
    let rows = datacenter(http, "RPT_LIFT_STAGE", &filter, 100, "LIFT_MARKET_CAP").await?;
    let mut out: Vec<LiftRow> = rows.iter().map(|r| LiftRow {
        code: ss(r.get("SECURITY_CODE")),
        name: ss(r.get("SECURITY_NAME_ABBR")),
        kind: ss(r.get("FREE_SHARES_TYPE")),
        mktcap_yi: sf(r.get("LIFT_MARKET_CAP")) / 10000.0,
    }).collect();
    out.sort_by(|a, b| b.mktcap_yi.partial_cmp(&a.mktcap_yi).unwrap_or(std::cmp::Ordering::Equal));
    Ok(out.into_iter().take(5).collect())
}

/// 明日新股申购
pub async fn ipo_apply(http: &HttpClient, date: &str) -> AppResult<Vec<IpoRow>> {
    let filter = format!("(APPLY_DATE>='{}')(APPLY_DATE<='{}')", date, date);
    let rows = datacenter(http, "RPTA_APP_IPOAPPLY", &filter, 20, "APPLY_DATE").await?;
    Ok(rows.iter().map(|r| IpoRow {
        name: ss(r.get("SECURITY_NAME")),
        board: {
            let m = ss(r.get("MARKET"));
            if m.is_empty() { ss(r.get("MARKET_TYPE_NEW")) } else { m }
        },
        issue_price: {
            let v = sf(r.get("ISSUE_PRICE"));
            if v > 0.0 { Some(v) } else { None }
        },
        issue_pe: {
            let v = sf(r.get("AFTER_ISSUE_PE"));
            if v > 0.0 { Some(v) } else { None }
        },
    }).collect())
}

// ═══════════════════════════════════════════════════════════════════════
// 板块龙头三步漏斗专用取数（移植自 fund_sector_leader.py）
// ═══════════════════════════════════════════════════════════════════════

use crate::domain::sector_leader::BoardFundRow as SlBoardFundRow;

/// 板块资金流（今日/5日/10日），一次拿 f62/f164/f174/f204。
/// industry: m:90+t:2, concept: m:90+t:3。返回原始行，btype 由调用方标注。
pub async fn board_fund_flow_multi(
    http: &HttpClient,
    board_type: &str,
) -> AppResult<Vec<SlBoardFundRow>> {
    let fs = if board_type == "industry" { "m:90+t:2" } else { "m:90+t:3" };
    let cfg = config::DataSourceConfig::default();
    let url = format!("{}/api/qt/clist/get", cfg.push2_host);
    let params = vec![
        ("pn", "1".to_string()),
        ("pz", "1000".to_string()),
        ("po", "1".to_string()),
        ("np", "1".to_string()),
        ("fltt", "2".to_string()),
        ("invt", "2".to_string()),
        ("fid", "f62".to_string()),
        ("fs", fs.to_string()),
        ("fields", "f12,f14,f3,f62,f164,f174,f204".to_string()),
    ];
    let text = http.get_eastmoney(&url, &params, "https://data.eastmoney.com/").await?;
    let json: Value = serde_json::from_str(&text)?;
    let diff = json["data"]["diff"].as_array().cloned().unwrap_or_default();
    Ok(diff.iter().map(|it| SlBoardFundRow {
        btype: String::new(),
        code: ss(it.get("f12")),
        name: {
            let n = ss(it.get("f14"));
            if n.is_empty() { "未知".to_string() } else { n }
        },
        chg: sf(it.get("f3")),
        net1: sf(it.get("f62")),
        net5: so(it.get("f164")),
        net10: so(it.get("f174")),
        leader: ss(it.get("f204")),
        leader_code: None,
        src: "em".to_string(),
        margin_ok: None,
        why: String::new(),
    }).collect())
}

/// 个股主力资金流日级序列（push2his fflow daykline）。
/// 返回近 days 日 {pos_days(净流入天数), last(最新日净额元), sum(合计元)}；失败 None。
pub async fn stock_main_flow(http: &HttpClient, code6: &str, days: usize) -> AppResult<Option<crate::domain::sector_leader::StockFlow>> {
    let mk = if code6.starts_with('6') || code6.starts_with('9') { "1" } else { "0" };
    let url = "https://push2his.eastmoney.com/api/qt/stock/fflow/daykline/get";
    let params = vec![
        ("secid", format!("{}.{}", mk, code6)),
        ("fields1", "f1,f2,f3,f7".to_string()),
        ("fields2", "f51,f52,f53,f54,f55,f56,f57,f58,f59,f60,f61,f62,f63,f64,f65".to_string()),
        ("lmt", "12".to_string()),
    ];
    let text = http.get_eastmoney(url, &params, "https://data.eastmoney.com/").await?;
    let json: Value = serde_json::from_str(&text)?;
    let klines = json["data"]["klines"].as_array().cloned().unwrap_or_default();
    let mut nets: Vec<f64> = Vec::new();
    for line in &klines {
        let s = line.as_str().unwrap_or("");
        let parts: Vec<&str> = s.split(',').collect();
        if parts.len() >= 2 {
            nets.push(parts[1].trim().parse::<f64>().unwrap_or(0.0));
        }
    }
    if nets.is_empty() {
        return Ok(None);
    }
    let tail: Vec<f64> = nets.into_iter().rev().take(days).collect();
    let pos_days = tail.iter().filter(|v| **v > 0.0).count() as i32;
    let last = *tail.first().unwrap_or(&0.0);
    let sum: f64 = tail.iter().sum();
    Ok(Some(crate::domain::sector_leader::StockFlow { pos_days, last, sum }))
}

/// 批量个股快照（ulist.np push2delay）。失败时由调用方降级腾讯。
/// 返回 {code6: StockSnap}。ulist 字段 f21=流通市值(元), f62=今日主力净额(元)。
pub async fn stocks_snapshot(http: &HttpClient, codes6: &[String]) -> AppResult<std::collections::HashMap<String, crate::domain::sector_leader::StockSnap>> {
    let mut out = std::collections::HashMap::new();
    if codes6.is_empty() {
        return Ok(out);
    }
    let secids = codes6.iter()
        .map(|c| format!("{}.{}", if c.starts_with('6') || c.starts_with('9') { "1" } else { "0" }, c))
        .collect::<Vec<_>>()
        .join(",");
    let url = "https://push2delay.eastmoney.com/api/qt/ulist.np/get";
    let params = vec![
        ("fltt", "2".to_string()),
        ("invt", "2".to_string()),
        ("secids", secids),
        ("fields", "f12,f14,f2,f3,f8,f21,f62".to_string()),
    ];
    let resp = http.get_eastmoney(url, &params, "https://quote.eastmoney.com/").await?;
    let json: Value = serde_json::from_str(&resp)?;
    let diff = json["data"]["diff"].as_array().cloned().unwrap_or_default();
    for it in diff {
        let c = ss(it.get("f12"));
        if c.is_empty() { continue; }
        let mv = so(it.get("f21"));
        out.insert(c, crate::domain::sector_leader::StockSnap {
            name: ss(it.get("f14")),
            price: sf(it.get("f2")),
            pct: sf(it.get("f3")),
            turnover: so(it.get("f8")),
            float_mv_yi: mv.map(|v| v / 1e8),
            main_net: so(it.get("f62")),
        });
    }
    Ok(out)
}

/// 近 days 自然日全市场减持公告股票集合（RPT_SHARE_HOLDER_INCREASE, DIRECTION=减持）。
pub async fn recent_reduce_set(http: &HttpClient, days: i64) -> AppResult<std::collections::HashSet<String>> {
    use chrono::{Local, Duration};
    let d1 = Local::now().format("%Y-%m-%d").to_string();
    let d0 = (Local::now() - Duration::days(days)).format("%Y-%m-%d").to_string();
    let filter = format!("(DIRECTION=\"减持\")(NOTICE_DATE>='{}')(NOTICE_DATE<='{}')", d0, d1);
    let rows = datacenter(http, "RPT_SHARE_HOLDER_INCREASE", &filter, 1000, "NOTICE_DATE").await?;
    Ok(rows.iter().map(|r| ss(r.get("SECURITY_CODE"))).filter(|c| !c.is_empty()).collect())
}

/// 未来 days 自然日解禁表：{code: 最大单笔解禁市值(亿)}（RPT_LIFT_STAGE）。
pub async fn upcoming_unlock(http: &HttpClient, days: i64) -> AppResult<std::collections::HashMap<String, f64>> {
    use chrono::{Local, Duration};
    let d0 = Local::now().format("%Y-%m-%d").to_string();
    let d1 = (Local::now() + Duration::days(days)).format("%Y-%m-%d").to_string();
    let filter = format!("(FREE_DATE>='{}')(FREE_DATE<='{}')", d0, d1);
    let rows = datacenter(http, "RPT_LIFT_STAGE", &filter, 1000, "LIFT_MARKET_CAP").await?;
    let mut out = std::collections::HashMap::new();
    for r in rows {
        let c = ss(r.get("SECURITY_CODE"));
        if c.is_empty() { continue; }
        let cap = sf(r.get("LIFT_MARKET_CAP")) / 10000.0; // 万元 -> 亿
        let e = out.entry(c).or_insert(0.0f64);
        if cap > *e { *e = cap; }
    }
    Ok(out)
}

/// 个股融资余额近 days 日是否连增（RPTA_WEB_RZRQ_GGMX，日级，元）。
/// 返回 {inc_days, ok: inc_days >= days-1}；失败 None。
pub async fn margin_streak(http: &HttpClient, code6: &str, days: usize) -> AppResult<Option<MarginStreak>> {
    let filter = format!("(SCODE=\"{}\")", code6);
    let rows = datacenter(http, "RPTA_WEB_RZRQ_GGMX", &filter, days + 1, "DATE").await?;
    if rows.len() < 2 {
        return Ok(None);
    }
    let vals: Vec<f64> = rows.iter().take(days + 1).map(|r| sf(r.get("RZYE"))).collect();
    let inc_days = vals.windows(2).filter(|w| w[1] > w[0]).count() as i32;
    Ok(Some(MarginStreak { inc_days, ok: inc_days >= days as i32 - 1 }))
}

#[derive(Clone, Debug)]
pub struct MarginStreak {
    pub inc_days: i32,
    pub ok: bool,
}

/// 指数日 K 成交额序列（亿元）：[(日期, 成交额)]，升序。
/// klines 字段：日期,开,收,高,低,成交量,成交额(元),振幅,涨跌幅,涨跌额,换手率
async fn index_daily_turnover_yi(http: &HttpClient, secid: &str) -> AppResult<Vec<(String, f64)>> {
    let url = "https://push2his.eastmoney.com/api/qt/stock/kline/get";
    let params = vec![
        ("secid", secid.to_string()),
        ("fields1", "f1,f2,f3,f4,f5,f6".to_string()),
        ("fields2", "f51,f52,f53,f54,f55,f56,f57,f58,f59,f60,f61".to_string()),
        ("klt", "101".to_string()),
        ("fqt", "0".to_string()),
        ("end", "20500101".to_string()),
        ("lmt", "10".to_string()),
    ];
    let text = http.get_eastmoney(url, &params, "https://quote.eastmoney.com/").await?;
    let json: Value = serde_json::from_str(&text)?;
    let klines = json["data"]["klines"].as_array().cloned().unwrap_or_default();
    let mut out = Vec::new();
    for line in &klines {
        let parts: Vec<&str> = line.as_str().unwrap_or("").split(',').collect();
        if parts.len() >= 7 {
            if let Ok(amt_yuan) = parts[6].trim().parse::<f64>() {
                out.push((parts[0].to_string(), amt_yuan / 1e8));
            }
        }
    }
    Ok(out)
}

/// 上一交易日「两市成交额」（亿元，上证指数+深证成指，与今日实时口径一致）。
/// 按 prev_trade_date 匹配最近一根不晚于该日期的日 K（兼容节假日）；任一指数失败返回 None。
pub async fn prev_two_market_turnover(http: &HttpClient, date: &str) -> Option<f64> {
    let prev = crate::domain::metrics::prev_trade_date(date);
    let sh = index_daily_turnover_yi(http, "1.000001").await.ok()?;
    let sz = index_daily_turnover_yi(http, "0.399001").await.ok()?;
    let pick = |rows: &[(String, f64)]| -> Option<f64> {
        rows.iter()
            .filter(|(d, _)| d.as_str() <= prev.as_str())
            .max_by(|a, b| a.0.cmp(&b.0))
            .map(|(_, v)| *v)
    };
    Some(pick(&sh)? + pick(&sz)?)
}

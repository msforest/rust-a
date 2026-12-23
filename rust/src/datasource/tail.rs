//! 尾盘买入专用数据源：同花顺强势股、东财涨幅榜/分钟资金流/所属板块涨幅/监控异动池、腾讯分钟 K。
//! 移植自 py/tail_market_buy.py；失败降级为空，不阻塞报告。
use crate::config;
use crate::datasource::eastmoney as em;
use crate::error::{AppError, AppResult};
use crate::infra::http::HttpClient;
use serde_json::Value;
use std::collections::HashSet;

/// 分钟 K 线
#[derive(Clone, Debug, Default)]
pub struct MinuteBar {
    pub datetime: String,
    pub open: f64,
    pub close: f64,
    pub high: f64,
    pub low: f64,
    pub volume: f64,
}

/// 同花顺实时强势股代码集合（http://zx.10jqka.com.cn/event/api/getharden/）
pub async fn ths_harden_codes(http: &HttpClient, date: &str) -> AppResult<HashSet<String>> {
    let url = format!(
        "http://zx.10jqka.com.cn/event/api/getharden/date/{}/orderby/date/orderway/desc/charset/GBK/",
        date
    );
    let text = http.get_text_with_ua(&url, None, config::DESKTOP_UA).await?;
    let json: Value = serde_json::from_str(&text)?;
    if json.get("errocode").and_then(|v| v.as_i64()).unwrap_or(0) != 0 {
        return Ok(HashSet::new());
    }
    let rows = json["data"].as_array().cloned().unwrap_or_default();
    Ok(rows.iter().take(200)
        .map(|it| em::ss(it.get("code")))
        .filter(|c| !c.is_empty())
        .collect())
}

/// 腾讯分钟 K 线（ifzq.gtimg.cn，period: m1/m5，count ≤ 241）
pub async fn tencent_minute_kline(
    http: &HttpClient,
    full_code: &str,
    period: &str,
    count: usize,
) -> AppResult<Vec<MinuteBar>> {
    let url = format!(
        "https://ifzq.gtimg.cn/appstock/app/kline/mkline?param={},{},,,{}",
        full_code, period, count
    );
    let text = http.get_text(&url, Some("https://gu.qq.com/")).await?;
    let json: Value = serde_json::from_str(&text)?;
    let arr = json["data"][full_code][period].as_array().cloned().unwrap_or_default();
    Ok(arr.iter().map(|it| MinuteBar {
        datetime: em::ss(it.get(0)),
        open: em::sf(it.get(1)),
        close: em::sf(it.get(2)),
        high: em::sf(it.get(3)),
        low: em::sf(it.get(4)),
        volume: em::sf(it.get(5)),
    }).collect())
}

/// 东财涨幅榜前 N 只（push2 主域名 + push2delay 降级），返回 [(code, name, pct)]
pub async fn em_gainers_clist(http: &HttpClient, top: usize) -> AppResult<Vec<(String, String, f64)>> {
    let hosts = ["https://push2.eastmoney.com", "https://push2delay.eastmoney.com"];
    let params = vec![
        ("pn", "1".to_string()),
        ("pz", "100".to_string()),
        ("po", "1".to_string()),
        ("np", "1".to_string()),
        ("fltt", "2".to_string()),
        ("invt", "2".to_string()),
        ("fid", "f3".to_string()),
        ("fs", "m:0+t:6,m:1+t:6,m:3+t:3".to_string()),
        ("fields", "f12,f14,f3".to_string()),
    ];
    for host in hosts {
        let url = format!("{}/api/qt/clist/get", host);
        if let Ok(text) = http.get_eastmoney(&url, &params, "https://quote.eastmoney.com/").await {
            if let Ok(json) = serde_json::from_str::<Value>(&text) {
                let diff = json["data"]["diff"].as_array().cloned().unwrap_or_default();
                let rows: Vec<(String, String, f64)> = diff.iter().map(|it| (
                    em::ss(it.get("f12")),
                    em::ss(it.get("f14")),
                    em::sf(it.get("f3")),
                )).filter(|(c, _, _)| !c.is_empty()).take(top).collect();
                if !rows.is_empty() { return Ok(rows); }
            }
        }
    }
    Err(AppError::DataSource("东财涨幅榜返回空".into()))
}

/// 东财个股分钟级主力净流入序列（元），按时间正序
pub async fn em_stock_minute_flow(http: &HttpClient, code6: &str) -> AppResult<Vec<f64>> {
    let secid = format!("{}.{}", em_secid_prefix(code6), code6);
    let url = "https://push2.eastmoney.com/api/qt/stock/fflow/kline/get";
    let params = vec![
        ("secid", secid),
        ("klt", "1".to_string()),
        ("fields1", "f1,f2,f3,f7".to_string()),
        ("fields2", "f51,f52,f53,f54,f55,f56,f57".to_string()),
    ];
    let text = http.get_eastmoney(url, &params, "https://quote.eastmoney.com/").await?;
    let json: Value = serde_json::from_str(&text)?;
    let klines = json["data"]["klines"].as_array().cloned().unwrap_or_default();
    Ok(klines.iter().map(|line| {
        let parts: Vec<&str> = line.as_str().unwrap_or("").split(',').collect();
        parts.get(1).and_then(|s| s.trim().parse::<f64>().ok()).unwrap_or(0.0)
    }).collect())
}

/// 东财个股所属板块涨幅参考（取绝对值最大的板块涨跌幅）
pub async fn em_stock_board_change(http: &HttpClient, code6: &str) -> AppResult<f64> {
    let secid = format!("{}.{}", em_secid_prefix(code6), code6);
    let url = "https://push2.eastmoney.com/api/qt/slist/get";
    let params = vec![
        ("fltt", "2".to_string()),
        ("invt", "2".to_string()),
        ("secid", secid),
        ("spt", "3".to_string()),
        ("pi", "0".to_string()),
        ("pz", "200".to_string()),
        ("po", "1".to_string()),
        ("fields", "f12,f14,f3,f128".to_string()),
    ];
    let text = http.get_eastmoney(url, &params, "https://quote.eastmoney.com/").await?;
    let json: Value = serde_json::from_str(&text)?;
    let diff = &json["data"]["diff"];
    let items: Vec<Value> = if let Some(map) = diff.as_object() {
        map.values().cloned().collect()
    } else {
        diff.as_array().cloned().unwrap_or_default()
    };
    let mut best = 0.0f64;
    for it in items {
        let chg = em::sf(it.get("f3"));
        if chg.abs() > best.abs() { best = chg; }
    }
    Ok(best)
}

/// 监控池 + 日内异动池标的集合
pub async fn em_monitor_anomaly_codes(http: &HttpClient) -> AppResult<HashSet<String>> {
    let mut out = HashSet::new();
    for report in ["RPT_STOCK_MONITOR", "RPT_PRICE_ANOMALY"] {
        if let Ok(rows) = em::datacenter(http, report, "", 200, "").await {
            for r in rows {
                let c = em::ss(r.get("SECURITY_CODE"));
                if !c.is_empty() { out.insert(c); }
            }
        }
    }
    Ok(out)
}

fn em_secid_prefix(code6: &str) -> &'static str {
    if code6.starts_with('5') || code6.starts_with('6') || code6.starts_with('9') { "1" } else { "0" }
}

/// 腾讯带市场前缀代码（sh/sz）
pub fn tencent_full_code(code6: &str) -> String {
    let prefix = if code6.starts_with('5') || code6.starts_with('6') || code6.starts_with('9') {
        "sh"
    } else {
        "sz"
    };
    format!("{}{}", prefix, code6)
}

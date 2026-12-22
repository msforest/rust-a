//! 同花顺备源：行业板块、涨停题材归因、北向资金。
use crate::domain::model::*;
use crate::error::{AppError, AppResult};
use crate::infra::http::HttpClient;
use scraper::{Html, Selector};
use serde_json::Value;

fn sf(s: &str) -> Option<f64> {
    let cleaned = s.trim().replace('%', "").replace(',', "");
    if cleaned.is_empty() || cleaned == "-" {
        return None;
    }
    cleaned.parse::<f64>().ok()
}

/// 同花顺行业板块主页（服务端渲染表格），返回 (name, change_pct, turnover_yi)
pub async fn industry_rows(http: &HttpClient) -> AppResult<Vec<BoardRow>> {
    let url = "https://q.10jqka.com.cn/thshy/index/field/199112/order/desc/page/1/ajax/1/";
    let html = http.get_text(url, Some("https://q.10jqka.com.cn/thshy/")).await?;
    let doc = Html::parse_document(&html);
    let tr_sel = Selector::parse("table tbody tr").map_err(|e| AppError::Parse(e.to_string()))?;
    let td_sel = Selector::parse("td").map_err(|e| AppError::Parse(e.to_string()))?;
    let mut out = Vec::new();
    for tr in doc.select(&tr_sel) {
        let cells: Vec<String> = tr.select(&td_sel)
            .map(|td| td.text().collect::<String>().trim().to_string())
            .collect();
        if cells.len() < 4 {
            continue;
        }
        // 同花顺行业表列：序号/行业/涨跌幅/成交额/上涨家数/下跌家数/领涨股...
        if let Some(chg) = sf(&cells[2]) {
            out.push(BoardRow {
                code: String::new(),
                name: cells[1].clone(),
                change_pct: chg,
                turnover_yi: sf(&cells[3]),
                src: Some("ths".into()),
            });
        }
    }
    if out.is_empty() {
        return Err(AppError::DataSource("同花顺行业备源返回空".into()));
    }
    Ok(out)
}

/// 涨停题材归因（data.10jqka.com.cn limit_up_pool API）
pub async fn limit_up_themes(http: &HttpClient, date_ymd: &str) -> AppResult<ThemeStat> {
    let url = format!(
        "https://data.10jqka.com.cn/dataapi/limit_up/limit_up_pool?page=1&limit=200&date={}&field=199112,10,9001,330323,330324,330325,9002,330329,133971,133970,1968584,3475914,9003,9004&filter=HS,GEM2STAR&order_field=330324&order_type=0",
        date_ymd
    );
    let text = http.get_text(&url, Some("https://data.10jqka.com.cn/")).await?;
    let json: Value = serde_json::from_str(&text)?;
    let info = json["data"]["info"].as_array().cloned().unwrap_or_default();

    use std::collections::HashMap;
    let mut themes: HashMap<String, usize> = HashMap::new();
    let mut boards: HashMap<String, usize> = HashMap::new();
    for it in &info {
        let reason = it["reason_type"].as_str().unwrap_or("");
        for t in reason.split('+') {
            let t = t.trim();
            if !t.is_empty() {
                *themes.entry(t.to_string()).or_insert(0) += 1;
            }
        }
        let bt = it["limit_up_type"].as_str().unwrap_or("其他");
        *boards.entry(bt.to_string()).or_insert(0) += 1;
    }
    let mut theme_vec: Vec<(String, usize)> = themes.into_iter().collect();
    theme_vec.sort_by(|a, b| b.1.cmp(&a.1));
    theme_vec.truncate(8);
    let board_vec: Vec<(String, usize)> = boards.into_iter().collect();
    Ok(ThemeStat {
        themes: theme_vec,
        board_types: board_vec,
        count: info.len(),
    })
}

/// 涨停揭秘个股级题材归因（个股级列表，供板块龙头 Layer 2 成员匹配）。
/// 返回 [{code, name, reason(题材,+号组合), limit_days}]，失败返回空。
pub async fn limit_up_stocks(http: &HttpClient, date_ymd: &str) -> AppResult<Vec<crate::domain::sector_leader::Member>> {
    let url = format!(
        "https://data.10jqka.com.cn/dataapi/limit_up/limit_up_pool?page=1&limit=200&date={}&field=199112,10,9001,330323,330324,330325,9002,330329,133971,133970,1968584,3475914,9003,9004&filter=HS,GEM2STAR&order_field=330324&order_type=0",
        date_ymd
    );
    let text = http.get_text(&url, Some("https://data.10jqka.com.cn/")).await?;
    let json: Value = serde_json::from_str(&text)?;
    let info = json["data"]["info"].as_array().cloned().unwrap_or_default();
    let sval = |v: Option<&Value>| -> String {
        match v {
            Some(Value::String(s)) => s.clone(),
            Some(Value::Number(n)) => n.to_string(),
            _ => String::new(),
        }
    };
    let fval = |v: Option<&Value>| -> f64 {
        match v {
            Some(Value::Number(n)) => n.as_f64().unwrap_or(0.0),
            Some(Value::String(s)) => s.parse().unwrap_or(0.0),
            _ => 0.0,
        }
    };
    Ok(info.iter().map(|it| {
        let code = {
            let c = sval(it.get("code"));
            if c.is_empty() { sval(it.get("stock_code")) } else { c }
        };
        let name = {
            let n = sval(it.get("name"));
            if n.is_empty() { sval(it.get("stock_name")) } else { n }
        };
        let ld = fval(it.get("limit_up_days")).max(fval(it.get("lbc")));
        crate::domain::sector_leader::Member {
            code,
            name,
            reason: sval(it.get("reason_type")),
            limit_days: if ld > 0.0 { ld as i32 } else { 1 },
            ..Default::default()
        }
    }).filter(|m| !m.code.is_empty()).collect())
}

/// 北向资金（同花顺 hsgtApi dayChart）
pub async fn northbound(http: &HttpClient) -> AppResult<NorthBound> {
    let url = "https://data.hexin.cn/market/hsgtApi/method/dayChart/";
    let text = http.get_text(url, Some("https://data.10jqka.com.cn/")).await?;
    let json: Value = serde_json::from_str(&text)?;
    let hgt = json["hgt"].as_array().cloned().unwrap_or_default();
    let sgt = json["sgt"].as_array().cloned().unwrap_or_default();
    let last_nonnull = |arr: &[Value]| -> Option<f64> {
        arr.iter().rev().find_map(|v| v.as_f64())
    };
    Ok(NorthBound {
        hgt_close: last_nonnull(&hgt),
        sgt_close: last_nonnull(&sgt),
    })
}

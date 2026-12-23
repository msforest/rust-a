//! 早盘专用数据源：腾讯美股指数、新浪外盘/国内期货、华尔街见闻、央视《新闻联播》。
//! 移植自 py/daily_morning_review.py；每个源失败降级为空，不阻塞报告。
use crate::error::AppResult;
use crate::infra::http::HttpClient;
use chrono::{FixedOffset, NaiveDate, TimeZone};
use regex::Regex;
use serde_json::Value;
use std::collections::HashMap;

/// 腾讯行情通用条目
#[derive(Clone, Debug, Default)]
pub struct Quote {
    pub name: String,
    pub price: f64,
    pub change_amt: f64,
    pub change_pct: f64,
    pub time: String,
    pub amount_wan: Option<f64>,
}

/// 新浪期货/外盘条目
#[derive(Clone, Debug, Default)]
pub struct FutureQuote {
    pub label: String,
    pub name: String,
    pub last: Option<f64>,
    pub chg: Option<f64>,
    pub chg_pct: Option<f64>,
    pub time: String,
}

/// 简讯条目（华尔街见闻）
#[derive(Clone, Debug, Default)]
pub struct NewsItem {
    pub time: String,
    pub title: String,
    pub content: String,
    pub importance: i64,
}

/// 宏观日历条目
#[derive(Clone, Debug, Default)]
pub struct MacroEvent {
    pub time: String,
    pub country: String,
    pub kind: String,
    pub title: String,
    pub forecast: String,
    pub previous: String,
}

fn sf(s: &str) -> Option<f64> {
    let t = s.trim();
    if t.is_empty() || t == "-" || t == "--" { None } else { t.parse().ok() }
}

fn sval(v: Option<&Value>) -> String {
    match v {
        Some(Value::String(s)) => s.clone(),
        Some(Value::Number(n)) => n.to_string(),
        _ => String::new(),
    }
}

/// 腾讯美股三大指数 + 纳斯达克中国金龙指数（一次批量 GBK 请求）
pub async fn us_indices(http: &HttpClient) -> AppResult<Vec<(String, Quote)>> {
    let codes = ["usDJI", "usIXIC", "usINX", "usHXC"];
    let url = format!("https://qt.gtimg.cn/q={}", codes.join(","));
    let raw = http.get_gbk(&url).await?;
    let mut out = Vec::new();
    for line in raw.trim().split(';') {
        if !line.contains('=') || !line.contains('"') { continue; }
        let key = line.split('=').next().unwrap_or("").trim().replace("v_", "");
        let inner = match line.split('"').nth(1) { Some(v) => v, None => continue };
        let f: Vec<&str> = inner.split('~').collect();
        if f.len() < 33 { continue; }
        out.push((key, Quote {
            name: f[1].to_string(),
            price: sf(f[3]).unwrap_or(0.0),
            change_amt: sf(f[31]).unwrap_or(0.0),
            change_pct: sf(f[32]).unwrap_or(0.0),
            time: f.get(30).unwrap_or(&"").to_string(),
            amount_wan: f.get(37).and_then(|s| sf(s)),
        }));
    }
    Ok(out)
}

/// 新浪 hq_str_ 通用解析：code -> 逗号分隔字段
async fn sina_fields(http: &HttpClient, codes: &[&str]) -> AppResult<HashMap<String, Vec<String>>> {
    let url = format!("https://hq.sinajs.cn/list={}", codes.join(","));
    let text = http.get_gbk_with_referer(&url, Some("https://finance.sina.com.cn/")).await?;
    let re = Regex::new(r#"var hq_str_([^=]+)="([^"]*)""#).unwrap();
    let mut out = HashMap::new();
    for cap in re.captures_iter(&text) {
        let key = cap.get(1).map(|m| m.as_str()).unwrap_or("").to_string();
        let body = cap.get(2).map(|m| m.as_str()).unwrap_or("");
        out.insert(key, body.split(',').map(|s| s.to_string()).collect());
    }
    Ok(out)
}

fn pct_chg(last: Option<f64>, pre: Option<f64>) -> (Option<f64>, Option<f64>) {
    match (last, pre) {
        (Some(l), Some(p)) if p != 0.0 => {
            let d = ((l - p) * 100.0).round() / 100.0;
            let r = ((l - p) / p * 10000.0).round() / 100.0;
            (Some(d), Some(r))
        }
        _ => (None, None),
    }
}

/// 新浪 hf_ 外盘：A50 期指、伦敦金现、NYMEX 原油
pub async fn sina_overseas(http: &HttpClient) -> AppResult<Vec<FutureQuote>> {
    let specs = [
        ("hf_CHA50CFD", "A50期指"),
        ("hf_XAU", "伦敦金现"),
        ("hf_CL", "NYMEX原油"),
    ];
    let codes: Vec<&str> = specs.iter().map(|(c, _)| *c).collect();
    let map = sina_fields(http, &codes).await?;
    Ok(specs.iter().map(|(code, label)| {
        let f = map.get(*code).cloned().unwrap_or_default();
        if f.len() < 14 || f[0].is_empty() {
            return FutureQuote { label: label.to_string(), ..Default::default() };
        }
        let last = sf(&f[0]);
        let pre = sf(&f[7]);
        let (chg, chg_pct) = pct_chg(last, pre);
        let time = if f.len() > 12 { format!("{} {}", f[12], f[6]) } else { String::new() };
        FutureQuote {
            label: label.to_string(),
            name: f.get(13).cloned().unwrap_or_default(),
            last, chg, chg_pct, time,
        }
    }).collect())
}

/// 新浪 nf_ 国内期货主力连续（商品含夜盘，中金所无夜盘）
pub async fn sina_futures_night(http: &HttpClient) -> AppResult<Vec<FutureQuote>> {
    let specs = [
        ("CU0", "沪铜"), ("AU0", "沪金"), ("RB0", "螺纹钢"),
        ("SC0", "原油INE"), ("M0", "豆粕"), ("IF0", "沪深300期指"),
    ];
    let codes: Vec<String> = specs.iter().map(|(c, _)| format!("nf_{}", c)).collect();
    let refs: Vec<&str> = codes.iter().map(|s| s.as_str()).collect();
    let map = sina_fields(http, &refs).await?;
    Ok(specs.iter().map(|(code, label)| {
        let key = format!("nf_{}", code);
        let f = map.get(&key).cloned().unwrap_or_default();
        let mut row = FutureQuote { label: label.to_string(), ..Default::default() };
        if f.len() >= 50 && !f[49].is_empty() {
            // 中金所：名称在尾部
            let last = sf(&f[3]);
            let pre = sf(&f[14]);
            let (chg, chg_pct) = pct_chg(last, pre);
            row.name = f[49].clone();
            row.last = last;
            row.chg = chg;
            row.chg_pct = chg_pct;
            row.time = format!("{} {}", f.get(36).unwrap_or(&String::new()), f.get(37).unwrap_or(&String::new()));
        } else if f.len() >= 18 && !f[0].is_empty() {
            // 商品：名称在首部
            let last = sf(&f[8]);
            let pre = sf(&f[10]);
            let (chg, chg_pct) = pct_chg(last, pre);
            let clock = format!("{:0>6}", f[1].trim());
            let hm = format!("{}:{}", &clock[..2], &clock[2..4]);
            row.name = f[0].clone();
            row.last = last;
            row.chg = chg;
            row.chg_pct = chg_pct;
            row.time = format!("{} {}", f.get(17).unwrap_or(&String::new()), hm);
        }
        row
    }).collect())
}

/// 华尔街见闻 7×24 快讯（importance/score: 2 为头条级）
pub async fn wscn_lives(http: &HttpClient, limit: usize) -> AppResult<Vec<NewsItem>> {
    let url = format!("https://api-one-wscn.awtmt.com/apiv1/content/lives?channel=global-channel&limit={}", limit);
    let text = http.get_text(&url, None).await?;
    let json: Value = serde_json::from_str(&text)?;
    let items = json["data"]["items"].as_array().cloned().unwrap_or_default();
    let tz = FixedOffset::east_opt(8 * 3600).unwrap();
    let mut out = Vec::new();
    for it in items {
        let stamp = match it.get("display_time").and_then(|v| v.as_i64()) {
            Some(n) => n,
            None => continue,
        };
        let time = tz.timestamp_opt(stamp, 0).single()
            .map(|dt| dt.format("%m-%d %H:%M").to_string())
            .unwrap_or_default();
        out.push(NewsItem {
            time,
            title: sval(it.get("title")),
            content: sval(it.get("content_text")).trim().to_string(),
            importance: it.get("score").and_then(|v| v.as_i64()).unwrap_or(0),
        });
    }
    Ok(out)
}

/// 华尔街见闻全球宏观日历（指定日 importance >= 3）
pub async fn wscn_macro(http: &HttpClient, date: &str, min_importance: i64) -> AppResult<Vec<MacroEvent>> {
    let day = match NaiveDate::parse_from_str(date, "%Y-%m-%d") {
        Ok(d) => d,
        Err(_) => return Ok(Vec::new()),
    };
    let tz = FixedOffset::east_opt(8 * 3600).unwrap();
    let begin = tz.from_local_datetime(&day.and_hms_opt(0, 0, 0).unwrap()).single()
        .map(|d| d.timestamp()).unwrap_or(0);
    let finish = tz.from_local_datetime(&day.and_hms_opt(23, 59, 59).unwrap()).single()
        .map(|d| d.timestamp()).unwrap_or(0);
    let url = format!("https://api-one-wscn.awtmt.com/apiv1/finance/macrodatas?start={}&end={}", begin, finish);
    let text = http.get_text(&url, None).await?;
    let json: Value = serde_json::from_str(&text)?;
    let items = json["data"]["items"].as_array().cloned().unwrap_or_default();
    let mut out: Vec<MacroEvent> = Vec::new();
    for it in items {
        let level = match it.get("importance").and_then(|v| v.as_i64()) {
            Some(n) if n >= min_importance => n,
            _ => continue,
        };
        let _ = level;
        let stamp = match it.get("public_date").and_then(|v| v.as_i64()) {
            Some(n) => n,
            None => continue,
        };
        let time = tz.timestamp_opt(stamp, 0).single()
            .map(|dt| dt.format("%H:%M").to_string())
            .unwrap_or_default();
        let kind = match sval(it.get("calendar_type")).as_str() {
            "FD" => "数据",
            "FE" => "事件",
            _ => "",
        };
        out.push(MacroEvent {
            time,
            country: sval(it.get("country")),
            kind: kind.to_string(),
            title: sval(it.get("title")),
            forecast: sval(it.get("forecast")),
            previous: sval(it.get("previous")),
        });
    }
    out.sort_by(|a, b| a.time.cmp(&b.time));
    Ok(out)
}

/// 央视《新闻联播》条目标题：往前找 1~2 天，返回 (发布日期, 标题列表)
pub async fn cctv_titles(http: &HttpClient, date: &str) -> AppResult<Option<(String, Vec<String>)>> {
    use chrono::Duration;
    let base = match NaiveDate::parse_from_str(date, "%Y-%m-%d") {
        Ok(d) => d,
        Err(_) => return Ok(None),
    };
    let href_re = Regex::new(r#"href="([^"]*/VIDE[^"]+)""#).unwrap();
    let title_attr_re = Regex::new(r#"title="([^"]+)""#).unwrap();
    let title_div_re = Regex::new(r#"class="title">(.*?)</div>"#).unwrap();
    let anchor_re = Regex::new(r#"<a[^>]*>(.*?)</a>"#).unwrap();
    let tag_re = Regex::new(r"<[^>]+>").unwrap();
    let full_re = Regex::new(r"《新闻联播》\s*\d{8}|新闻联播完整版").unwrap();
    let clean = |s: &str| -> String {
        let no_tags = tag_re.replace_all(s, "");
        let unescaped = no_tags.replace("&nbsp;", " ").replace("&amp;", "&")
            .replace("&lt;", "<").replace("&gt;", ">").replace("&quot;", "\"");
        unescaped.trim().trim_start_matches("[视频]").trim().to_string()
    };
    for offset in 1..=2 {
        let d = base - Duration::days(offset);
        let ymd = d.format("%Y%m%d").to_string();
        let url = format!("https://tv.cctv.com/lm/xwlb/day/{}.shtml", ymd);
        let html = match http.get_text(&url, None).await {
            Ok(h) => h,
            Err(_) => continue,
        };
        let mut titles = Vec::new();
        for chunk in html.split("<li").skip(1) {
            if !href_re.is_match(chunk) { continue; }
            let raw = title_attr_re.captures(chunk)
                .or_else(|| title_div_re.captures(chunk))
                .or_else(|| anchor_re.captures(chunk));
            let t = clean(raw.map(|c| c.get(1).map(|m| m.as_str()).unwrap_or("")).unwrap_or(""));
            if t.is_empty() || full_re.is_match(&t) { continue; }
            titles.push(t);
        }
        if !titles.is_empty() {
            return Ok(Some((d.format("%Y-%m-%d").to_string(), titles)));
        }
    }
    Ok(None)
}

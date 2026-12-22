//! 财联社电报快讯（催化参考）：需 md5(sha1(qs)) 签名。
//! 移植自 fund_sector_leader.py::cls_telegraph。rn>50 返回空，上限 50。
use crate::error::{AppError, AppResult};
use crate::infra::http::HttpClient;
// md-5 与 sha1 均 re-export 同一个 digest::Digest trait，单个导入即可同时覆盖两者
use serde_json::Value;

/// 返回 [(time "MM-DD HH:MM", title)]，失败返回空 Vec（不抛错，快讯为可选章节）。
pub async fn telegraph(http: &HttpClient, limit: usize) -> AppResult<Vec<(String, String)>> {
    let rn = limit.min(50).max(1);
    let rn_str = rn.to_string();
    let params: Vec<(&str, &str)> = vec![
        ("appName", "CailianpressWeb"),
        ("os", "web"),
        ("sv", "7.7.5"),
        ("last_time", ""),
        ("refresh_type", "1"),
        ("rn", rn_str.as_str()),
    ];
    // 按 key 排序拼 qs（与 Python sorted(params) 一致）
    let mut pairs = params;
    pairs.sort_by(|a, b| a.0.cmp(b.0));
    let qs = pairs.iter()
        .map(|(k, v)| format!("{}={}", k, v))
        .collect::<Vec<_>>()
        .join("&");

    // sign = md5( sha1(qs).hexdigest() )
    // 用完全限定路径调用各 crate 的 Digest trait，避免同名 trait 的导入歧义。
    let sha1_hex = {
        let mut h = <sha1::Sha1 as sha1::Digest>::new();
        <sha1::Sha1 as sha1::Digest>::update(&mut h, qs.as_bytes());
        hex::encode(<sha1::Sha1 as sha1::Digest>::finalize(h))
    };
    let sign = {
        let mut h = <md5::Md5 as md5::Digest>::new();
        <md5::Md5 as md5::Digest>::update(&mut h, sha1_hex.as_bytes());
        hex::encode(<md5::Md5 as md5::Digest>::finalize(h))
    };

    let url = format!("https://www.cls.cn/v1/roll/get_roll_list?{}&sign={}", qs, sign);
    let text = match http.get_text(&url, Some("https://www.cls.cn/")).await {
        Ok(t) => t,
        Err(_) => return Ok(Vec::new()),
    };
    let json: Value = match serde_json::from_str(&text) {
        Ok(v) => v,
        Err(e) => return Err(AppError::Parse(format!("财联社快讯解析失败: {}", e))),
    };
    let roll = json["data"]["roll_data"].as_array().cloned().unwrap_or_default();
    let mut out: Vec<(String, String)> = Vec::new();
    for item in &roll {
        let title = {
            let t = item.get("title").and_then(|v| v.as_str()).unwrap_or("");
            if t.is_empty() {
                item.get("brief").and_then(|v| v.as_str()).unwrap_or("")
            } else {
                t
            }
        };
        if title.is_empty() {
            continue;
        }
        let time = match item.get("ctime").and_then(|v| v.as_i64()) {
            Some(ts) if ts > 0 => {
                use chrono::{Local, TimeZone};
                match Local.timestamp_opt(ts, 0).single() {
                    Some(dt) => dt.format("%m-%d %H:%M").to_string(),
                    None => String::new(),
                }
            }
            _ => String::new(),
        };
        out.push((time, title.to_string()));
    }
    Ok(out.into_iter().take(limit).collect())
}

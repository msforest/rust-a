//! 财联社电报快讯（催化参考）：需 md5(sha1(qs)) 签名 + 桌面 UA。
//! 移植自 fund_sector_leader.py::cls_telegraph。rn>50 返回空，上限 50。
//! ⚠️ 移动端 UA 会被 302 重定向到 s.cls.cn/openapp/open.html（HTML），导致解析失败。
use crate::config;
use crate::error::AppResult;
use crate::infra::http::HttpClient;
// md-5 与 sha1 均 re-export 同一个 digest::Digest trait，单个导入即可同时覆盖两者
use serde_json::Value;

/// 计算财联社签名：md5(sha1(qs).hexdigest())
fn sign(qs: &str) -> String {
    let sha1_hex = {
        let mut h = <sha1::Sha1 as sha1::Digest>::new();
        <sha1::Sha1 as sha1::Digest>::update(&mut h, qs.as_bytes());
        hex::encode(<sha1::Sha1 as sha1::Digest>::finalize(h))
    };
    let mut h = <md5::Md5 as md5::Digest>::new();
    <md5::Md5 as md5::Digest>::update(&mut h, sha1_hex.as_bytes());
    hex::encode(<md5::Md5 as md5::Digest>::finalize(h))
}

/// 返回 [(time "MM-DD HH:MM", title)]，失败返回空 Vec（不抛错，快讯为可选章节）。
pub async fn telegraph(http: &HttpClient, limit: usize) -> AppResult<Vec<(String, String)>> {
    let rows = telegraph_with_ts(http, limit).await?;
    Ok(rows.into_iter()
        .map(|(t, title)| (t.get(5..16).unwrap_or(&t).to_string(), title))
        .collect())
}

/// 返回 [(time "YYYY-MM-DD HH:MM:SS", title)]，供早盘按时间窗过滤隔夜快讯。
pub async fn telegraph_with_ts(http: &HttpClient, limit: usize) -> AppResult<Vec<(String, String)>> {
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

    let url = format!("https://www.cls.cn/v1/roll/get_roll_list?{}&sign={}", qs, sign(&qs));
    // 必须用桌面 UA：全局 Android UA 会被财联社重定向到 App 下载页
    let text = match http.get_text_with_ua(&url, Some("https://www.cls.cn/"), config::DESKTOP_UA).await {
        Ok(t) => t,
        Err(e) => {
            log::warn!("财联社快讯请求失败: {}", e);
            return Ok(Vec::new());
        }
    };
    let json: Value = match serde_json::from_str(&text) {
        Ok(v) => v,
        Err(e) => {
            log::warn!("财联社快讯解析失败(可能被重定向到下载页): {}", e);
            return Ok(Vec::new());
        }
    };
    if json.get("errno").and_then(|v| v.as_i64()).unwrap_or(0) != 0 {
        log::warn!("财联社快讯返回错误: {}", json["msg"]);
        return Ok(Vec::new());
    }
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
                    Some(dt) => dt.format("%Y-%m-%d %H:%M:%S").to_string(),
                    None => String::new(),
                }
            }
            _ => String::new(),
        };
        out.push((time, title.to_string()));
    }
    Ok(out.into_iter().take(limit).collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_sign_matches_python() {
        let qs = "appName=CailianpressWeb&last_time=&os=web&refresh_type=1&rn=12&sv=7.7.5";
        assert_eq!(sign(qs), "d52ef8a6b5d6afb2837dc42b78763080");
    }
}

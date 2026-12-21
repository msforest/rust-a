//! 腾讯财经数据源：主要指数实时行情、日 K 成交量。
//! 接口 qt.gtimg.cn 返回 GBK 编码；ifzq.gtimg.cn 返回 JSON（不封 IP）。
use crate::config;
use crate::domain::model::IndexQuote;
use crate::error::{AppError, AppResult};
use crate::infra::http::HttpClient;

const INDEX_CODES: &[&str] = &[
    "sh000001", "sh000016", "sz399001", "sh000688",
    "sz399006", "sh000300", "sh000905", "sh000852",
];

fn safe_float(s: &str) -> f64 {
    s.trim().parse::<f64>().unwrap_or(0.0)
}

/// 获取主要指数行情
pub async fn get_indices(http: &HttpClient) -> AppResult<Vec<IndexQuote>> {
    let url = format!(
        "{}/q={}",
        config::DataSourceConfig::default().tencent_quote_host,
        INDEX_CODES.join(",")
    );
    let raw = http.get_gbk(&url).await?;
    let mut out = Vec::new();

    for line in raw.trim().split(';') {
        if !line.contains('=') || !line.contains('"') {
            continue;
        }
        let inner = match line.split('"').nth(1) {
            Some(v) => v,
            None => continue,
        };
        let vals: Vec<&str> = inner.split('~').collect();
        if vals.len() < 53 {
            continue;
        }
        let pb = vals[39].trim().parse::<f64>().ok();
        let turnover_yi = {
            let v = safe_float(vals[37]);
            if v != 0.0 { Some(v / 10000.0) } else { None }
        };
        let turnover_pct = vals[43].trim().parse::<f64>().ok();
        out.push(IndexQuote {
            name: vals[1].to_string(),
            price: safe_float(vals[3]),
            change_pct: safe_float(vals[32]),
            change_amt: safe_float(vals[31]),
            pb,
            dividend_yield: vals.get(46).map(|s| safe_float(s)).unwrap_or(0.0),
            turnover_yi,
            turnover_pct,
        });
    }

    if out.is_empty() {
        return Err(AppError::DataSource("腾讯指数接口返回空".into()));
    }
    Ok(out)
}

/// 获取指数日 K 成交量序列（最近 count 根），返回成交量 vec
pub async fn index_volumes(http: &HttpClient, code: &str, count: usize) -> AppResult<Vec<f64>> {
    for host in config::TENCENT_KLINE_HOSTS {
        let url = format!(
            "{}/appstock/app/fqkline/get?param={},day,,,{},",
            host, code, count
        );
        let text = match http.get_text(&url, Some("https://gu.qq.com/")).await {
            Ok(t) => t,
            Err(_) => continue,
        };
        let json: serde_json::Value = match serde_json::from_str(&text) {
            Ok(v) => v,
            Err(_) => continue,
        };
        let node = &json["data"][code];
        let arr = node["day"].as_array()
            .or_else(|| node["qfqday"].as_array());
        if let Some(arr) = arr {
            let vols: Vec<f64> = arr.iter()
                .filter_map(|item| item.get(5).and_then(|v| v.as_str()))
                .map(|s| safe_float(s))
                .collect();
            if !vols.is_empty() {
                return Ok(vols);
            }
        }
    }
    Err(AppError::DataSource(format!("腾讯日K {} 请求失败", code)))
}

/// 两市量比（上证+深证 最新量 / 前 5 日均量，取平均）
pub async fn volume_ratio(http: &HttpClient) -> Option<f64> {
    let mut parts = Vec::new();
    for code in ("sh000001", "sz399001") {
        if let Ok(vols) = index_volumes(http, code, 7).await {
            if vols.len() >= 6 {
                let last = *vols.last().unwrap();
                let avg5: f64 = vols[vols.len() - 6..vols.len() - 1].iter().sum::<f64>() / 5.0;
                if avg5 > 0.0 {
                    parts.push(last / avg5);
                }
            }
        }
    }
    if parts.is_empty() {
        None
    } else {
        Some((parts.iter().sum::<f64>() / parts.len() as f64 * 100.0).round() / 100.0)
    }
}

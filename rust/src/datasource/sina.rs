//! 新浪备源：概念板块分类（newFLJK.php param=class）。
use crate::domain::model::BoardRow;
use crate::error::{AppError, AppResult};
use crate::infra::http::HttpClient;
use serde_json::Value;

fn num(s: &str) -> Option<f64> {
    let c = s.trim().replace('%', "").replace(',', "");
    if c.is_empty() || c == "-" { None } else { c.parse().ok() }
}

/// 新浪概念分类，返回全部概念行（含涨跌幅）
pub async fn concept_rows(http: &HttpClient) -> AppResult<Vec<BoardRow>> {
    let url = "https://money.finance.sina.com.cn/q/view/newFLJK.php?param=class";
    let text = http.get_text(url, Some("https://finance.sina.com.cn/")).await?;
    let body = match text.split_once('=') {
        Some((_, b)) => b.trim().trim_end_matches(';'),
        None => return Err(AppError::Parse("新浪概念返回格式异常".into())),
    };
    let json: Value = serde_json::from_str(body)?;
    let mut out = Vec::new();
    if let Some(map) = json.as_object() {
        for (key, val) in map {
            let row = val.as_str().unwrap_or("");
            let f: Vec<&str> = row.split(',').collect();
            if f.len() < 13 {
                continue;
            }
            if let Some(chg) = num(f[5]) {
                let amt = num(f[7]);
                out.push(BoardRow {
                    code: key.clone(),
                    name: f[1].to_string(),
                    change_pct: chg,
                    turnover_yi: amt.map(|a| a / 1e8),
                    src: Some("sina".into()),
                });
            }
        }
    }
    if out.is_empty() {
        return Err(AppError::DataSource("新浪概念备源返回空".into()));
    }
    Ok(out)
}

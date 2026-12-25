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
    // 新浪 newFLJK.php 返回 charset=gbk，必须按 GBK 解码；按 UTF-8 读会让概念名变成乱码
    let text = http
        .get_gbk_with_referer(url, Some("https://finance.sina.com.cn/"))
        .await?;
    let body = match text.split_once('=') {
        Some((_, b)) => b.trim().trim_end_matches(';'),
        None => return Err(AppError::Parse("新浪概念返回格式异常".into())),
    };
    parse_concept_rows(body)
}

fn parse_concept_rows(body: &str) -> AppResult<Vec<BoardRow>> {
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn gbk_concept_name_decodes_to_chinese() {
        // 新浪 newFLJK.php 实际响应片段（GBK 字节）：key,名称,家数,均价,均价涨跌,涨跌幅%,...,领涨股名
        let gbk_bytes = b"var S_Finance_bankuai_class = {\"gn_hwqc\":\"gn_hwqc,\xbbaa\xceaa\xc6fb\xb3\xb5,97,19.6654,-0.8124,-3.9672,1507323635,24036403659,sz002101,10.010,10.660,0.970,\xb9\xe3\xb6\xab\xba\xe8\xcd\xbc\",\"gn_hwhs\":\"gn_hwhs,\xbbaa\xceaa\xba\xa3\xcb\xbf,50,10.0,0.1,1.23,100,1000000,sz000001,10.0,10.0,0.1,\xc6\xbd\xb0\xb2\xd2\xf8\xd0\xd0\"}";
        let (text, _, _) = encoding_rs::GBK.decode(gbk_bytes);
        let body = text.split_once('=').unwrap().1.trim();
        let rows = parse_concept_rows(body).unwrap();
        assert_eq!(rows.len(), 2);
        assert_eq!(rows[0].name, "华为汽车");
        assert_eq!(rows[1].name, "华为海思");
        assert!(!rows.iter().any(|r| r.name.contains('\u{FFFD}')));
    }
}

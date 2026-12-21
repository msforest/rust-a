//! 降级链：主源失败时自动切换备源，组装成统一的 BoardSet。
use crate::domain::model::{BoardRow, BoardSet, FundFlow, FundRow};
use crate::error::AppResult;
use crate::infra::http::HttpClient;

/// 构造板块 BoardSet（通用：给定行数组，切分 top/bottom）
fn build_boardset(mut rows: Vec<BoardRow>, top_n: usize, degraded: bool) -> BoardSet {
    rows.sort_by(|a, b| b.change_pct.partial_cmp(&a.change_pct).unwrap_or(std::cmp::Ordering::Equal));
    let n = rows.len();
    let avg = if n > 0 { rows.iter().map(|r| r.change_pct).sum::<f64>() / n as f64 } else { 0.0 };
    let top = rows.iter().take(top_n).cloned().collect();
    let bottom = if n >= top_n { rows.iter().skip(n - top_n).cloned().collect() } else { rows.clone() };
    let leader = rows.first().cloned();
    BoardSet {
        top, bottom, leader,
        all_count: n,
        avg_change: Some((avg * 100.0).round() / 100.0),
        degraded,
    }
}

/// 行业板块：东财主源失败 -> 同花顺备源
pub async fn industry_board(http: &HttpClient) -> AppResult<BoardSet> {
    match super::eastmoney::board_list(http, "industry").await {
        Ok(set) => Ok(set),
        Err(_) => {
            let rows = super::ths::industry_rows(http).await?;
            Ok(build_boardset(rows, 5, true))
        }
    }
}

/// 概念板块：东财主源失败 -> 新浪备源
pub async fn concept_board(http: &HttpClient) -> AppResult<BoardSet> {
    match super::eastmoney::board_list(http, "concept").await {
        Ok(set) => Ok(set),
        Err(_) => {
            let rows = super::sina::concept_rows(http).await?;
            Ok(build_boardset(rows, 10, true))
        }
    }
}

/// 资金流降级占位：主源失败时返回空但标记 degraded（同花顺资金流页解析成本高，本期占位）
pub async fn fund_flow_or_degraded(result: AppResult<FundFlow>) -> FundFlow {
    match result {
        Ok(mut f) => { f.degraded = false; f }
        Err(_) => FundFlow { degraded: true, ..Default::default() },
    }
}

/// 保留 FundRow import（防止 dead_code）
#[allow(dead_code)]
fn _keep(_r: FundRow) {}

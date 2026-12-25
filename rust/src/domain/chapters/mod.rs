//! 报告章节组件：每个章节独立生成一段 Markdown，按注册表顺序拼装。
//! 加章节 = 加一个文件 + 在 assemble 里加一行。

pub mod market;
pub mod sectors;
pub mod sentiment;
pub mod capital;
pub mod summary;

use crate::domain::metrics::{self, RegimeInput, RegimeOutcome};
use crate::domain::model::ReportData;
use crate::error::AppResult;

/// 由报告快照组装情绪周期判定输入（纯计算）
pub fn build_regime_input(data: &ReportData) -> RegimeInput {
    let index_up = data.indices.iter()
        .find(|i| i.name == "上证指数")
        .map(|i| i.change_pct > 0.0)
        .unwrap_or_else(|| data.indices.iter().any(|i| i.change_pct > 0.0));
    RegimeInput {
        pools_ok: data.pools_ok,
        zt: data.sentiment.zt_count,
        zb: data.sentiment.zb_count,
        dt: data.sentiment.dt_count,
        max_height: data.sentiment.max_height,
        ladder: data.sentiment.ladder.clone(),
        yzt_count: data.yesterday.count,
        advance_count: data.yesterday.up_count,
        breadth: data.breadth.up.zip(data.breadth.down),
        volume_ratio: data.volume_ratio,
        index_up,
    }
}

/// 按固定顺序拼装完整报告
pub fn assemble(data: &ReportData) -> AppResult<String> {
    let mut out = String::new();

    out.push_str(&format!("# A股每日复盘 · {}\n\n", data.date));
    out.push_str("---\n\n");

    let regime: RegimeOutcome = metrics::classify_regime(&build_regime_input(data));
    out.push_str(&market::render(data));
    out.push_str(&sectors::render_industry(data));
    out.push_str(&sectors::render_concept(data));
    out.push_str(&sentiment::render(data, &regime));
    out.push_str(&capital::render(data));
    out.push_str(&summary::render(data, &regime));

    out.push_str("\n---\n\n");
    out.push_str("**数据来源**: 腾讯财经（指数/量能）、东方财富（板块/涨停池/龙虎榜/两融/解禁新股）、同花顺（北向资金/涨停题材）、新浪（概念备源）。\n");

    Ok(out)
}

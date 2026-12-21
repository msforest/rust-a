//! 报告章节组件：每个章节独立生成一段 Markdown，按注册表顺序拼装。
//! 加章节 = 加一个文件 + 在 assemble 里加一行。

pub mod market;
pub mod sectors;
pub mod sentiment;
pub mod capital;
pub mod summary;

use crate::domain::model::ReportData;
use crate::error::AppResult;

/// 按固定顺序拼装完整报告
pub fn assemble(data: &ReportData) -> AppResult<String> {
    let mut out = String::new();

    out.push_str(&format!("# A股每日复盘 · {}\n\n", data.date));
    out.push_str("---\n\n");

    out.push_str(&market::render(data));
    out.push_str(&sectors::render_industry(data));
    out.push_str(&sectors::render_concept(data));
    out.push_str(&sentiment::render(data));
    out.push_str(&capital::render(data));
    out.push_str(&summary::render(data));

    out.push_str("\n---\n\n");
    out.push_str("**数据来源**: 腾讯财经（指数/量能）、东方财富（板块/涨停池/龙虎榜/两融/解禁新股）、同花顺（北向资金/涨停题材）、新浪（概念备源）。\n\n");
    out.push_str("> ⚠️ **免责声明**: 本报告仅供参考，不构成投资建议。行情数据受市场交易时间及网络请求实时性影响，请以交易所官方公告为准。\n");

    Ok(out)
}

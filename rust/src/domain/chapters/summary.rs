//! 章节：七、市场总结 + 八、明日关注
use crate::domain::metrics::{Regime, RegimeOutcome};
use crate::domain::model::ReportData;

pub fn render(data: &ReportData, regime: &RegimeOutcome) -> String {
    let mut s = String::new();

    s.push_str("## 七、市场总结\n\n");
    let (single_cap, total_cap, action) = regime.regime.discipline();
    let summary = if regime.regime == Regime::InsufficientData {
        format!(
            "今日市场涨停 {} 家、跌停 {} 家，炸板率 {:.1}%。关键数据缺失，情绪周期未判定，不给出仓位推断。",
            data.sentiment.zt_count, data.sentiment.dt_count, data.sentiment.break_rate
        )
    } else {
        format!(
            "今日市场涨停 {} 家、跌停 {} 家，炸板率 {:.1}%，情绪周期定位为「{}」。体系映射：单票上限 {} / 总仓上限 {}；{}。",
            data.sentiment.zt_count, data.sentiment.dt_count, data.sentiment.break_rate,
            regime.regime.label(), single_cap, total_cap, action
        )
    };
    s.push_str(&summary);
    s.push_str("\n\n---\n\n");

    s.push_str("## 八、明日关注\n\n");
    s.push_str("### 🔓 明日解禁\n\n");
    if data.lift_tomorrow.is_empty() {
        s.push_str("*明日无重要解禁或数据暂不可获取。*\n\n");
    } else {
        s.push_str("| 代码 | 名称 | 类型 | 解禁市值(亿) |\n");
        s.push_str("|------|------|------|-------------|\n");
        for r in &data.lift_tomorrow {
            s.push_str(&format!("| {} | {} | {} | {:.2} |\n",
                r.code, r.name, r.kind, r.mktcap_yi));
        }
        s.push('\n');
    }

    s.push_str("### 🆕 明日新股申购\n\n");
    if data.ipo_tomorrow.is_empty() {
        s.push_str("*明日无新股申购或数据暂不可获取。*\n\n");
    } else {
        s.push_str("| 名称 | 板块 | 发行价 | 发行PE |\n");
        s.push_str("|------|------|--------|--------|\n");
        for r in &data.ipo_tomorrow {
            s.push_str(&format!("| {} | {} | {} | {} |\n",
                r.name, r.board,
                r.issue_price.map(|v| format!("{:.2}", v)).unwrap_or_else(|| "—".into()),
                r.issue_pe.map(|v| format!("{:.2}", v)).unwrap_or_else(|| "—".into()),
            ));
        }
        s.push('\n');
    }

    s
}

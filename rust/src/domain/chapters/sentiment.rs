//! 章节：四、打板情绪与涨跌停池
use crate::domain::metrics::{Regime, RegimeOutcome};
use crate::domain::model::ReportData;

pub fn render(data: &ReportData, regime: &RegimeOutcome) -> String {
    let mut s = String::new();
    let st = &data.sentiment;
    s.push_str("## 四、打板情绪与涨跌停池\n\n");
    s.push_str("### 📊 涨停 / 炸板 / 跌停池概览\n\n");
    s.push_str(&format!("- **涨停家数**: {} 只\n", st.zt_count));
    s.push_str(&format!("- **炸板家数**: {} 只\n", st.zb_count));
    s.push_str(&format!("- **跌停家数**: {} 只\n", st.dt_count));
    s.push_str(&format!("- **炸板率**: {:.1}%\n", st.break_rate));
    s.push_str(&format!("- **情绪周期定位**: **{}**\n", regime.regime.label()));
    s.push_str(&format!("- **最高连板**: {} 板\n", st.max_height));
    if !st.ladder.is_empty() {
        let ladder = st.ladder.iter()
            .map(|(k, v)| format!("{}板:{}只", k, v))
            .collect::<Vec<_>>().join("，");
        s.push_str(&format!("- **连板梯队**: {}\n", ladder));
    }
    s.push('\n');

    s.push_str("### 🔄 昨涨停今日表现（晋级率）\n\n");
    if data.yesterday.count > 0 {
        s.push_str(&format!("- **昨日涨停总数**: {} 只\n", data.yesterday.count));
        s.push_str(&format!("- **今日仍涨停（晋级）**: {} 只\n", data.yesterday.up_count));
        s.push_str(&format!("- **晋级率**: {:.1}%\n", data.yesterday.advance_rate));
    } else {
        s.push_str("*昨日涨停数据暂不可获取。*\n");
    }
    s.push('\n');

    s.push_str("### 🧭 情绪周期判据（否决式优先级）\n\n");
    if regime.regime == Regime::InsufficientData {
        s.push_str("> ⚠️ 关键池取数失败，情绪周期未判定，本次结果不可用于仓位推断。\n\n");
    }
    for r in &regime.reasons {
        s.push_str(&format!("- **判断依据**: {}\n", r));
    }
    if !regime.tags.is_empty() {
        s.push_str(&format!("- **修正标签**: {}\n", regime.tags.join("；")));
    }
    s.push_str(&format!("- **明日观察点**: {}\n", regime.watch));
    s.push_str(&format!("- **失效条件**: {}\n", regime.invalidation));
    s.push('\n');

    s.push_str("### 🏆 涨停池前5（按封板时间）\n\n");
    if data.zt_pool.is_empty() {
        s.push_str("*涨停池数据暂不可获取。*\n\n");
    } else {
        s.push_str("| 代码 | 名称 | 涨跌幅 | 连板 | 首封时间 | 行业 |\n");
        s.push_str("|------|------|--------|------|----------|------|\n");
        for r in data.zt_pool.iter().take(5) {
            s.push_str(&format!("| {} | {} | {:+.2}% | {} | {} | {} |\n",
                r.code, r.name, r.pct, r.limit_days,
                if r.first_seal.is_empty() { "—".into() } else { r.first_seal.clone() },
                if r.industry.is_empty() { "—".into() } else { r.industry.clone() },
            ));
        }
        s.push('\n');
    }

    if !data.themes.themes.is_empty() {
        s.push_str(&format!("### 🎯 涨停题材归因（同花顺口径 {} 只）\n\n", data.themes.count));
        for (theme, count) in &data.themes.themes {
            s.push_str(&format!("- **{}**: {} 只\n", theme, count));
        }
        s.push('\n');
    }

    s.push_str("---\n\n");
    s
}

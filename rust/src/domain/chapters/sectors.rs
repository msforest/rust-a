//! 章节：二、行业板块 + 三、概念板块
use crate::domain::model::{BoardRow, ReportData};

fn render_table(rows: &[BoardRow], ascending: bool) -> String {
    // 跌幅榜按涨幅升序渲染（跌得最多在前），涨幅榜保持降序
    let mut rows_vec = rows.to_vec();
    if ascending {
        rows_vec.sort_by(|a, b| a.change_pct.partial_cmp(&b.change_pct).unwrap_or(std::cmp::Ordering::Equal));
    }
    let rows = rows_vec.as_slice();
    let mut s = String::new();
    s.push_str("| 代码 | 名称 | 涨跌幅 | 成交额(亿) |\n");
    s.push_str("|------|------|--------|-----------|\n");
    for r in rows {
        s.push_str(&format!("| {} | {} | {:+.2}% | {} |\n",
            if r.code.is_empty() { "—".into() } else { r.code.clone() },
            r.name, r.change_pct,
            r.turnover_yi.map(|v| format!("{:.2}", v)).unwrap_or_else(|| "—".into()),
        ));
    }
    s
}

pub fn render_industry(data: &ReportData) -> String {
    let mut s = String::new();
    s.push_str("## 二、行业板块\n\n");
    if data.industries.degraded {
        s.push_str("> ⚠️ 口径：同花顺行业分类（东财 push2 失联，已自动降级）。\n\n");
    }
    if data.industries.top.is_empty() {
        s.push_str("*行业数据暂不可获取，请检查网络环境。*\n\n");
    } else {
        s.push_str("### 🔥 涨幅前5行业\n\n");
        s.push_str(&render_table(&data.industries.top, false));
        s.push('\n');
        s.push_str("### 📉 跌幅前5行业\n\n");
        s.push_str(&render_table(&data.industries.bottom, true));
        s.push('\n');
        if let Some(l) = &data.industries.leader {
            s.push_str(&format!("**🏆 今日领涨行业**: {} ({:+.2}%）\n", l.name, l.change_pct));
        }
        s.push('\n');
    }
    s.push_str("---\n\n");
    s
}

pub fn render_concept(data: &ReportData) -> String {
    let mut s = String::new();
    s.push_str("## 三、概念板块\n\n");
    if data.concepts.degraded {
        s.push_str("> ⚠️ 口径：新浪概念分类（东财 push2 失联，已自动降级）。\n\n");
    }
    if data.concepts.top.is_empty() {
        s.push_str("*概念数据暂不可获取，请检查网络环境。*\n\n");
    } else {
        s.push_str("### 🔎 概念全景概览\n\n");
        s.push_str(&format!("- **覆盖概念**: {} 只\n", data.concepts.all_count));
        if let Some(avg) = data.concepts.avg_change {
            s.push_str(&format!("- **平均涨跌幅**: {:+.2}%\n", avg));
        }
        if let Some(t) = data.concepts.top.first() {
            s.push_str(&format!("- **领涨**: {} ({:+.2}%)\n", t.name, t.change_pct));
        }
        if let Some(b) = data.concepts.bottom.last() {
            s.push_str(&format!("- **领跌**: {} ({:+.2}%)\n", b.name, b.change_pct));
        }
        s.push('\n');
        s.push_str("### 💡 涨幅前10概念\n\n");
        s.push_str(&render_table(&data.concepts.top, false));
        s.push('\n');
        s.push_str("### 📉 跌幅前10概念\n\n");
        s.push_str(&render_table(&data.concepts.bottom, true));
        s.push('\n');
        if let Some(l) = &data.concepts.leader {
            s.push_str(&format!("**💫 今日领涨概念**: {} ({:+.2}%)\n", l.name, l.change_pct));
        }
        s.push('\n');
    }
    s.push_str("---\n\n");
    s
}

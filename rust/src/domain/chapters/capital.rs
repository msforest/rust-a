//! 章节：五、全市场龙虎榜 + 六、资金动向
use crate::domain::model::{FundFlow, ReportData};

fn render_fund(title: &str, flow: &FundFlow) -> String {
    let mut s = String::new();
    s.push_str(&format!("### {}\n\n", title));
    if flow.degraded {
        s.push_str("> ⚠️ 资金流主源失联，数据暂不可用。\n\n");
        return s;
    }
    s.push_str(&format!("- **净流入板块**: {} 家 / 净流出 {} 家\n\n", flow.in_count, flow.out_count));
    if !flow.inflow.is_empty() {
        s.push_str("**主力净流入前10**\n\n");
        s.push_str("| 板块 | 涨跌幅 | 主力净额 | 主力占比 |\n");
        s.push_str("|------|--------|----------|----------|\n");
        for r in &flow.inflow {
            s.push_str(&format!("| {} | {:+.2}% | {:.2}亿 | {} |\n",
                r.name, r.change_pct, r.main_net / 1e8,
                r.main_pct.map(|v| format!("{:.1}%", v)).unwrap_or_else(|| "—".into()),
            ));
        }
        s.push('\n');
    }
    if !flow.outflow.is_empty() {
        s.push_str("**主力净流出前5**\n\n");
        s.push_str("| 板块 | 涨跌幅 | 主力净额 |\n");
        s.push_str("|------|--------|----------|\n");
        for r in &flow.outflow {
            s.push_str(&format!("| {} | {:+.2}% | {:.2}亿 |\n",
                r.name, r.change_pct, r.main_net / 1e8));
        }
        s.push('\n');
    }
    s
}

pub fn render(data: &ReportData) -> String {
    let mut s = String::new();

    s.push_str("## 五、全市场龙虎榜前10\n\n");
    if data.dragon_tiger.is_empty() {
        s.push_str("*龙虎榜数据暂不可获取（非交易日或盘后未更新）。*\n\n");
    } else {
        s.push_str("| 代码 | 名称 | 净买入(万) | 涨跌幅 | 上榜理由 |\n");
        s.push_str("|------|------|-----------|--------|----------|\n");
        for r in &data.dragon_tiger {
            let reason = if r.reason.chars().count() > 22 {
                format!("{}…", r.reason.chars().take(22).collect::<String>())
            } else { r.reason.clone() };
            s.push_str(&format!("| {} | {} | {:.1f} | {:+.2}% | {} |\n",
                r.code, r.name, r.net_buy_wan, r.change_pct, reason));
        }
        s.push('\n');
    }
    s.push_str("---\n\n");

    s.push_str("## 六、资金动向\n\n");
    // 北向资金
    s.push_str("### 📊 北向资金\n\n");
    match (data.northbound.hgt_close, data.northbound.sgt_close) {
        (Some(h), Some(g)) => {
            s.push_str(&format!("- **沪股通净流入**: {:.2} 亿元\n", h));
            s.push_str(&format!("- **深股通净流入**: {:.2} 亿元\n", g));
            s.push_str(&format!("- **合计**: {:.2} 亿元\n", h + g));
        }
        _ => s.push_str("*北向资金数据暂不可获取。*\n"),
    }
    s.push('\n');

    // 两融
    s.push_str("### 💰 两融余额\n\n");
    if data.margin.balance_yi > 0.0 {
        s.push_str(&format!("- **融资融券余额**: {:.0} 亿元（{}）\n", data.margin.balance_yi, data.margin.date));
        s.push_str(&format!("- **环比变化**: {:+.1} 亿元\n", data.margin.chg_yi));
        s.push_str(&format!("- **融资净买入**: {:+.1} 亿元\n", data.margin.rzjme_yi));
    } else {
        s.push_str("*两融余额数据暂不可获取（T+1 披露）。*\n");
    }
    s.push('\n');

    s.push_str("### 📊 板块主力资金流向概览\n\n");
    s.push_str(&render_fund("行业板块资金流", &data.industry_fund));
    s.push_str('\n');
    s.push_str(&render_fund("概念板块资金流", &data.concept_fund));

    s.push_str("---\n\n");
    s
}

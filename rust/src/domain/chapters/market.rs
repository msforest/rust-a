//! 章节：先写结论 + 一、市场概况
use crate::domain::model::ReportData;
use crate::domain::metrics;

fn arrow(pct: f64) -> &'static str {
    if pct > 0.0 { "▲" } else if pct < 0.0 { "▼" } else { "—" }
}

/// 标准「两市成交额」口径：上证指数 + 深证成指 两只宽基指数。
/// 其余指数（上证50、沪深300、创业板指、科创50、中证500/1000）成分股均为这两市的子集，
/// 全部相加会重复计算导致成交额虚高，因此只统计这两只。
const TWO_MARKET_NAMES: &[&str] = &["上证指数", "深证成指"];

pub fn render(data: &ReportData) -> String {
    let mut s = String::new();

    // 先写结论（3 句话）
    let total = data.indices.len();
    let up = data.indices.iter().filter(|i| i.change_pct > 0.0).count();
    let down = data.indices.iter().filter(|i| i.change_pct < 0.0).count();
    let leader = data.indices.iter().max_by(|a, b| a.change_pct.partial_cmp(&b.change_pct).unwrap());
    let conclusion = if let Some(l) = leader {
        format!(
            "今日主要指数涨 {} / 跌 {}，{}领涨 {:+.2}%；涨停 {} 家、炸板 {} 家，情绪处于「{}」阶段。",
            up, down, l.name, l.change_pct,
            data.sentiment.zt_count, data.sentiment.zb_count, data.sentiment.cycle
        )
    } else {
        "指数数据暂不可用，请稍后重试。".to_string()
    };
    s.push_str("### 📌 先写结论\n\n");
    s.push_str(&format!("{}\n\n", conclusion));
    s.push_str("---\n\n");

    // 一、市场概况
    s.push_str("## 一、市场概况\n\n### 主要指数表现\n\n");
    if !data.indices.is_empty() {
        s.push_str("| 指数 | 点位 | 涨跌幅 | 涨跌额 | PB | 成交额(亿) | 股息率 |\n");
        s.push_str("|------|------|--------|--------|----|-----------|--------|\n");
        for i in &data.indices {
            s.push_str(&format!(
                "| {} {} | {:.2} | **{:+.2}%** | {:+.2} | {} | {} | {} |\n",
                arrow(i.change_pct), i.name, i.price, i.change_pct, i.change_amt,
                i.pb.map(|v| v.to_string()).unwrap_or_else(|| "—".into()),
                i.turnover_yi.map(|v| format!("{:.0}", v)).unwrap_or_else(|| "—".into()),
                format!("{:.2}%", i.dividend_yield),
            ));
        }
    } else {
        s.push_str("*指数数据暂不可获取。*\n");
    }

    s.push_str("\n| 指标 | 内容 | 说明 |\n|------|------|------|\n");
    let turnover: f64 = data.indices.iter()
        .filter(|i| TWO_MARKET_NAMES.contains(&i.name.as_str()))
        .filter_map(|i| i.turnover_yi)
        .sum();
    let turnover_cell = if turnover > 0.0 {
        let mut cell = format!("{:.2} 亿元", turnover);
        if let Some(prev) = data.prev_two_market_turnover_yi.filter(|v| *v > 0.0) {
            let diff = turnover - prev;
            let pct = diff / prev * 100.0;
            cell.push_str(&format!("（较昨日 {:+.2} 亿元 / {:+.2}%）", diff, pct));
        }
        cell
    } else {
        "—".to_string()
    };
    s.push_str(&format!("| **两市成交额** | {} | 上证+深证两只宽基指数 |\n", turnover_cell));
    s.push_str(&format!("| **指数涨跌比** | 涨 {} / 跌 {} / 平 {} | 主要指数口径 |\n",
        up, down, total.saturating_sub(up + down)));
    if let (Some(u), Some(d)) = (data.breadth.up, data.breadth.down) {
        s.push_str(&format!("| **全市场涨跌家数** | 上涨 {} / 下跌 {} | 沪深两市合计 |\n", u, d));
    }
    if let Some(r) = data.volume_ratio {
        s.push_str(&format!("| **量能温度** | 量比 {:.2}x（vs 5 日均量，{}） |\n",
            r, metrics::volume_label(Some(r))));
    }
    s.push_str("\n---\n\n");
    s
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::domain::model::{IndexQuote, ReportData};

    fn quote(name: &str, turnover: Option<f64>) -> IndexQuote {
        IndexQuote { name: name.into(), turnover_yi: turnover, ..Default::default() }
    }

    #[test]
    fn two_market_turnover_only_sums_sh_and_sz() {
        let mut data = ReportData::default();
        data.indices = vec![
            quote("上证指数", Some(4000.0)),
            quote("深证成指", Some(5000.0)),
            quote("沪深300", Some(3000.0)),
            quote("创业板指", Some(2000.0)),
        ];
        let s = render(&data);
        assert!(s.contains("| **两市成交额** | 9000.00 亿元 |"), "{}", s);
        assert!(!s.contains("14000.00"));
    }

    #[test]
    fn two_market_turnover_shows_delta_vs_prev_day() {
        let mut data = ReportData::default();
        data.indices = vec![
            quote("上证指数", Some(4000.0)),
            quote("深证成指", Some(5000.0)),
        ];
        data.prev_two_market_turnover_yi = Some(8000.0);
        let s = render(&data);
        assert!(s.contains("较昨日 +1000.00 亿元 / +12.50%"), "{}", s);

        data.prev_two_market_turnover_yi = Some(10000.0);
        let s = render(&data);
        assert!(s.contains("较昨日 -1000.00 亿元 / -10.00%"), "{}", s);
    }
}

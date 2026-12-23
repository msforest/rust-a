//! 尾盘买入规则：常量、数据模型、纯判定函数与 Markdown 渲染（移植自 py/tail_market_buy.py）。
//! 纯逻辑无 IO，可独立单测。

pub const MIN_CHANGE_MAIN: (f64, f64) = (3.0, 5.0);
pub const MIN_CHANGE_CREA: (f64, f64) = (4.0, 8.0);
pub const MIN_TURNOVER: f64 = 5.0;
pub const MAX_TURNOVER: f64 = 10.0;
pub const MIN_MCAP_YI: f64 = 50.0;
pub const MAX_MCAP_YI: f64 = 200.0;
pub const MAX_5DAY_GAIN: f64 = 25.0;
pub const MIN_RISE_STOCKS: usize = 1500;

#[derive(Clone, Debug, Default)]
pub struct TailCandidate {
    pub code: String,
    pub name: String,
    pub seg: String,
    pub change_pct: f64,
    pub turnover: Option<f64>,
    pub float_mv_yi: Option<f64>,
    pub gain5: Option<f64>,
    pub tail30_main_net_yi: f64,
    pub day_main_net_yi: f64,
    pub board_chg: f64,
    pub rel_strength: f64,
    pub reasons: Vec<String>,
}

#[derive(Clone, Debug, Default)]
pub struct TailData {
    pub date: String,
    pub env_passed: bool,
    pub sh_pct: f64,
    pub cyb_pct: f64,
    pub rising: Option<usize>,
    pub env_notes: Vec<String>,
    pub candidates_n: usize,
    pub l1_n: usize,
    pub step4_n: usize,
    pub top_stocks: Vec<TailCandidate>,
    pub fallback_stocks: Vec<TailCandidate>,
    pub drop_reason: String,
    pub st_cnt: usize,
    pub mon_cnt: usize,
    pub reduce_cnt: usize,
}

/// 创业板/科创板为 crea，其余为 main
pub fn am_segment(code: &str) -> &'static str {
    if code.starts_with("300") || code.starts_with("688") { "crea" } else { "main" }
}

/// Step 0 大盘环境一票否决
pub fn env_ok(sh_pct: f64, cyb_pct: f64, rising: Option<usize>) -> bool {
    sh_pct > -1.5 && cyb_pct > -1.5 && rising.map(|v| v >= MIN_RISE_STOCKS).unwrap_or(false)
}

/// L1 硬性初筛，返回不满足的理由（空表示通过）
pub fn l1_reasons(
    code: &str,
    change_pct: f64,
    turnover: Option<f64>,
    float_mv_yi: Option<f64>,
    gain5: Option<f64>,
) -> Vec<String> {
    let mut reasons = Vec::new();
    let (low, high) = if am_segment(code) == "crea" { MIN_CHANGE_CREA } else { MIN_CHANGE_MAIN };
    if !(low..=high).contains(&change_pct) {
        reasons.push(format!("涨幅 {:+.1}% 不在 {:.0}%-{:.0}%", change_pct, low, high));
    }
    match turnover {
        Some(t) if (MIN_TURNOVER..=MAX_TURNOVER).contains(&t) => {}
        _ => reasons.push(format!("换手 {} 不在 {:.0}%-{:.0}%",
            turnover.map(|v| format!("{:.1}%", v)).unwrap_or_else(|| "—".into()),
            MIN_TURNOVER, MAX_TURNOVER)),
    }
    match float_mv_yi {
        Some(mv) if (MIN_MCAP_YI..=MAX_MCAP_YI).contains(&mv) => {}
        _ => reasons.push(format!("流通市值 {} 不在 {:.0}-{:.0}亿",
            float_mv_yi.map(|v| format!("{:.0}亿", v)).unwrap_or_else(|| "—".into()),
            MIN_MCAP_YI, MAX_MCAP_YI)),
    }
    if let Some(g) = gain5 {
        if g > MAX_5DAY_GAIN {
            reasons.push(format!("近5日涨幅 {:.1}% > {:.0}%", g, MAX_5DAY_GAIN));
        }
    }
    if change_pct >= 9.5 {
        reasons.push(format!("涨幅 {:+.1}% 疑似封板，剔除", change_pct));
    }
    reasons
}

/// Step 4 五项确认（分时 MA30 / 回撤 ≤2% / 尾盘30分钟资金>0 / 涨速>0 / 相对强度>0）
pub fn step4_pass(ma_ok: bool, retreat_ok: bool, funds_ok: bool, speed_ok: bool, strength_ok: bool) -> bool {
    ma_ok && retreat_ok && funds_ok && speed_ok && strength_ok
}

pub fn render(d: &TailData) -> String {
    let mut l: Vec<String> = Vec::new();
    l.push(format!("# 尾盘买入候选（{} 14:45）", d.date));
    l.push(String::new());
    let status = if d.env_passed { "通过" } else { "硬停" };
    l.push(format!("- 大盘环境：上证 {:+.2}% / 创业板 {:+.2}% / 上涨家数 {} 家（「{}」）",
        d.sh_pct, d.cyb_pct,
        d.rising.map(|v| v.to_string()).unwrap_or_else(|| "N".into()),
        status));
    for note in &d.env_notes { l.push(format!("  - {}", note)); }
    l.push("- 数据口径：同花顺实时强势股 / 东财涨幅榜 / 腾讯实时行情与分钟K + 东财分钟资金流切片，均为盘中取数".to_string());
    l.push(format!("- 扫描候选数：{} → L1 {} → Step4 通过 {}", d.candidates_n, d.l1_n, d.step4_n));
    l.push(format!("- 最终输出：{}（主输出 ≤ 3，排单候选 ≤ 2，均附「成交不确定」标注）", d.top_stocks.len()));
    l.push(String::new());

    l.push("## 一、雷区摘要".to_string());
    l.push(String::new());
    l.push(format!("- ST：{} 只 / 名称含 ST 的标的已剔除", d.st_cnt));
    l.push("- 解禁雷区（未来3日）：已按未来 3 日解禁名单剔除（口径为解禁市值，股数占比未验证）".to_string());
    l.push(format!("- 减持雷区（近5日）：命中 {} 只，均已剔除", d.reduce_cnt));
    l.push("- 龙虎榜（昨日）：机构/榜单卖出标的已剔除，当日榜单盘后复核".to_string());
    l.push(format!("- 监控池/异动池：命中 {} 只，均已剔除", d.mon_cnt));
    l.push("- 预亏：未验证".to_string());
    l.push(String::new());

    l.push("## 二、尾盘买入候选".to_string());
    l.push(String::new());
    if d.top_stocks.is_empty() {
        l.push("- 大盘硬停 / 本期无符合条件标的".to_string());
    } else {
        for (i, s) in d.top_stocks.iter().enumerate() {
            let seg_txt = if s.seg == "crea" { "创业板/科创" } else { "主板" };
            l.push(format!("### {}. {}（{}）", i + 1, s.name, s.code));
            l.push(format!("- 所属分类：{}（涨幅区间 {:.0}%-{:.0}%）",
                seg_txt,
                if s.seg == "crea" { MIN_CHANGE_CREA.0 } else { MIN_CHANGE_MAIN.0 },
                if s.seg == "crea" { MIN_CHANGE_CREA.1 } else { MIN_CHANGE_MAIN.1 }));
            l.push(format!("- 当前涨幅：{:+.2}%", s.change_pct));
            l.push(format!("- 换手率：{} / 流通市值：{}",
                s.turnover.map(|v| format!("{:.2}%", v)).unwrap_or_else(|| "—".into()),
                s.float_mv_yi.map(|v| format!("{:.1}亿", v)).unwrap_or_else(|| "—".into())));
            l.push(format!("- 近5日涨幅：{}", s.gain5.map(|v| format!("{:.2}%", v)).unwrap_or_else(|| "—".into())));
            l.push(format!("- 当日主力净流入：{:+.2} 亿", s.day_main_net_yi));
            l.push(format!("- 尾盘30分钟主力净流入：{:+.2} 亿", s.tail30_main_net_yi));
            l.push(format!("- 板块涨幅参考：{:+.2}% / 相对强度：{:+.2}%", s.board_chg, s.rel_strength));
            l.push("- 入选理由：涨幅区间内 + 尾盘资金>0 + 换手适中 + 市值适中 + 相对强度>0 + 站稳分时均线 + 回撤≤2% + 涨速>0".to_string());
            l.push("- 雷区检查：全部通过（成交不确定，封单数据不可得）".to_string());
            l.push(String::new());
        }
    }
    if d.top_stocks.is_empty() { l.push(String::new()); }

    l.push("## 三、排单候选（成交不确定）".to_string());
    l.push(String::new());
    if d.fallback_stocks.is_empty() {
        l.push("- 无排单候选".to_string());
    } else {
        for s in &d.fallback_stocks {
            l.push(format!("- {}（{}）：涨幅 {:+.2}%，尾盘30分钟净流入 {:+.2} 亿，未通过全部 Step4 条件，封单数据不可得",
                s.name, s.code, s.change_pct, s.tail30_main_net_yi));
        }
    }
    l.push(String::new());

    l.push("## 四、淘汰摘要".to_string());
    l.push(String::new());
    l.push(format!("- 雷区剔除：{}", d.drop_reason));
    l.push("- 未达门槛：涨幅区间 / 换手率 / 市值 / 近5日涨幅 / 封板 / 形态 / 尾盘资金 / 回撤 / 涨速 / 相对强度任一不满足".to_string());
    l.push(String::new());
    l.push(format!("> 免责声明：以上为基于 {} 盘中公开数据的规则化筛选结果，不构成投资建议。", d.date));
    l.push("> 仓位与次日执行纪律见「次日 T+1 退出纪律」与「风控底线」。".to_string());
    l.push(String::new());
    l.push("## 次日 T+1 退出纪律".to_string());
    l.push(String::new());
    l.push("| 场景 | 操作指令 |".to_string());
    l.push("|------|----------|".to_string());
    l.push("| 高开 | 次日 9:30—10:00 期间出现第一波拉升即卖出，不贪涨停 |".to_string());
    l.push("| 平开 / 低开 | 开盘后 30 分钟内（10:00 前）无条件止损 / 止盈离场，不论盈亏 |".to_string());
    l.push("| 极端情况 | 次日开盘直接跌停或停牌，按实际可交易时点第一时间离场 |".to_string());
    l.push(String::new());
    l.push("## 风控底线".to_string());
    l.push(String::new());
    l.push("- 单票仓位：不超过总资金的 20%；同日买入不超过 2 只（总仓位 ≤ 40%）。".to_string());
    l.push("- 连续止损：若连续 3 个交易日触发止损，强制停止交易 1 天复盘。".to_string());
    l.push(String::new());
    l.join("\n")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_am_segment() {
        assert_eq!(am_segment("300056"), "crea");
        assert_eq!(am_segment("688001"), "crea");
        assert_eq!(am_segment("600000"), "main");
    }

    #[test]
    fn test_l1_reasons() {
        assert!(l1_reasons("600000", 4.0, Some(6.0), Some(100.0), Some(10.0)).is_empty());
        assert!(!l1_reasons("600000", 4.0, Some(6.0), Some(100.0), Some(30.0)).is_empty());
        assert!(l1_reasons("300056", 4.0, Some(6.0), Some(100.0), None).is_empty());
        assert!(!l1_reasons("300056", 3.9, Some(6.0), Some(100.0), None).is_empty());
    }

    #[test]
    fn test_step4() {
        assert!(step4_pass(true, true, true, true, true));
        assert!(!step4_pass(true, true, false, true, true));
    }
}

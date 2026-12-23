//! 今日早盘报告：领域模型 + Markdown 组装（移植自 py/daily_morning_review.py）。
//! 纯数据渲染，无 IO；所有数据缺失时降级为「— / 获取失败」提示。
use crate::datasource::overnight::{FutureQuote, MacroEvent, NewsItem, Quote};
use crate::domain::model::*;

#[derive(Clone, Debug, Default)]
pub struct MorningIpo {
    pub name: String,
    pub board: String,
    pub issue_price: Option<f64>,
    pub issue_pe: Option<f64>,
}

#[derive(Clone, Debug, Default)]
pub struct MorningLift {
    pub code: String,
    pub name: String,
    pub kind: String,
    pub mktcap_yi: f64,
}

#[derive(Clone, Debug, Default)]
pub struct Forecast {
    pub notice_date: String,
    pub code: String,
    pub name: String,
    pub forecast_type: String,
    pub content: String,
}

#[derive(Clone, Debug, Default)]
pub struct MorningData {
    pub date: String,
    pub prev: String,
    pub generated_at: String,
    pub us: Vec<(String, Quote)>,
    pub overseas: Vec<FutureQuote>,
    pub futures: Vec<FutureQuote>,
    pub cn_indices: Vec<IndexQuote>,
    pub volume_ratio: Option<f64>,
    pub industry_chg: BoardSet,
    pub concept_chg: BoardSet,
    pub industry_fund: FundFlow,
    pub concept_fund: FundFlow,
    pub sentiment: Sentiment,
    pub follow: YesterdayFollow,
    pub zt_pool: Vec<LimitPoolRow>,
    pub themes: ThemeStat,
    pub dragon_tiger: Vec<DragonTigerRow>,
    pub ipos: Vec<MorningIpo>,
    pub lifts: Vec<MorningLift>,
    pub forecasts: Vec<Forecast>,
    pub macro_events: Vec<MacroEvent>,
    pub cls_news: Vec<(String, String)>,
    pub wscn_headlines: Vec<NewsItem>,
    pub xwlb: Option<(String, Vec<String>)>,
}

/// 千分位数字格式化（Rust 原生 format! 不支持 Python 的 `{:,}`）
fn fmt_num(v: f64, decimals: usize, plus: bool) -> String {
    let neg = v < 0.0;
    let s = format!("{:.*}", decimals, v.abs());
    let (int_part, dec_part) = match s.split_once('.') {
        Some((i, d)) => (i, Some(d)),
        None => (s.as_str(), None),
    };
    let grouped: String = int_part.chars().rev().enumerate().fold(String::new(), |mut acc, (i, c)| {
        if i > 0 && i % 3 == 0 { acc.push(','); }
        acc.push(c);
        acc
    }).chars().rev().collect();
    let mut out = String::new();
    if neg { out.push('-'); } else if plus && v > 0.0 { out.push('+'); }
    out.push_str(&grouped);
    if let Some(d) = dec_part { out.push('.'); out.push_str(d); }
    out
}

fn fmt_opt(v: Option<f64>, suffix: &str) -> String {
    match v {
        Some(x) => format!("{}{}", fmt_num(x, 2, false), suffix),
        None => "—".to_string(),
    }
}

fn fmt_pct(v: f64) -> String {
    format!("{:+.2}%", v)
}

fn fmt_yi(v: f64) -> String {
    if v == 0.0 { "—".to_string() } else { format!("{:+.2}亿", v / 1e8) }
}

fn clip(s: &str, max: usize) -> String {
    let s = s.trim().replace('\n', " ");
    let chars: Vec<char> = s.chars().collect();
    if chars.len() > max {
        format!("{}…", chars[..max].iter().collect::<String>())
    } else {
        s
    }
}

pub fn render(data: &MorningData) -> String {
    let mut l: Vec<String> = Vec::new();
    l.push(format!("# A股今日早盘 — {}", data.date));
    l.push(String::new());
    l.push(format!("> 盘前速览（昨交易日 {}）。隔夜外盘为请求时刻最新报价；A股指数为最新收盘快照，开盘后运行则显示实时值。", data.prev));
    l.push(String::new());
    l.push("---".to_string());
    l.push(String::new());

    // 盘前三句话
    let a50 = data.overseas.iter().find(|o| o.label == "A50期指").and_then(|o| o.chg_pct);
    let nasdaq = data.us.iter().find(|(c, _)| c == "usIXIC").map(|(_, q)| q.change_pct);
    let overnight_txt = match (a50, nasdaq) {
        (None, None) => "隔夜外盘数据暂缺".to_string(),
        (a, n) => {
            let bearish = n.map(|v| v <= -1.0).unwrap_or(false) || a.map(|v| v <= -0.5).unwrap_or(false);
            if bearish {
                format!("隔夜外盘明显承压（纳指 {}，A50 {}），注意低开风险",
                    n.map(fmt_pct).unwrap_or_else(|| "—".into()),
                    a.map(fmt_pct).unwrap_or_else(|| "—".into()))
            } else if a.map(|v| v >= 0.5).unwrap_or(false) {
                format!("隔夜外盘偏暖，A50 领涨（{}）", a.map(fmt_pct).unwrap_or_default())
            } else {
                format!("隔夜外盘平稳（纳指 {}，A50 {}）",
                    n.map(fmt_pct).unwrap_or_else(|| "—".into()),
                    a.map(fmt_pct).unwrap_or_else(|| "—".into()))
            }
        }
    };
    let emotion_txt = if data.sentiment.zt_count > 0 || data.sentiment.zb_count > 0 {
        format!("昨日涨停{}家/炸板率{}%，情绪周期「{}」",
            data.sentiment.zt_count, data.sentiment.break_rate, data.sentiment.cycle)
    } else {
        "昨日情绪数据暂缺".to_string()
    };
    let mut events = Vec::new();
    if !data.ipos.is_empty() { events.push(format!("今日 {} 只新股申购", data.ipos.len())); }
    if !data.lifts.is_empty() { events.push(format!("{} 家解禁", data.lifts.len())); }
    if !data.macro_events.is_empty() { events.push(format!("重要宏观数据/事件 {} 项", data.macro_events.len())); }
    let events_txt = if events.is_empty() { "今日无重大事件提醒".to_string() } else { events.join("；") };

    l.push("### 盘前三句话".to_string());
    l.push(String::new());
    l.push(format!("- **外盘**：{}。", overnight_txt));
    l.push(format!("- **昨日情绪**：{}。", emotion_txt));
    l.push(format!("- **今日事件**：{}。", events_txt));
    l.push(String::new());
    l.push("---".to_string());
    l.push(String::new());

    // 一、隔夜外盘
    l.push("## 一、隔夜外盘".to_string());
    l.push(String::new());
    l.push("### 美股（上一交易日收盘）".to_string());
    l.push(String::new());
    l.push("| 指数 | 收盘 | 涨跌额 | 涨跌幅 | 行情时间 |".to_string());
    l.push("|------|------|--------|--------|----------|".to_string());
    for (_, q) in &data.us {
        if q.price > 0.0 {
            l.push(format!("| {} | {} | {} | **{}** | {} |",
                q.name, fmt_num(q.price, 2, false), fmt_num(q.change_amt, 2, true),
                fmt_pct(q.change_pct), q.time));
        } else {
            l.push("| — | — | — | — | — |".to_string());
        }
    }

    l.push(String::new());
    l.push("### 期指与大宗（凌晨最新）".to_string());
    l.push(String::new());
    l.push("| 品种 | 最新 | 涨跌 | 涨跌幅 | 报价时间 |".to_string());
    l.push("|------|------|------|--------|----------|".to_string());
    let has_overseas = data.overseas.iter().any(|o| o.last.is_some());
    for o in &data.overseas {
        if let Some(last) = o.last {
            l.push(format!("| {} | {} | {} | **{}** | {} |",
                o.label, fmt_num(last, 2, false),
                fmt_opt(o.chg, ""),
                o.chg_pct.map(fmt_pct).unwrap_or_else(|| "—".into()),
                o.time));
        } else {
            l.push(format!("| {} | — | — | — | — |", o.label));
        }
    }
    if !has_overseas { l.push(String::new()); l.push("*外盘期指/大宗数据获取失败。*".to_string()); }

    l.push(String::new());
    l.push("### 国内期货（商品含夜盘，最新报价）".to_string());
    l.push(String::new());
    l.push("| 品种 | 最新 | 涨跌幅 | 报价时间 |".to_string());
    l.push("|------|------|--------|----------|".to_string());
    let has_futures = data.futures.iter().any(|r| r.last.is_some());
    if has_futures {
        for r in &data.futures {
            if let Some(last) = r.last {
                l.push(format!("| {} | {} | **{}** | {} |",
                    r.label, fmt_num(last, 2, false), r.chg_pct.map(fmt_pct).unwrap_or_else(|| "—".into()), r.time));
            } else {
                l.push(format!("| {} | — | — | — |", r.label));
            }
        }
        l.push(String::new());
        l.push("*商品品种报价时间为夜盘收盘时刻；股指期货无夜盘，时间为昨日收盘。*".to_string());
    } else {
        l.push("*国内期货行情获取失败。*".to_string());
    }

    // 二、昨日 A 股回顾
    l.push(String::new());
    l.push("---".to_string());
    l.push(String::new());
    l.push("## 二、昨日 A 股回顾".to_string());
    l.push(String::new());
    l.push("### 主要指数（最新收盘）".to_string());
    l.push(String::new());
    l.push("| 指数 | 收盘 | 涨跌幅 | 涨跌额 | 成交额(亿) |".to_string());
    l.push("|------|------|--------|--------|------------|".to_string());
    let mut idx_turnover = 0.0;
    for q in &data.cn_indices {
        let amount = q.turnover_yi;
        if (q.name.contains("上证") || q.name.contains("深证")) && amount.is_some() {
            idx_turnover += amount.unwrap_or(0.0);
        }
        l.push(format!("| {} | {} | **{}** | {} | {} |",
            q.name, fmt_num(q.price, 2, false), fmt_pct(q.change_pct),
            fmt_num(q.change_amt, 2, true),
            amount.map(|v| fmt_num(v, 0, false)).unwrap_or_else(|| "—".into())));
    }
    if data.cn_indices.is_empty() {
        l.push(String::new());
        l.push("*指数数据获取失败。*".to_string());
    } else if idx_turnover > 0.0 {
        l.push(String::new());
        let mut line = format!("**两市成交额（上证+深证，最新收盘）**: {} 亿元", fmt_num(idx_turnover, 0, false));
        if let Some(r) = data.volume_ratio {
            let label = if r >= 1.3 { "放量" } else if r <= 0.8 { "缩量" } else { "平量" };
            line.push_str(&format!(" · **量能温度 {}x（5日均量口径，{}）**", r, label));
        }
        l.push(line);
    }

    l.push(String::new());
    l.push("### 板块主线（最新收盘）".to_string());
    l.push(String::new());
    for (label, snap) in [("行业涨跌 TOP5", &data.industry_chg), ("概念涨跌 TOP5", &data.concept_chg)] {
        l.push(format!("**{}**", label));
        l.push(String::new());
        l.push("| 名称 | 涨跌幅 |".to_string());
        l.push("|------|--------|".to_string());
        if snap.top.is_empty() {
            l.push("*push2 板块接口不可用，重试或更换网络环境后可恢复。*".to_string());
        } else {
            for it in snap.top.iter().take(5) {
                l.push(format!("| {} | **{}** |", it.name, fmt_pct(it.change_pct)));
            }
            if let Some(b) = snap.bottom.last() {
                l.push(format!("| {}（领跌） | {} |", b.name, fmt_pct(b.change_pct)));
            }
        }
        l.push(String::new());
    }
    l.push("**主力资金净流入 TOP5**".to_string());
    l.push(String::new());
    l.push("| 类别 | 名称 | 涨跌幅 | 主力净额 |".to_string());
    l.push("|------|------|--------|----------|".to_string());
    let mut fund_any = false;
    for (cat, fund) in [("行业", &data.industry_fund), ("概念", &data.concept_fund)] {
        for it in fund.inflow.iter().take(5) {
            fund_any = true;
            l.push(format!("| {} | {} | {} | **{}** |", cat, it.name, fmt_pct(it.change_pct), fmt_yi(it.main_net)));
        }
    }
    if !fund_any {
        l.push("*push2 板块接口不可用，重试或更换网络环境后可恢复。*".to_string());
    }
    let mut out_texts = Vec::new();
    for (cat, fund) in [("行业", &data.industry_fund), ("概念", &data.concept_fund)] {
        if !fund.outflow.is_empty() {
            let s: Vec<String> = fund.outflow.iter().take(3)
                .map(|it| format!("{}({})", it.name, fmt_yi(it.main_net))).collect();
            out_texts.push(format!("{}净流出居前：{}", cat, s.join("、")));
        }
    }
    if !out_texts.is_empty() {
        l.push(String::new());
        l.push(out_texts.join("；"));
    }

    l.push(String::new());
    l.push("### 打板情绪（昨日）".to_string());
    l.push(String::new());
    let s = &data.sentiment;
    if s.zt_count > 0 || s.zb_count > 0 || s.dt_count > 0 {
        l.push(format!("- **涨停 {} 家 / 炸板 {} 家 / 跌停 {} 家**", s.zt_count, s.zb_count, s.dt_count));
        l.push(format!("- **炸板率 {}% ，最高连板 {} 板**", s.break_rate, s.max_height));
        let ladder = if s.ladder.is_empty() { "—".to_string() } else {
            s.ladder.iter().map(|(k, v)| format!("{}板×{}", k, v)).collect::<Vec<_>>().join(" / ")
        };
        l.push(format!("- **连板梯队** {}", ladder));
        if data.follow.count > 0 {
            l.push(format!("- **昨涨停今晋级率 {}%**（昨日涨停 {} 家，今日仍涨停 {} 家）",
                data.follow.advance_rate, data.follow.count, data.follow.up_count));
        }
        if !data.themes.themes.is_empty() {
            let t = data.themes.themes.iter().take(8)
                .map(|(k, v)| format!("{}×{}", k, v)).collect::<Vec<_>>().join(" / ");
            l.push(format!("- **涨停题材归因**（同花顺口径 {} 只）：{}", data.themes.count, t));
        }
        if !data.themes.board_types.is_empty() {
            let mut bt = data.themes.board_types.clone();
            bt.sort_by(|a, b| b.1.cmp(&a.1));
            let text = bt.iter().map(|(k, v)| format!("{}×{}", k, v)).collect::<Vec<_>>().join(" / ");
            l.push(format!("- **板型分布**：{}", text));
        }
        let mut zt = data.zt_pool.clone();
        zt.sort_by(|a, b| b.limit_days.cmp(&a.limit_days).then(a.first_seal.cmp(&b.first_seal)));
        if !zt.is_empty() {
            l.push(String::new());
            l.push("| 连板股 TOP5 | 代码 | 涨跌幅 | 连板 | 首封时间 |".to_string());
            l.push("|------|------|--------|------|----------|".to_string());
            for row in zt.iter().take(5) {
                l.push(format!("| {} | {} | {} | {}板 | {} |",
                    row.name, row.code, fmt_pct(row.pct), row.limit_days, row.first_seal));
            }
        }
    } else {
        l.push("*昨日打板情绪数据不可用（非交易日或接口异常）。*".to_string());
    }

    l.push(String::new());
    l.push("### 龙虎榜净买入 TOP10（昨日）".to_string());
    l.push(String::new());
    if data.dragon_tiger.is_empty() {
        l.push("*昨日无龙虎榜数据（非交易日或盘后未更新）。*".to_string());
    } else {
        l.push("| 代码 | 名称 | 涨跌幅 | 净买入(万) | 上榜原因 |".to_string());
        l.push("|------|------|--------|------------|----------|".to_string());
        for row in data.dragon_tiger.iter().take(10) {
            l.push(format!("| {} | {} | {} | {} | {} |",
                row.code, row.name, fmt_pct(row.change_pct),
                fmt_num(row.net_buy_wan, 1, false), clip(&row.reason, 30)));
        }
    }

    // 三、今日事件提醒
    l.push(String::new());
    l.push("---".to_string());
    l.push(String::new());
    l.push("## 三、今日事件提醒".to_string());
    l.push(String::new());

    l.push("### 新股申购".to_string());
    l.push(String::new());
    if data.ipos.is_empty() {
        l.push("*今日无新股申购。*".to_string());
    } else {
        l.push("| 名称 | 板块 | 发行价 | 发行PE |".to_string());
        l.push("|------|------|--------|--------|".to_string());
        for it in &data.ipos {
            l.push(format!("| {} | {} | {} | {} |",
                it.name, it.board, fmt_opt(it.issue_price, ""), fmt_opt(it.issue_pe, "")));
        }
    }

    l.push(String::new());
    l.push("### 限售解禁".to_string());
    l.push(String::new());
    if data.lifts.is_empty() {
        l.push("*今日无限售解禁。*".to_string());
    } else {
        l.push("| 代码 | 名称 | 解禁类型 | 解禁市值(亿) |".to_string());
        l.push("|------|------|----------|--------------|".to_string());
        for it in data.lifts.iter().take(10) {
            l.push(format!("| {} | {} | {} | {:.2} |",
                it.code, it.name, if it.kind.is_empty() { "—".into() } else { it.kind.clone() }, it.mktcap_yi));
        }
    }

    l.push(String::new());
    l.push("### 近 7 日业绩预告".to_string());
    l.push(String::new());
    if data.forecasts.is_empty() {
        l.push("*近 7 日无业绩预告（预告集中在财报季：1/4/7/10 月）。*".to_string());
    } else {
        l.push("| 公告日 | 代码 | 名称 | 类型 | 内容摘要 |".to_string());
        l.push("|------|------|------|------|----------|".to_string());
        for it in data.forecasts.iter().take(10) {
            l.push(format!("| {} | {} | {} | {} | {} |",
                it.notice_date, it.code, it.name,
                if it.forecast_type.is_empty() { "—".into() } else { it.forecast_type.clone() },
                if it.content.is_empty() { "—".into() } else { clip(&it.content, 40) }));
        }
    }

    l.push(String::new());
    l.push("### 今日重要宏观数据/事件（importance>=3）".to_string());
    l.push(String::new());
    if data.macro_events.is_empty() {
        l.push("*今日无 importance>=3 的宏观日历条目。*".to_string());
    } else {
        l.push("| 时间 | 国家 | 类别 | 事项 | 预期 | 前值 |".to_string());
        l.push("|------|------|------|------|------|------|".to_string());
        for it in &data.macro_events {
            let dash = |v: &str| if v.is_empty() { "—".to_string() } else { v.to_string() };
            l.push(format!("| {} | {} | {} | {} | {} | {} |",
                it.time, dash(&it.country), dash(&it.kind), dash(&it.title),
                dash(&it.forecast), dash(&it.previous)));
        }
    }

    // 四、隔夜要闻
    l.push(String::new());
    l.push("---".to_string());
    l.push(String::new());
    l.push("## 四、隔夜要闻".to_string());
    l.push(String::new());
    l.push("### 财联社快讯（前一交易日 17:00 至今）".to_string());
    l.push(String::new());
    if data.cls_news.is_empty() {
        l.push("*时间窗内无财联社快讯。*".to_string());
    } else {
        for (time, title) in data.cls_news.iter().take(10) {
            l.push(format!("- `{}` {}", time.get(5..16).unwrap_or(time), clip(title, 80)));
        }
    }

    l.push(String::new());
    l.push("### 华尔街见闻全球头条".to_string());
    l.push(String::new());
    if data.wscn_headlines.is_empty() {
        l.push("*华尔街见闻头条获取失败。*".to_string());
    } else {
        for n in data.wscn_headlines.iter().take(5) {
            let title = if n.title.is_empty() { &n.content } else { &n.title };
            l.push(format!("- `{}` {}", n.time, clip(title, 80)));
        }
    }

    l.push(String::new());
    l.push("### 新闻联播（政策信号）".to_string());
    l.push(String::new());
    if let Some((d, titles)) = &data.xwlb {
        l.push(format!("<details><summary>{} 条目（点击展开）</summary>", d));
        l.push(String::new());
        for t in titles {
            l.push(format!("- {}", t));
        }
        l.push(String::new());
        l.push("</details>".to_string());
    } else {
        l.push("*新闻联播标题获取失败（前一晚可能尚未发布）。*".to_string());
    }

    // 五、今日关注
    l.push(String::new());
    l.push("---".to_string());
    l.push(String::new());
    l.push("## 五、今日关注".to_string());
    l.push(String::new());
    l.push("| 情景 | 触发条件 | 应对动作 |".to_string());
    l.push("|------|----------|----------|".to_string());
    l.push("| **乐观** | A50 与金龙双双走高 + 昨日晋级率 ≥ 50% | 顺势跟进，主攻昨日强势题材的龙头 |".to_string());
    l.push("| **中性** | 外盘平稳 + 情绪延续昨日格局 | 持仓不动，只做有逻辑的方向，不开新仓 |".to_string());
    l.push("| **悲观** | A50 大幅下挫 + 昨日炸板率 > 30% | 降仓防守，回避高位连板，等情绪企稳 |".to_string());
    l.push(String::new());
    l.push("- **开盘 30 分钟**：观察竞价金额与高开/低开幅度是否与隔夜外盘匹配".to_string());
    l.push("- **昨日主线**：昨日涨停梯队题材是否有持续性（看连板股竞价承接）".to_string());
    l.push("- **今日事件**：对照「今日事件提醒」避开解禁抛压股，留意宏观数据发布时点".to_string());
    l.push("- **风险防控**：若昨日跌停家数 > 30，第一动作是降低仓位".to_string());
    l.push(String::new());
    l.push("---".to_string());
    l.push(String::new());
    l.push(format!("**报告生成时间**: {}", data.generated_at));
    l.push("**数据来源**: 腾讯财经、新浪财经、东方财富、同花顺、财联社、华尔街见闻、央视网".to_string());
    l.push(String::new());
    l.push("> **免责声明**: 本报告仅供参考，不构成投资建议。隔夜外盘为请求时刻最新报价，可能与正式收盘价有差异；请以交易所官方公告为准。".to_string());
    l.push(String::new());
    l.join("\n")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_render_morning_empty() {
        let d = MorningData { date: "2026-12-23".into(), prev: "2026-12-22".into(), ..Default::default() };
        let md = render(&d);
        assert!(md.contains("# A股今日早盘 — 2026-12-23"));
        assert!(md.contains("## 五、今日关注"));
        assert!(md.contains("免责声明"));
    }

    #[test]
    fn test_clip() {
        assert_eq!(clip("  abc\ndef ", 10), "abc def");
        assert_eq!(clip("12345", 3), "123…");
    }
}

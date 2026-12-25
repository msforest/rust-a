//! 领域层纯函数：指标计算，无 IO，可独立单测。
use crate::domain::model::Sentiment;

/// 简单移动平均
pub fn ma(closes: &[f64], n: usize) -> Option<f64> {
    if closes.len() < n || n == 0 {
        return None;
    }
    let slice = &closes[closes.len() - n..];
    Some(slice.iter().sum::<f64>() / n as f64)
}

/// 量比：最新一日成交量 / 前 5 日均量
pub fn volume_ratio(volumes: &[f64]) -> Option<f64> {
    if volumes.len() < 6 {
        return None;
    }
    let last = *volumes.last()?;
    let avg5: f64 = volumes[volumes.len() - 6..volumes.len() - 1].iter().sum::<f64>() / 5.0;
    if avg5 <= 0.0 {
        return None;
    }
    Some(last / avg5)
}

/// 量能温度档位
pub fn volume_label(ratio: Option<f64>) -> &'static str {
    match ratio {
        Some(r) if r > 1.3 => "放量",
        Some(r) if r < 0.8 => "缩量",
        Some(_) => "平量",
        None => "未知",
    }
}

/// 情绪周期定位（简化口径，与原脚本一致的档位判断）
pub fn sentiment_cycle(zt: usize, zb: usize, break_rate: f64, max_height: i32) -> String {
    if zt == 0 && zb == 0 {
        return "冰点".into();
    }
    if break_rate > 40.0 {
        return if max_height >= 5 { "分歧".into() } else { "退潮".into() };
    }
    if max_height >= 6 {
        return "高潮".into();
    }
    if zt >= 40 {
        return "主升".into();
    }
    if zt >= 20 {
        return "发酵".into();
    }
    "启动".into()
}

/// 计算情绪指标（给定三池数量）
pub fn build_sentiment(
    zt_count: usize,
    zb_count: usize,
    dt_count: usize,
    max_height: i32,
    ladder: Vec<(i32, usize)>,
) -> Sentiment {
    let break_rate = if zt_count + zb_count > 0 {
        (zb_count as f64 / (zt_count + zb_count) as f64 * 1000.0).round() / 10.0
    } else {
        0.0
    };
    let cycle = sentiment_cycle(zt_count, zb_count, break_rate, max_height);
    Sentiment {
        zt_count,
        zb_count,
        dt_count,
        break_rate,
        max_height,
        ladder,
        cycle,
    }
}

/// 情绪周期档位（否决式优先级判定：风险档优先于进攻档）
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Regime {
    InsufficientData,
    Ice,
    Startup,
    Ferment,
    MainRise,
    Climax,
    Divergence,
    Ebb,
}

impl Default for Regime {
    fn default() -> Self {
        Regime::InsufficientData
    }
}

impl Regime {
    pub fn label(self) -> &'static str {
        match self {
            Regime::InsufficientData => "数据不足",
            Regime::Ice => "冰点",
            Regime::Startup => "启动",
            Regime::Ferment => "发酵",
            Regime::MainRise => "主升",
            Regime::Climax => "高潮",
            Regime::Divergence => "分歧",
            Regime::Ebb => "退潮",
        }
    }

    /// (单票上限, 总仓上限, 观察纪律)——对齐 Python 版交易体系总纲
    pub fn discipline(self) -> (&'static str, &'static str, &'static str) {
        match self {
            Regime::InsufficientData => ("—", "—", "关键数据缺失，情绪周期未判定，不做仓位推断"),
            Regime::Ice | Regime::Ebb => ("0%", "0–10%", "不做新开仓；等炸板率回落且出现新的 2 板梯队"),
            Regime::Startup | Regime::Ferment => ("25%", "60%", "聚焦主线延续性，观察晋级率能否维持 25% 以上"),
            Regime::MainRise => ("25%", "60%", "顺势持有主线，盯炸板率是否抬头"),
            Regime::Climax => ("20%", "50%", "不追高，只做减仓观察"),
            Regime::Divergence => ("20%", "50%", "看能否分歧转一致、资金回流"),
        }
    }

    fn in_set(self, set: &[Regime]) -> bool {
        set.contains(&self)
    }
}

#[derive(Clone, Debug, Default)]
pub struct RegimeInput {
    /// 涨停/炸板/昨涨停三池是否均请求成功（区别于成功返回空数组）
    pub pools_ok: bool,
    pub zt: usize,
    pub zb: usize,
    pub dt: usize,
    pub max_height: i32,
    pub ladder: Vec<(i32, usize)>,
    pub yzt_count: usize,
    /// 昨涨停中今日仍涨停（现价 >= 涨停价）的家数
    pub advance_count: usize,
    pub breadth: Option<(usize, usize)>,
    pub volume_ratio: Option<f64>,
    pub index_up: bool,
}

#[derive(Clone, Debug, Default)]
pub struct RegimeOutcome {
    pub regime: Regime,
    pub br: Option<f64>,
    pub ar: Option<f64>,
    pub gap: Option<usize>,
    pub reasons: Vec<String>,
    pub tags: Vec<String>,
    pub watch: String,
    pub invalidation: String,
}

/// 情绪周期分类：阈值均为经验初值，待按日落快照回测校准。
/// 判档顺序即优先级：数据门控 → 退潮 → 分歧 → 冰点 → 高潮 → 主升 → 发酵 → 启动。
pub fn classify_regime(input: &RegimeInput) -> RegimeOutcome {
    let mut out = RegimeOutcome {
        regime: Regime::InsufficientData,
        ..Default::default()
    };
    if !input.pools_ok {
        out.reasons.push("涨停/炸板/昨涨停关键池取数失败，禁止把空数据判为冰点".into());
        out.watch = "待接口恢复后重新生成".into();
        out.invalidation = "—".into();
        return out;
    }

    let br = if input.zt + input.zb > 0 {
        Some((input.zb as f64 / (input.zt + input.zb) as f64 * 1000.0).round() / 10.0)
    } else {
        None
    };
    let ar = if input.yzt_count > 0 {
        Some((input.advance_count as f64 / input.yzt_count as f64 * 1000.0).round() / 10.0)
    } else {
        None
    };
    let h = input.max_height;
    // 梯队断层：1..=H 中涨停家数为 0 的板层数
    let gap = if h >= 3 {
        let has = |k: i32| input.ladder.iter().any(|(lv, cnt)| *lv == k && *cnt > 0);
        Some((1..=h).filter(|&k| !has(k)).count())
    } else {
        Some(0)
    };
    let br_v = br.unwrap_or(0.0);
    let ar_v = ar.unwrap_or(0.0);
    let gap_v = gap.unwrap_or(0);
    let ar_ok = ar.is_some();

    let regime = if input.dt >= 30 || (br_v >= 40.0 && ar_ok && ar_v < 25.0) || (h <= 2 && br_v >= 35.0) {
        Regime::Ebb
    } else if (br_v >= 35.0 && h >= 4)
        || (br_v >= 30.0 && gap_v >= 1 && h >= 4)
        || (ar_ok && ar_v < 25.0 && h >= 5)
    {
        Regime::Divergence
    } else if input.zt <= 15 && h <= 2 && br_v < 40.0 {
        Regime::Ice
    } else if h >= 6 && br_v < 25.0 && ar_ok && ar_v >= 40.0 && gap_v == 0 {
        Regime::Climax
    } else if input.zt >= 50 && br_v < 25.0 && ar_ok && ar_v >= 35.0 && h >= 3 {
        Regime::MainRise
    } else if input.zt >= 25 && br_v < 30.0 && ar_ok && ar_v >= 25.0 {
        Regime::Ferment
    } else {
        Regime::Startup
    };
    out.regime = regime;
    out.br = br;
    out.ar = ar;
    out.gap = gap;

    out.reasons.push(format!(
        "涨停 {} · 炸板 {} · 跌停 {} · 炸板率 {}% · 最高 {} 板 · 梯队断层 {} 层 · 晋级率 {}",
        input.zt, input.zb, input.dt,
        br.map(|v| format!("{:.1}", v)).unwrap_or_else(|| "—".into()),
        h, gap_v,
        ar.map(|v| format!("{:.1}%", v)).unwrap_or_else(|| "未验证".into()),
    ));
    if br.is_none() {
        out.reasons.push("三池返回空，请确认是否非交易日或数据尚未更新".into());
    }
    if ar.is_none() {
        out.tags.push("昨涨停数据缺失，晋级率未参与判档".into());
    }

    // 广度 / 量能修正标签（不改主档）
    if let Some((u, d)) = input.breadth {
        if u + d > 0 && input.index_up && (u as f64 / (u + d) as f64 * 100.0) < 40.0 {
            out.tags.push("指数强、广度弱，结构性脆弱".into());
        }
    }
    if let Some(vr) = input.volume_ratio {
        if vr < 0.8 && regime.in_set(&[Regime::Ferment, Regime::MainRise, Regime::Climax]) {
            out.tags.push("缩量，持续性待验证".into());
        }
        if vr > 1.3 && regime.in_set(&[Regime::Divergence, Regime::Ebb]) {
            out.tags.push("放量负反馈".into());
        }
    }
    if gap_v >= 1 && regime.in_set(&[Regime::Startup, Regime::Ferment, Regime::MainRise]) {
        out.tags.push("梯队断层，高度受限".into());
    }

    out.watch = match regime {
        Regime::Ebb | Regime::Ice => "炸板率是否回落至 30% 以下、是否出现新的 2 板梯队".into(),
        Regime::Divergence => "龙头能否分歧转一致、高位股是否止跌、资金是否回流".into(),
        Regime::Climax => "高位是否出现负反馈、炸板率是否抬升".into(),
        Regime::MainRise | Regime::Ferment | Regime::Startup => {
            "晋级率能否维持 25% 以上、炸板率是否低于 30%、梯队是否无断层".into()
        }
        Regime::InsufficientData => "待接口恢复后重新生成".into(),
    };
    out.invalidation = match regime {
        Regime::MainRise | Regime::Climax => {
            "若次日晋级率 <20% 且炸板率 ≥35%，则回退防守档并提示规则需校准".into()
        }
        Regime::Ferment | Regime::Startup => {
            "若连续两日炸板率 ≥40% 或晋级率 <20%，则降级为退潮/冰点".into()
        }
        Regime::Divergence => "若分歧转一致（晋级率 ≥35% 且炸板率 <25%），则重回主升".into(),
        Regime::Ebb | Regime::Ice => "若炸板率 <25% 且出现完整 3 板梯队，则视为启动信号".into(),
        Regime::InsufficientData => "—".into(),
    };
    out
}

/// 下一个交易日（简化：只跳周末）
pub fn next_trade_date(date: &str) -> String {
    use chrono::{Datelike, Duration, NaiveDate};
    if let Ok(d) = NaiveDate::parse_from_str(date, "%Y-%m-%d") {
        let mut n = d + Duration::days(1);
        while n.weekday().num_days_from_monday() >= 5 {
            n += Duration::days(1);
        }
        n.format("%Y-%m-%d").to_string()
    } else {
        date.to_string()
    }
}

/// 上一个交易日（简化：只跳周末，最多回溯 14 天）
pub fn prev_trade_date(date: &str) -> String {
    use chrono::{Datelike, Duration, NaiveDate};
    if let Ok(d) = NaiveDate::parse_from_str(date, "%Y-%m-%d") {
        for i in 1..=14 {
            let cand = d - Duration::days(i);
            if cand.weekday().num_days_from_monday() < 5 {
                return cand.format("%Y-%m-%d").to_string();
            }
        }
    }
    date.to_string()
}

/// 格式化金额（元 -> 亿元字符串）
pub fn fmt_yi(yuan: f64) -> String {
    format!("{:.2}亿", yuan / 1e8)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_ma() {
        assert_eq!(ma(&[1.0, 2.0, 3.0, 4.0], 2), Some(3.5));
        assert_eq!(ma(&[1.0], 2), None);
    }

    #[test]
    fn test_volume_ratio() {
        assert_eq!(volume_ratio(&[10.0, 10.0, 10.0, 10.0, 10.0, 20.0]), Some(2.0));
    }

    #[test]
    fn test_next_trade_date() {
        // 2026-12-21 是周一 -> 次日周二
        assert_eq!(next_trade_date("2026-12-21"), "2026-12-22");
        // 周五 -> 周一
        assert_eq!(next_trade_date("2026-12-25"), "2026-12-28");
    }

    #[test]
    fn test_prev_trade_date() {
        // 周一 -> 上周五
        assert_eq!(prev_trade_date("2026-12-21"), "2026-12-18");
        // 周二 -> 周一
        assert_eq!(prev_trade_date("2026-12-22"), "2026-12-21");
    }

    fn regime_input() -> RegimeInput {
        RegimeInput {
            pools_ok: true,
            zt: 60,
            zb: 10,
            dt: 3,
            max_height: 4,
            ladder: vec![(1, 40), (2, 12), (3, 5), (4, 3)],
            yzt_count: 40,
            advance_count: 20,
            breadth: Some((3000, 2000)),
            volume_ratio: Some(1.0),
            index_up: true,
        }
    }

    #[test]
    fn regime_blocks_on_missing_pools() {
        let mut input = regime_input();
        input.pools_ok = false;
        input.zt = 0;
        input.zb = 0;
        assert_eq!(classify_regime(&input).regime, Regime::InsufficientData);
    }

    #[test]
    fn regime_risk_takes_priority_over_count() {
        let mut input = regime_input();
        input.zt = 120; // 涨停很多，但承接崩了
        input.zb = 100;
        input.advance_count = 5;
        let out = classify_regime(&input);
        assert_eq!(out.regime, Regime::Ebb);
        assert_eq!(out.br, Some(45.5));
    }

    #[test]
    fn regime_classifies_climax_and_gap() {
        let mut input = regime_input();
        input.max_height = 7;
        input.ladder = vec![(1, 40), (2, 12), (3, 5), (4, 3), (5, 2), (6, 1), (7, 1)];
        input.advance_count = 36; // 90%
        assert_eq!(classify_regime(&input).regime, Regime::Climax);

        input.ladder.retain(|(lv, _)| *lv != 3); // 断层
        let out = classify_regime(&input);
        assert_eq!(out.gap, Some(1));
        assert!(out.tags.iter().any(|t| t.contains("梯队断层")));
    }

    #[test]
    fn regime_tags_breadth_divergence() {
        let mut input = regime_input();
        input.breadth = Some((1000, 3000)); // 上涨占比 25%
        let out = classify_regime(&input);
        assert!(out.tags.iter().any(|t| t.contains("广度弱")));
    }
}

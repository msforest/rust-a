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
}

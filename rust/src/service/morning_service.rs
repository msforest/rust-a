//! 今日早盘服务编排：隔夜外盘 + 昨日 A 股回顾 + 今日事件 + 隔夜要闻 -> Markdown。
//! 每个数据源失败降级为空，保证报告总能产出（与复盘/板块龙头一致的容错风格）。
use crate::datasource::{cls, eastmoney as em, overnight, tencent, ths, DataSources};
use crate::domain::metrics;
use crate::domain::morning::*;
use crate::error::AppResult;
use crate::service::report_service::ProgressCallback;
use std::collections::HashSet;

pub async fn generate(
    ds: &DataSources,
    date: &str,
    cb: &dyn ProgressCallback,
) -> AppResult<String> {
    let http = &ds.ctx.http;
    let prev = metrics::prev_trade_date(date);
    let prev_ymd: String = prev.chars().filter(|c| *c != '-').collect();
    let mut data = MorningData {
        date: date.to_string(),
        prev: prev.clone(),
        generated_at: chrono::Local::now().format("%Y-%m-%d %H:%M").to_string(),
        ..Default::default()
    };

    let total_steps = 10u32;
    let mut step = 0u32;
    macro_rules! progress {
        ($msg:expr) => {{
            step += 1;
            cb.on_progress(step * 100 / total_steps, $msg.to_string());
        }};
    }

    // ① 隔夜外盘：腾讯美股 + 新浪外盘/国内期货
    progress!("正在获取隔夜外盘");
    data.us = overnight::us_indices(http).await.unwrap_or_default();
    data.overseas = overnight::sina_overseas(http).await.unwrap_or_default();
    data.futures = overnight::sina_futures_night(http).await.unwrap_or_default();

    // ② A 股主要指数昨收 + 量能温度
    progress!("正在获取A股指数昨收与量能");
    data.cn_indices = tencent::get_indices(http).await.unwrap_or_default();
    data.volume_ratio = tencent::volume_ratio(http).await;

    // ③ 昨日打板情绪 + 同花顺题材归因
    progress!("正在获取昨日打板情绪");
    let zt = em::zt_pool(http, &prev_ymd).await.unwrap_or_default();
    let zb = em::zb_pool(http, &prev_ymd).await.unwrap_or_default();
    let dt = em::dt_pool(http, &prev_ymd).await.unwrap_or_default();
    let mut ladder: Vec<(i32, usize)> = Vec::new();
    for row in &zt {
        if let Some(pair) = ladder.iter_mut().find(|(k, _)| *k == row.limit_days) {
            pair.1 += 1;
        } else {
            ladder.push((row.limit_days, 1));
        }
    }
    ladder.sort_by(|a, b| a.0.cmp(&b.0));
    let max_height = zt.iter().map(|r| r.limit_days).max().unwrap_or(0);
    data.sentiment = metrics::build_sentiment(zt.len(), zb.len(), dt.len(), max_height, ladder);
    // 早盘脚本的情绪周期四档口径（与复盘脚本略有差异）
    let br = data.sentiment.break_rate;
    data.sentiment.cycle = if zb.len() > 30 || (br > 30.0 && zt.len() < 50) {
        "退潮、冰点".to_string()
    } else if zt.len() > 80 && br < 20.0 {
        "发酵、主升".to_string()
    } else if br > 30.0 && max_height <= 3 {
        "高潮、分歧".to_string()
    } else {
        "冰点、启动".to_string()
    };
    data.follow = em::yesterday_zt(http, &prev_ymd).await.unwrap_or_default();
    data.themes = ths::limit_up_themes(http, &prev_ymd).await.unwrap_or_default();
    data.zt_pool = zt;

    // ④ 昨日板块主线（涨跌快照 + 主力资金流）
    progress!("正在获取板块涨跌与资金流");
    data.industry_chg = em::board_list(http, "industry").await.unwrap_or_default();
    data.concept_chg = em::board_list(http, "concept").await.unwrap_or_default();
    data.industry_fund = em::board_fund_flow(http, "industry").await.unwrap_or_default();
    data.concept_fund = em::board_fund_flow(http, "concept").await.unwrap_or_default();

    // ⑤ 昨日龙虎榜
    progress!("正在获取昨日龙虎榜");
    data.dragon_tiger = em::dragon_tiger(http, &prev).await.unwrap_or_default();

    // ⑥ 今日事件：新股 / 解禁 / 业绩预告
    progress!("正在获取今日新股与解禁");
    data.ipos = em::ipo_apply(http, date).await.unwrap_or_default().into_iter()
        .map(|r| MorningIpo { name: r.name, board: r.board, issue_price: r.issue_price, issue_pe: r.issue_pe })
        .collect();
    let lift_filter = format!("(FREE_DATE>='{}')(FREE_DATE<='{}')", date, date);
    let lifts = em::datacenter(http, "RPT_LIFT_STAGE", &lift_filter, 100, "LIFT_MARKET_CAP")
        .await.unwrap_or_default();
    data.lifts = lifts.iter().map(|r| MorningLift {
        code: em::ss(r.get("SECURITY_CODE")),
        name: em::ss(r.get("SECURITY_NAME_ABBR")),
        kind: em::ss(r.get("FREE_SHARES_TYPE")),
        mktcap_yi: em::sf(r.get("LIFT_MARKET_CAP")) / 10000.0,
    }).take(10).collect();

    progress!("正在获取近7日业绩预告");
    use chrono::{Duration, NaiveDate};
    let start = NaiveDate::parse_from_str(date, "%Y-%m-%d")
        .map(|d| (d - Duration::days(7)).format("%Y-%m-%d").to_string())
        .unwrap_or_else(|_| date.to_string());
    let fc_filter = format!("(NOTICE_DATE>='{}')", start);
    let fc_rows = em::datacenter(http, "RPT_PUBLIC_OP_NEWPREDICT", &fc_filter, 100, "NOTICE_DATE")
        .await.unwrap_or_default();
    let mut seen: HashSet<(String, String)> = HashSet::new();
    for r in fc_rows {
        let notice_date: String = em::ss(r.get("NOTICE_DATE")).chars().take(10).collect();
        let code = em::ss(r.get("SECURITY_CODE"));
        if code.is_empty() || !seen.insert((notice_date.clone(), code.clone())) { continue; }
        let content: String = em::ss(r.get("PREDICT_CONTENT")).chars().take(40).collect();
        data.forecasts.push(Forecast {
            notice_date,
            code,
            name: em::ss(r.get("SECURITY_NAME_ABBR")),
            forecast_type: em::ss(r.get("PREDICT_TYPE")),
            content,
        });
        if data.forecasts.len() >= 10 { break; }
    }

    // ⑦ 今日宏观日历
    progress!("正在获取今日宏观日历");
    data.macro_events = overnight::wscn_macro(http, date, 3).await.unwrap_or_default();

    // ⑧ 隔夜要闻：财联社（前一交易日 17:00 至今）+ 华尔街见闻 + 新闻联播
    progress!("正在获取隔夜要闻");
    let from = format!("{} 17:00:00", prev);
    let mut cls_rows = cls::telegraph_with_ts(http, 50).await.unwrap_or_default();
    cls_rows.retain(|(t, _)| !t.is_empty() && *t >= from);
    cls_rows.sort_by(|a, b| b.0.cmp(&a.0));
    data.cls_news = cls_rows;

    let lives = overnight::wscn_lives(http, 100).await.unwrap_or_default();
    let headlines: Vec<overnight::NewsItem> = lives.iter()
        .filter(|n| n.importance == 2).take(5).cloned().collect();
    data.wscn_headlines = if headlines.is_empty() {
        lives.into_iter().take(5).collect()
    } else {
        headlines
    };
    data.xwlb = overnight::cctv_titles(http, date).await.unwrap_or(None);

    progress!("正在组装早盘报告");
    cb.on_progress(100, "数据汇总完成".to_string());
    Ok(render(&data))
}

//! 服务编排层：串起取数 -> 计算 -> 拼装流程，向 Kotlin 回报进度。
use crate::datasource::{eastmoney as em, fallback, tencent, DataSources};
use crate::domain::metrics;
use crate::domain::model::ReportData;
use crate::error::AppResult;

/// 进度回调 trait（uniffi 外部接口，由 Kotlin 实现）
pub trait ProgressCallback: Send + Sync {
    fn on_progress(&self, percent: u32, message: String);
}

/// 采集全部数据。每个数据源失败都降级为空，保证报告总能产出。
pub async fn collect_data(
    ds: &DataSources,
    date: &str,
    cb: &dyn ProgressCallback,
) -> AppResult<ReportData> {
    let http = &ds.ctx.http;
    let date_ymd: String = date.chars().filter(|c| *c != '-').collect();
    let mut data = ReportData::default();
    data.date = date.to_string();
    data.pools_ok = true;

    let total_steps = 12u32;
    let mut step = 0u32;
    macro_rules! progress {
        ($msg:expr) => {{
            step += 1;
            cb.on_progress(step * 100 / total_steps, $msg.to_string());
        }};
    }

    // 1. 指数
    progress!("正在获取主要指数");
    data.indices = tencent::get_indices(http).await.unwrap_or_default();

    // 2. 行业板块（含降级）
    progress!("正在获取行业板块");
    data.industries = fallback::industry_board(http).await.unwrap_or_default();

    // 3. 概念板块（含降级）
    progress!("正在获取概念板块");
    data.concepts = fallback::concept_board(http).await.unwrap_or_default();

    // 4. 涨停池
    progress!("正在获取涨停池");
    let zt_res = em::zt_pool(http, &date_ymd).await;
    data.pools_ok &= zt_res.is_ok();
    data.zt_pool = zt_res.unwrap_or_default();

    // 5. 炸板/跌停池 -> 情绪
    progress!("正在计算打板情绪");
    let zb_res = em::zb_pool(http, &date_ymd).await;
    data.pools_ok &= zb_res.is_ok();
    let zb = zb_res.unwrap_or_default();
    let dt = em::dt_pool(http, &date_ymd).await.unwrap_or_default();
    let mut ladder_vec: Vec<(i32, usize)> = Vec::new();
    for row in &data.zt_pool {
        if let Some(pair) = ladder_vec.iter_mut().find(|(k, _)| *k == row.limit_days) {
            pair.1 += 1;
        } else {
            ladder_vec.push((row.limit_days, 1));
        }
    }
    ladder_vec.sort_by(|a, b| a.0.cmp(&b.0));
    let max_height = data.zt_pool.iter().map(|r| r.limit_days).max().unwrap_or(0);
    data.sentiment = metrics::build_sentiment(
        data.zt_pool.len(), zb.len(), dt.len(), max_height, ladder_vec,
    );

    // 6. 昨涨停晋级
    progress!("正在计算晋级率");
    let yzt_res = em::yesterday_zt(http, &date_ymd).await;
    data.pools_ok &= yzt_res.is_ok();
    data.yesterday = yzt_res.unwrap_or_default();

    // 7. 龙虎榜
    progress!("正在获取龙虎榜");
    data.dragon_tiger = em::dragon_tiger(http, date).await.unwrap_or_default();

    // 8. 北向资金
    progress!("正在获取北向资金");
    data.northbound = crate::datasource::ths::northbound(http).await.unwrap_or_default();

    // 9. 资金流
    progress!("正在获取资金流向");
    data.industry_fund = fallback::fund_flow_or_degraded(em::board_fund_flow(http, "industry").await).await;
    data.concept_fund = fallback::fund_flow_or_degraded(em::board_fund_flow(http, "concept").await).await;

    // 10. 量能 + 涨跌家数 + 昨日两市成交额
    progress!("正在计算量能与涨跌家数");
    data.volume_ratio = tencent::volume_ratio(http).await;
    data.breadth = em::market_breadth(http).await.unwrap_or_default();
    data.prev_two_market_turnover_yi = em::prev_two_market_turnover(http, date).await;

    // 11. 涨停题材 / 两融
    progress!("正在获取题材与两融");
    data.themes = crate::datasource::ths::limit_up_themes(http, &date_ymd)
        .await.unwrap_or_default();
    data.margin = em::margin_balance(http).await.unwrap_or_default();

    // 12. 明日解禁 / 新股
    progress!("正在获取明日关注");
    let tomorrow = metrics::next_trade_date(date);
    data.lift_tomorrow = em::lift_stocks(http, &tomorrow).await.unwrap_or_default();
    data.ipo_tomorrow = em::ipo_apply(http, &tomorrow).await.unwrap_or_default();

    cb.on_progress(100, "数据汇总完成".to_string());
    Ok(data)
}

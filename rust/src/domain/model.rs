//! 领域数据模型：报告所需的全部数据结构，纯数据无 IO。
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct IndexQuote {
    pub name: String,
    pub price: f64,
    pub change_pct: f64,
    pub change_amt: f64,
    pub pb: Option<f64>,
    pub dividend_yield: f64,
    pub turnover_yi: Option<f64>,
    pub turnover_pct: Option<f64>,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct BoardRow {
    pub code: String,
    pub name: String,
    pub change_pct: f64,
    pub turnover_yi: Option<f64>,
    /// 数据来源口径标记（东财 / 同花顺 / 新浪）
    pub src: Option<String>,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct BoardSet {
    pub top: Vec<BoardRow>,
    pub bottom: Vec<BoardRow>,
    pub leader: Option<BoardRow>,
    pub all_count: usize,
    pub avg_change: Option<f64>,
    pub degraded: bool,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct FundRow {
    pub code: String,
    pub name: String,
    pub change_pct: f64,
    pub main_net: f64,
    pub main_pct: Option<f64>,
    pub leader: String,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct FundFlow {
    pub inflow: Vec<FundRow>,
    pub outflow: Vec<FundRow>,
    pub in_count: usize,
    pub out_count: usize,
    pub degraded: bool,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct Sentiment {
    pub zt_count: usize,
    pub zb_count: usize,
    pub dt_count: usize,
    pub break_rate: f64,
    pub max_height: i32,
    /// 连板梯队：板数 -> 家数
    pub ladder: Vec<(i32, usize)>,
    pub cycle: String,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct YesterdayFollow {
    pub count: usize,
    pub advance_rate: f64,
    pub up_count: usize,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct LimitPoolRow {
    pub code: String,
    pub name: String,
    pub pct: f64,
    pub limit_days: i32,
    pub first_seal: String,
    pub industry: String,
    pub zt_stat: String,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct DragonTigerRow {
    pub code: String,
    pub name: String,
    pub reason: String,
    pub change_pct: f64,
    pub net_buy_wan: f64,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct NorthBound {
    pub hgt_close: Option<f64>,
    pub sgt_close: Option<f64>,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct Margin {
    pub date: String,
    pub balance_yi: f64,
    pub chg_yi: f64,
    pub rzjme_yi: f64,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct Breadth {
    pub up: Option<usize>,
    pub down: Option<usize>,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct ThemeStat {
    pub themes: Vec<(String, usize)>,
    pub board_types: Vec<(String, usize)>,
    pub count: usize,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct LiftRow {
    pub code: String,
    pub name: String,
    pub kind: String,
    pub mktcap_yi: f64,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct IpoRow {
    pub name: String,
    pub board: String,
    pub issue_price: Option<f64>,
    pub issue_pe: Option<f64>,
}

/// 一份完整报告所需的全部数据快照
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct ReportData {
    pub date: String,
    pub indices: Vec<IndexQuote>,
    pub industries: BoardSet,
    pub concepts: BoardSet,
    pub sentiment: Sentiment,
    pub yesterday: YesterdayFollow,
    pub zt_pool: Vec<LimitPoolRow>,
    pub zb_pool: Vec<LimitPoolRow>,
    pub dragon_tiger: Vec<DragonTigerRow>,
    pub northbound: NorthBound,
    pub industry_fund: FundFlow,
    pub concept_fund: FundFlow,
    pub volume_ratio: Option<f64>,
    /// 上一交易日两市成交额（亿元，上证+深证日K同口径）
    pub prev_two_market_turnover_yi: Option<f64>,
    pub breadth: Breadth,
    pub themes: ThemeStat,
    pub margin: Margin,
    pub lift_tomorrow: Vec<LiftRow>,
    pub ipo_tomorrow: Vec<IpoRow>,
    /// 涨停/炸板/昨涨停三池是否均请求成功（区别于成功返回空数组）
    pub pools_ok: bool,
}

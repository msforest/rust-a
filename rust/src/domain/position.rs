//! 预留：持仓台账模型（本期只定义数据结构，不参与报告生成）。
//! 对应 Python 台账字段：代码/名称/建仓日/成本价/仓位%/止损位/持有逻辑。
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct Position {
    pub code: String,
    pub name: String,
    pub open_date: Option<String>,
    pub cost: f64,
    pub weight_pct: Option<f64>,
    pub stop_loss: Option<f64>,
    pub logic: String,
}

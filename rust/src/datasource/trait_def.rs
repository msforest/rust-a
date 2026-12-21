//! 数据源抽象：面向 trait 编程，方便后期替换/新增实现。
use crate::domain::model::*;
use crate::error::AppResult;

/// 行情数据源通用 trait（预留，供扩展）。
pub trait MarketDataSource: Send + Sync {
    fn name(&self) -> &'static str;
}

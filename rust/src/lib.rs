//! Rust 核心库入口：uniffi 导出给 Kotlin 的稳定接口（防腐层）。
//! 内部结构可自由重构，只要这里的 DTO 与函数签名不变，Kotlin 侧零改动。

pub mod config;
pub mod error;
pub mod infra;
pub mod domain;
pub mod datasource;
pub mod service;

use chrono::{Datelike, Local, NaiveDate};

uniffi::setup_scaffolding!();

/// Kotlin 实现的进度回调接口
#[uniffi::export(callback_interface)]
pub trait ReportProgress: Send + Sync {
    fn on_progress(&self, percent: i32, message: String);
}

/// 供 Kotlin 回调使用的桥接适配器（把 uniffi 回调适配成内部 trait）
struct ProgressBridge {
    inner: Box<dyn ReportProgress>,
}

impl service::report_service::ProgressCallback for ProgressBridge {
    fn on_progress(&self, percent: u32, message: String) {
        self.inner.on_progress(percent as i32, message);
    }
}

/// 生成复盘报告（含进度回调）。
/// date 格式 YYYY-MM-DD，留空则取今天。
/// 加 core_ 前缀避免与 Kotlin 封装层同名方法冲突。
#[uniffi::export(async_runtime = "tokio")]
pub async fn core_generate_report(
    date: String,
    progress: Box<dyn ReportProgress>,
) -> Result<String, error::AppError> {
    let date = normalize_date(&date);
    validate_date(&date)?;

    let ds = datasource::DataSources::new()?;
    let cb = ProgressBridge { inner: progress };
    let data = service::report_service::collect_data(&ds, &date, &cb).await?;
    domain::chapters::assemble(&data)
}

/// 获取当天日期（本地时区），供 Kotlin 初始化
#[uniffi::export]
pub fn core_today() -> String {
    Local::now().format("%Y-%m-%d").to_string()
}

/// 生成默认报告文件名
#[uniffi::export]
pub fn core_report_filename(date: String) -> String {
    let d = normalize_date(&date);
    format!("{}-复盘.md", d)
}

/// 生成板块龙头报告文件名
#[uniffi::export]
pub fn core_sector_leader_filename(date: String) -> String {
    let d = normalize_date(&date);
    format!("{}-板块龙头.md", d)
}

/// 生成板块龙头筛选报告（资金→板块→龙头三步漏斗，含进度回调）。
#[uniffi::export(async_runtime = "tokio")]
pub async fn core_generate_sector_leaders(
    date: String,
    progress: Box<dyn ReportProgress>,
) -> Result<String, error::AppError> {
    let date = normalize_date(&date);
    validate_date(&date)?;
    let ds = datasource::DataSources::new()?;
    let cb = ProgressBridge { inner: progress };
    service::sector_leader_service::generate(&ds, &date, &cb).await
}

/// 生成今日早盘报告文件名
#[uniffi::export]
pub fn core_morning_filename(date: String) -> String {
    let d = normalize_date(&date);
    format!("{}-早盘.md", d)
}

/// 生成今日早盘报告（隔夜外盘 + 昨日回顾 + 今日事件 + 隔夜要闻，含进度回调）。
#[uniffi::export(async_runtime = "tokio")]
pub async fn core_generate_morning(
    date: String,
    progress: Box<dyn ReportProgress>,
) -> Result<String, error::AppError> {
    let date = normalize_date(&date);
    validate_date(&date)?;
    let ds = datasource::DataSources::new()?;
    let cb = ProgressBridge { inner: progress };
    service::morning_service::generate(&ds, &date, &cb).await
}

/// 生成尾盘买入报告文件名
#[uniffi::export]
pub fn core_tail_buy_filename(date: String) -> String {
    let d = normalize_date(&date);
    format!("{}-尾盘.md", d)
}

/// 生成尾盘买入候选报告（大盘过滤 + 雷区 + L1 + Step4，含进度回调）。
#[uniffi::export(async_runtime = "tokio")]
pub async fn core_generate_tail_buy(
    date: String,
    progress: Box<dyn ReportProgress>,
) -> Result<String, error::AppError> {
    let date = normalize_date(&date);
    validate_date(&date)?;
    let ds = datasource::DataSources::new()?;
    let cb = ProgressBridge { inner: progress };
    service::tail_service::generate(&ds, &date, &cb).await
}

fn normalize_date(date: &str) -> String {
    if date.trim().is_empty() {
        Local::now().format("%Y-%m-%d").to_string()
    } else {
        date.trim().to_string()
    }
}

fn validate_date(date: &str) -> Result<(), error::AppError> {
    match NaiveDate::parse_from_str(date, "%Y-%m-%d") {
        Ok(d) => {
            if d.year() < 2000 || d.year() > 2100 {
                Err(error::AppError::InvalidDate(format!("年份超出范围: {}", date)))
            } else {
                Ok(())
            }
        }
        Err(_) => Err(error::AppError::InvalidDate(format!(
            "日期格式应为 YYYY-MM-DD: {}", date
        ))),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn test_normalize_and_validate() {
        assert_eq!(normalize_date("2026-12-21"), "2026-12-21");
        assert!(validate_date("2026-12-21").is_ok());
        assert!(validate_date("20261221").is_err());
    }
}

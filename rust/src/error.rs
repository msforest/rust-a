use thiserror::Error;

/// 全局统一错误类型：所有层共用，经 uniffi 映射为 Kotlin 异常。
/// flat_error：所有变体收敛为一条字符串消息，映射为 Kotlin RuntimeException。
#[derive(Debug, Error, uniffi::Error)]
#[uniffi(flat_error)]
pub enum AppError {
    #[error("网络请求失败: {0}")]
    Http(String),

    #[error("数据解析失败: {0}")]
    Parse(String),

    #[error("数据源全部不可用: {0}")]
    DataSource(String),

    #[error("无效日期: {0}")]
    InvalidDate(String),

    #[error("IO 错误: {0}")]
    Io(String),

    #[error("内部错误: {0}")]
    Other(String),
}

impl From<reqwest::Error> for AppError {
    fn from(e: reqwest::Error) -> Self {
        AppError::Http(e.to_string())
    }
}

impl From<serde_json::Error> for AppError {
    fn from(e: serde_json::Error) -> Self {
        AppError::Parse(e.to_string())
    }
}

impl From<std::io::Error> for AppError {
    fn from(e: std::io::Error) -> Self {
        AppError::Io(e.to_string())
    }
}

impl From<regex::Error> for AppError {
    fn from(e: regex::Error) -> Self {
        AppError::Parse(e.to_string())
    }
}

pub type AppResult<T> = Result<T, AppError>;

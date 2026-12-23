pub mod trait_def;
pub mod tencent;
pub mod eastmoney;
pub mod ths;
pub mod sina;
pub mod fallback;
pub mod cls;
pub mod overnight;
pub mod tail;

use crate::error::AppResult;
use crate::infra::http::HttpClient;
use std::sync::Arc;

/// 数据源上下文：所有数据源共享的 HTTP 客户端与配置。
#[derive(Clone)]
pub struct DsContext {
    pub http: Arc<HttpClient>,
}

/// 数据源聚合器：组合各个数据源实现，供服务层调用。
pub struct DataSources {
    pub ctx: DsContext,
}

impl DataSources {
    pub fn new() -> AppResult<Self> {
        let http = Arc::new(HttpClient::new()?);
        Ok(Self { ctx: DsContext { http } })
    }
}

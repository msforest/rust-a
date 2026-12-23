use crate::config;
use crate::error::{AppError, AppResult};
use crate::infra::ratelimit::RateLimiter;
use reqwest::Client;
use std::sync::Arc;

/// HTTP 客户端封装：复用连接、按请求显式设置 UA/Referer、东财节流。
/// 不在 ClientBuilder 上设默认 UA：reqwest::header() 是 append，叠加自定义 UA 会出现双 UA 头。
pub struct HttpClient {
    client: Client,
    /// 东财专用节流器（1s 间隔），其它源不节流
    em_limiter: Arc<RateLimiter>,
}

impl HttpClient {
    pub fn new() -> AppResult<Self> {
        let client = Client::builder()
            .timeout(std::time::Duration::from_secs(config::HTTP_TIMEOUT_SECS))
            .build()
            .map_err(|e| AppError::Http(e.to_string()))?;
        Ok(Self {
            client,
            em_limiter: Arc::new(RateLimiter::new(config::EM_MIN_INTERVAL_MS)),
        })
    }

    /// 普通 GET（腾讯、同花顺、新浪等，不节流）
    pub async fn get_text(
        &self,
        url: &str,
        referer: Option<&str>,
    ) -> AppResult<String> {
        self.get_text_with_ua(url, referer, config::UA).await
    }

    /// 自定义 UA 的 GET（财联社等按 UA 区分 Web/App 的站点使用）
    pub async fn get_text_with_ua(
        &self,
        url: &str,
        referer: Option<&str>,
        ua: &str,
    ) -> AppResult<String> {
        let mut req = self.client.get(url).header("User-Agent", ua);
        if let Some(r) = referer {
            req = req.header("Referer", r);
        }
        let resp = req.send().await?;
        let status = resp.status();
        if status == reqwest::StatusCode::FORBIDDEN || status == reqwest::StatusCode::TOO_MANY_REQUESTS {
            return Err(AppError::Http(format!("接口返回 {}，可能已限流", status.as_u16())));
        }
        resp.bytes()
            .await
            .map(|b| String::from_utf8_lossy(&b).into_owned())
            .map_err(|e| AppError::Http(e.to_string()))
    }

    /// 腾讯行情接口返回 GBK 编码，需单独解码
    pub async fn get_gbk(&self, url: &str) -> AppResult<String> {
        self.get_gbk_with_referer(url, None).await
    }

    /// 带 Referer 的 GBK 接口（新浪 hq.sinajs.cn 等）
    pub async fn get_gbk_with_referer(
        &self,
        url: &str,
        referer: Option<&str>,
    ) -> AppResult<String> {
        let mut req = self.client.get(url).header("User-Agent", config::UA);
        if let Some(r) = referer {
            req = req.header("Referer", r);
        }
        let resp = req.send().await?;
        let bytes = resp.bytes().await.map_err(|e| AppError::Http(e.to_string()))?;
        let (decoded, _, _) = encoding_rs::GBK.decode(&bytes);
        Ok(decoded.into_owned())
    }

    /// 东财 GET（带节流 + 重试），返回 JSON 文本
    pub async fn get_eastmoney(
        &self,
        url: &str,
        params: &[(&str, String)],
        referer: &str,
    ) -> AppResult<String> {
        let mut last_err: Option<AppError> = None;
        for attempt in 0..config::EM_RETRY {
            self.em_limiter.acquire().await;
            let result = async {
                let resp = self
                    .client
                    .get(url)
                    .query(&params)
                    .header("User-Agent", config::UA)
                    .header("Referer", referer)
                    .send()
                    .await?;
                let status = resp.status();
                if status == reqwest::StatusCode::FORBIDDEN || status == reqwest::StatusCode::TOO_MANY_REQUESTS {
                    return Err(AppError::Http(format!("东财返回 {}", status.as_u16())));
                }
                resp.text().await.map_err(AppError::from)
            }
            .await;
            match result {
                Ok(text) => return Ok(text),
                Err(e) => {
                    last_err = Some(e);
                    if attempt + 1 < config::EM_RETRY {
                        let backoff = 2u64.pow(attempt);
                        tokio::time::sleep(std::time::Duration::from_secs(backoff)).await;
                    }
                }
            }
        }
        Err(last_err.unwrap_or_else(|| AppError::DataSource("东财请求失败".into())))
    }
}

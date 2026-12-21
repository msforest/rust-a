use crate::config;
use crate::error::{AppError, AppResult};
use crate::infra::ratelimit::RateLimiter;
use reqwest::Client;
use std::sync::Arc;

/// HTTP 客户端封装：复用连接、统一 UA/Referer、东财节流。
pub struct HttpClient {
    client: Client,
    /// 东财专用节流器（1s 间隔），其它源不节流
    em_limiter: Arc<RateLimiter>,
}

impl HttpClient {
    pub fn new() -> AppResult<Self> {
        let client = Client::builder()
            .timeout(std::time::Duration::from_secs(config::HTTP_TIMEOUT_SECS))
            .user_agent(config::UA)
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
        let mut req = self.client.get(url);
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
        let resp = self.client.get(url).send().await?;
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

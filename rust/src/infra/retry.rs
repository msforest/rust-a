//! 指数退避重试工具。

/// 带指数退避的异步重试。
/// action 返回 Ok 即成功；返回 Err 则按 2^attempt 秒退避后重试。
pub async fn retry_async<F, Fut, T, E>(
    attempts: u32,
    mut action: F,
) -> Result<T, E>
where
    F: FnMut() -> Fut,
    Fut: std::future::Future<Output = Result<T, E>>,
{
    let mut last_err: Option<E> = None;
    for attempt in 0..attempts {
        match action().await {
            Ok(v) => return Ok(v),
            Err(e) => {
                last_err = Some(e);
                if attempt + 1 < attempts {
                    let backoff = 2u64.pow(attempt);
                    tokio::time::sleep(std::time::Duration::from_secs(backoff)).await;
                }
            }
        }
    }
    Err(last_err.expect("retry_async: attempts must be > 0"))
}

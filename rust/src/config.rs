//! 配置外置：数据源地址、限流间隔、开关等集中管理。
//! 后期「数据源配置」入口启用时，改为运行时从 ConfigStore 读取覆盖这里的值。

pub const UA: &str = "Mozilla/5.0 (Linux; Android 13; Pixel 7) AppleWebKit/537.36 \
    (KHTML, like Gecko) Chrome/120.0.0.0 Mobile Safari/537.36";

/// 财联社 Web 接口要求桌面 UA：移动端 UA 会被 302 重定向到 s.cls.cn/openapp/open.html，
/// 返回 HTML 而非 JSON，导致「催化参考」章节常年显示获取失败。
pub const DESKTOP_UA: &str = "Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7) AppleWebKit/537.36 \
    (KHTML, like Gecko) Chrome/120.0.0.0 Safari/537.36";

/// 东财请求最小间隔（秒），防封；对应 Python EM_MIN_INTERVAL=1.0
pub const EM_MIN_INTERVAL_MS: u64 = 1000;

/// 东财重试次数
pub const EM_RETRY: u32 = 3;

/// 请求超时（秒）
pub const HTTP_TIMEOUT_SECS: u64 = 20;

/// 东财涨停板行情中心 ut 常量
pub const ZTB_UT: &str = "7eea3edcaed734bea9cbfc24409ed989";

/// 腾讯 K 线镜像主机（ifzq 不封 IP）
pub const TENCENT_KLINE_HOSTS: &[&str] = &[
    "https://web.ifzq.gtimg.cn",
    "https://ifzq.gtimg.cn",
];

#[derive(Clone, Debug)]
pub struct DataSourceConfig {
    pub em_base: String,
    pub push2_host: String,
    pub tencent_quote_host: String,
}

impl Default for DataSourceConfig {
    fn default() -> Self {
        Self {
            em_base: "https://datacenter-web.eastmoney.com/api/data/v1/get".into(),
            push2_host: "https://push2.eastmoney.com".into(),
            tencent_quote_host: "https://qt.gtimg.cn".into(),
        }
    }
}

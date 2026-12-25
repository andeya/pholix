//! DoH 配置值；原生解析器与浏览器客户端共用。

use std::net::IpAddr;

/// 一条 DoH 配置：`url` 为 HTTPS 端点，`ips` 为端点域名的 bootstrap 地址。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DohConfig {
    pub url: String,
    pub ips: Vec<IpAddr>,
}

/// DoH 配置校验失败。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DohConfigError {
    /// 端点地址为空。
    EmptyUrl,
    /// bootstrap 项不是合法 IP。
    InvalidIp(String),
}

impl std::fmt::Display for DohConfigError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::EmptyUrl => f.write_str("doh url is empty"),
            Self::InvalidIp(ip) => write!(f, "invalid doh bootstrap ip: {ip}"),
        }
    }
}

impl std::error::Error for DohConfigError {}

impl DohConfig {
    /// 校验并构造；空 `url` 或非 IP 的 bootstrap 项返回错误。
    ///
    /// # Errors
    /// [`DohConfigError::EmptyUrl`]，或 [`DohConfigError::InvalidIp`] 携带原始文本。
    pub fn new(url: &str, ips: &[String]) -> Result<Self, DohConfigError> {
        let url = url.trim();
        if url.is_empty() {
            return Err(DohConfigError::EmptyUrl);
        }
        let mut addresses = Vec::with_capacity(ips.len());
        for ip in ips {
            addresses.push(
                ip.trim()
                    .parse::<IpAddr>()
                    .map_err(|_| DohConfigError::InvalidIp(ip.clone()))?,
            );
        }
        Ok(Self {
            url: url.to_owned(),
            ips: addresses,
        })
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, reason = "测试断言用 unwrap 失败即失败")]

    use super::*;

    #[test]
    fn rejects_an_empty_endpoint_and_non_ip_bootstrap_entries() {
        assert_eq!(
            DohConfig::new("  ", &[]).unwrap_err(),
            DohConfigError::EmptyUrl
        );
        assert_eq!(
            DohConfig::new(
                "https://doh.example/",
                &["1.2.3.4".to_owned(), "not-an-ip".to_owned()]
            )
            .unwrap_err(),
            DohConfigError::InvalidIp("not-an-ip".to_owned()),
            "错误要带回原始文本，调用方才知道是哪一项坏了"
        );
        let config = DohConfig::new(" https://doh.example/ ", &["10.0.0.1".to_owned()]).unwrap();
        assert_eq!(config.url, "https://doh.example/", "地址去首尾空白");
        assert_eq!(config.ips, vec!["10.0.0.1".parse::<IpAddr>().unwrap()]);
    }
}

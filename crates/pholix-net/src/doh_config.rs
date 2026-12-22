//! DoH 配置值；原生解析器与浏览器客户端共用。

use std::net::IpAddr;

/// 一条 DoH 配置：`url` 为 HTTPS 端点，`ips` 为端点域名的 bootstrap 地址。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DohConfig {
    pub url: String,
    pub ips: Vec<IpAddr>,
}

impl DohConfig {
    /// 校验并构造；空 `url` 或非 IP 的 bootstrap 项返回错误。
    ///
    /// # Errors
    /// `url` 为空或 `ips` 含非 IP 文本。
    pub fn new(url: &str, ips: &[String]) -> Result<Self, String> {
        let url = url.trim();
        if url.is_empty() {
            return Err("doh url is empty".to_owned());
        }
        let mut addresses = Vec::with_capacity(ips.len());
        for ip in ips {
            addresses.push(
                ip.trim()
                    .parse::<IpAddr>()
                    .map_err(|_| format!("invalid doh bootstrap ip: {ip}"))?,
            );
        }
        Ok(Self {
            url: url.to_owned(),
            ips: addresses,
        })
    }
}

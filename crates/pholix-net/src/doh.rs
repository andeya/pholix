//! DoH 解析与 `hosts` 覆盖。
//!
//! 先按包含或整串正则匹配 `hosts`，
//! 未命中且有 DoH 时走 DoH 客户端，否则退回系统 DNS。这里把同一顺序做成
//! `reqwest::dns::Resolve` 实现：返回的端口填 0，reqwest 会替换成 URL 的端口。

use std::collections::BTreeMap;
use std::error::Error;
use std::net::{IpAddr, SocketAddr};
use std::time::Duration;

use reqwest::dns::{Addrs, Name, Resolve, Resolving};

type BoxError = Box<dyn Error + Send + Sync>;

pub use crate::doh_config::DohConfig;

/// `hosts` + 可选 DoH 的解析器；无 DoH 的未命中项走系统 DNS。
#[derive(Debug)]
pub struct HostResolver {
    hosts: BTreeMap<String, String>,
    doh: Option<DohConfig>,
    timeout: Duration,
}

impl HostResolver {
    #[must_use]
    pub fn new(hosts: BTreeMap<String, String>, doh: Option<DohConfig>) -> Self {
        Self {
            hosts,
            doh,
            timeout: Duration::from_secs(5),
        }
    }

    /// `hosts` 命中：精确 > 包含 > 整串正则，按此顺序匹配。
    fn mapped(&self, host: &str) -> Option<IpAddr> {
        self.host_value(host).and_then(parse_address)
    }

    /// 别名式映射（`cdn.a.example` → `cdn.example`）：值不是 IP 时按域名再解析。
    fn alias(&self, host: &str) -> Option<String> {
        let value = self.host_value(host)?;
        let host = host_name(value)?;
        (!host.is_empty()).then(|| host.to_owned())
    }

    fn host_value(&self, host: &str) -> Option<&str> {
        if let Some(value) = self.hosts.get(host) {
            return Some(value.as_str());
        }
        for (pattern, value) in &self.hosts {
            if pattern.is_empty() {
                continue;
            }
            if crate::pattern::host_matches(host, pattern) {
                return Some(value.as_str());
            }
        }
        None
    }

    fn doh_client(&self, doh: &DohConfig) -> Result<reqwest::Client, BoxError> {
        let endpoint: reqwest::Url = doh.url.parse()?;
        let host = endpoint
            .host_str()
            .ok_or_else(|| format!("doh url has no host: {}", doh.url))?;
        let port = endpoint.port_or_known_default().unwrap_or(443);
        let mut builder = reqwest::Client::builder().timeout(self.timeout);
        for ip in &doh.ips {
            builder = builder.resolve(host, SocketAddr::new(*ip, port));
        }
        Ok(builder.build()?)
    }
}

fn parse_address(value: &str) -> Option<IpAddr> {
    let value = value.trim();
    value
        .parse::<IpAddr>()
        .ok()
        .or_else(|| value.parse::<SocketAddr>().ok().map(|address| address.ip()))
}

/// `hosts` 的值允许是域名（TVBox 生态用它把缓存域名换到 CDN 别名）。
pub(crate) fn host_name(value: &str) -> Option<&str> {
    let value = value.trim();
    if value.parse::<IpAddr>().is_ok() || value.parse::<SocketAddr>().is_ok() {
        return None;
    }
    let host = match value.rsplit_once(':') {
        Some((host, port)) if !host.is_empty() && port.chars().all(|ch| ch.is_ascii_digit()) => {
            host
        }
        _ => value,
    };
    (!host.is_empty()
        && host
            .chars()
            .all(|ch| ch.is_ascii_alphanumeric() || matches!(ch, '.' | '-' | '_')))
    .then_some(host)
}

impl Resolve for HostResolver {
    fn resolve(&self, name: Name) -> Resolving {
        let host = name.as_str().to_owned();
        if let Some(ip) = self.mapped(&host) {
            let address = SocketAddr::new(ip, 0);
            return Box::pin(async move { Ok(Box::new(std::iter::once(address)) as Addrs) });
        }
        if let Some(alias) = self.alias(&host) {
            return Box::pin(async move {
                let resolved = tokio::net::lookup_host((alias.as_str(), 0)).await?;
                let addresses: Vec<SocketAddr> = resolved.collect();
                Ok(Box::new(addresses.into_iter()) as Addrs)
            });
        }
        if let Some(doh) = self.doh.clone() {
            let client = self.doh_client(&doh);
            return Box::pin(async move {
                let client = client?;
                let ips = doh_lookup(&client, &doh.url, &host).await?;
                Ok(Box::new(ips.into_iter().map(|ip| SocketAddr::new(ip, 0))) as Addrs)
            });
        }
        Box::pin(async move {
            let resolved = tokio::net::lookup_host((host.as_str(), 0)).await?;
            let addresses: Vec<SocketAddr> = resolved.collect();
            Ok(Box::new(addresses.into_iter()) as Addrs)
        })
    }
}

async fn doh_lookup(
    client: &reqwest::Client,
    endpoint: &str,
    host: &str,
) -> Result<Vec<IpAddr>, BoxError> {
    let mut addresses = doh_query(client, endpoint, host, 1).await?;
    if addresses.is_empty() {
        addresses = doh_query(client, endpoint, host, 28).await?;
    }
    if addresses.is_empty() {
        return Err(format!("doh returned no address for {host}").into());
    }
    Ok(addresses)
}

async fn doh_query(
    client: &reqwest::Client,
    endpoint: &str,
    host: &str,
    record: u16,
) -> Result<Vec<IpAddr>, BoxError> {
    let query = encode_query(host, record)?;
    let separator = if endpoint.contains('?') { '&' } else { '?' };
    let url = format!("{endpoint}{separator}dns={}", base64url(&query));
    let response = client
        .get(url)
        .header(reqwest::header::ACCEPT, "application/dns-message")
        .send()
        .await?;
    if !response.status().is_success() {
        return Err(format!("doh status {}", response.status()).into());
    }
    let body = response.bytes().await?;
    parse_response(&body)
}

/// DNS 报文（RFC 8484）：单问题、递归请求、ID 固定 0。
pub(crate) fn encode_query(host: &str, record: u16) -> Result<Vec<u8>, BoxError> {
    let host = host.trim_end_matches('.');
    if host.is_empty() || host.len() > 253 {
        return Err("invalid dns name".into());
    }
    let mut message = Vec::with_capacity(host.len() + 18);
    message.extend_from_slice(&[0, 0, 1, 0, 0, 1, 0, 0, 0, 0, 0, 0]);
    for label in host.split('.') {
        if label.is_empty() || label.len() > 63 {
            return Err("invalid dns label".into());
        }
        message.push(u8::try_from(label.len())?);
        message.extend_from_slice(label.as_bytes());
    }
    message.push(0);
    message.extend_from_slice(&record.to_be_bytes());
    message.extend_from_slice(&1_u16.to_be_bytes());
    Ok(message)
}

/// 解析 A/AAAA 记录；忽略其它类型与压缩名字。
pub(crate) fn parse_response(message: &[u8]) -> Result<Vec<IpAddr>, BoxError> {
    if message.len() < 12 {
        return Err("doh response is too short".into());
    }
    let flags = u16::from_be_bytes([message[2], message[3]]);
    if flags & 0x0200 != 0 {
        return Err("doh response is truncated".into());
    }
    let rcode = flags & 0x000f;
    if rcode != 0 {
        return Err(format!("doh rcode {rcode}").into());
    }
    let questions = u16::from_be_bytes([message[4], message[5]]);
    let answers = u16::from_be_bytes([message[6], message[7]]);
    let mut offset = 12;
    for _ in 0..questions {
        offset = skip_name(message, offset)?;
        offset = offset
            .checked_add(4)
            .filter(|offset| *offset <= message.len())
            .ok_or("truncated doh question")?;
    }
    let mut addresses = Vec::new();
    for _ in 0..answers {
        offset = skip_name(message, offset)?;
        if offset + 10 > message.len() {
            return Err("truncated doh answer".into());
        }
        let record = u16::from_be_bytes([message[offset], message[offset + 1]]);
        let class = u16::from_be_bytes([message[offset + 2], message[offset + 3]]);
        let length = usize::from(u16::from_be_bytes([
            message[offset + 8],
            message[offset + 9],
        ]));
        offset += 10;
        let end = offset
            .checked_add(length)
            .filter(|end| *end <= message.len())
            .ok_or("truncated doh rdata")?;
        if class == 1 {
            match (record, length) {
                (1, 4) => addresses.push(IpAddr::from([
                    message[offset],
                    message[offset + 1],
                    message[offset + 2],
                    message[offset + 3],
                ])),
                (28, 16) => {
                    let mut octets = [0_u8; 16];
                    octets.copy_from_slice(&message[offset..end]);
                    addresses.push(IpAddr::from(octets));
                }
                _ => {}
            }
        }
        offset = end;
    }
    Ok(addresses)
}

fn skip_name(message: &[u8], mut offset: usize) -> Result<usize, BoxError> {
    loop {
        let length = *message.get(offset).ok_or("truncated doh name")?;
        if length == 0 {
            return Ok(offset + 1);
        }
        if length & 0xc0 == 0xc0 {
            if offset + 2 > message.len() {
                return Err("truncated doh pointer".into());
            }
            return Ok(offset + 2);
        }
        offset = offset
            .checked_add(1 + usize::from(length))
            .filter(|offset| *offset <= message.len())
            .ok_or("truncated doh label")?;
    }
}

fn base64url(bytes: &[u8]) -> String {
    const ALPHABET: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789-_";
    let mut text = String::with_capacity(bytes.len().div_ceil(3) * 4);
    for chunk in bytes.chunks(3) {
        let first = chunk[0];
        let second = chunk.get(1).copied().unwrap_or(0);
        let third = chunk.get(2).copied().unwrap_or(0);
        text.push(char::from(ALPHABET[usize::from(first >> 2)]));
        text.push(char::from(
            ALPHABET[usize::from(((first & 0x03) << 4) | (second >> 4))],
        ));
        if chunk.len() > 1 {
            text.push(char::from(
                ALPHABET[usize::from(((second & 0x0f) << 2) | (third >> 6))],
            ));
        }
        if chunk.len() > 2 {
            text.push(char::from(ALPHABET[usize::from(third & 0x3f)]));
        }
    }
    text
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, reason = "测试断言用 unwrap 失败即失败")]

    use super::*;

    #[test]
    fn encodes_a_single_question() {
        let query = encode_query("a.example", 1).unwrap();
        assert_eq!(&query[..2], &[0, 0]);
        assert_eq!(&query[2..4], &[1, 0]);
        assert_eq!(&query[4..6], &[0, 1]);
        assert_eq!(&query[12..14], &[1, b'a']);
        assert_eq!(&query[14..15], &[7]);
        assert_eq!(&query[15..22], b"example");
        assert_eq!(&query[22..23], &[0]);
        assert_eq!(&query[23..25], &[0, 1]);
        assert_eq!(&query[25..27], &[0, 1]);
        assert!(encode_query("a..b", 1).is_err());
    }

    #[test]
    fn parses_compressed_a_and_aaaa_answers() {
        let mut message = vec![
            0, 0, 0x81, 0x80, 0, 1, 0, 2, 0, 0, 0, 0, // header
            1, b'a', 7, b'e', b'x', b'a', b'm', b'p', b'l', b'e', 0, 0, 1, 0, 1, // question
            0xc0, 0x0c, 0, 1, 0, 1, 0, 0, 0, 60, 0, 4, 127, 0, 0, 1, // A
            0xc0, 0x0c, 0, 28, 0, 1, 0, 0, 0, 60, 0, 16,
        ];
        message.extend_from_slice(&[0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 1]);
        let addresses = parse_response(&message).unwrap();
        assert_eq!(
            addresses,
            vec![
                IpAddr::from([127, 0, 0, 1]),
                IpAddr::from(std::net::Ipv6Addr::LOCALHOST)
            ]
        );
        assert!(parse_response(&[0; 8]).is_err());
    }

    #[test]
    fn base64url_has_no_padding() {
        assert_eq!(base64url(b"hello"), "aGVsbG8");
        assert_eq!(base64url(&[0xff, 0xff]), "__8");
    }

    #[test]
    fn hosts_match_exactly_by_containment_and_regex() {
        let resolver = HostResolver::new(
            BTreeMap::from([
                ("api.example".to_owned(), "10.0.0.1".to_owned()),
                ("cdn".to_owned(), "10.0.0.2:443".to_owned()),
                ("^ads\\d+\\.example$".to_owned(), "10.0.0.3".to_owned()),
            ]),
            None,
        );
        assert_eq!(
            resolver.mapped("api.example"),
            Some(IpAddr::from([10, 0, 0, 1]))
        );
        assert_eq!(
            resolver.mapped("static.cdn.example"),
            Some(IpAddr::from([10, 0, 0, 2]))
        );
        assert_eq!(
            resolver.mapped("ads42.example"),
            Some(IpAddr::from([10, 0, 0, 3]))
        );
        assert_eq!(resolver.mapped("other.example"), None);
    }
}

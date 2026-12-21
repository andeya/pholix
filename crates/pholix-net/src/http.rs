//! 阻塞 HTTP 客户端：连接 10s / 读 20s、可选 Cookie 持久化、静态 hosts。

use std::collections::BTreeMap;
use std::net::SocketAddr;
use std::time::Duration;

use reqwest::blocking::{Client, ClientBuilder, RequestBuilder};
use reqwest::header::{HeaderMap, HeaderName, HeaderValue};
use reqwest::{Method, StatusCode};

use crate::options::RequestOptions;

/// 客户端配置。
#[derive(Debug, Clone)]
pub struct ClientConfig {
    pub connect_timeout: Duration,
    pub read_timeout: Duration,
    pub user_agent: String,
    pub cookie_store: bool,
    /// `host=ip`，对应 TV `hosts`（不参与 DoH）。
    pub hosts: BTreeMap<String, String>,
}

impl Default for ClientConfig {
    fn default() -> Self {
        Self {
            connect_timeout: Duration::from_secs(10),
            read_timeout: Duration::from_secs(20),
            user_agent: String::new(),
            cookie_store: true,
            hosts: BTreeMap::new(),
        }
    }
}

/// 一次请求。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Request {
    pub url: String,
    pub options: RequestOptions,
}

impl Request {
    #[must_use]
    pub fn new(url: impl Into<String>) -> Self {
        Self {
            url: url.into(),
            options: RequestOptions::default(),
        }
    }
}

/// 响应快照；正文保留原始字节，文本按 `Content-Type` 解码。
#[derive(Debug, Clone)]
pub struct HttpResponse {
    pub status: u16,
    pub url: String,
    pub headers: BTreeMap<String, Vec<String>>,
    pub body: Vec<u8>,
}

impl HttpResponse {
    #[must_use]
    pub fn is_success(&self) -> bool {
        StatusCode::from_u16(self.status).is_ok_and(|status| status.is_success())
    }

    #[must_use]
    pub fn header(&self, name: &str) -> Option<&str> {
        self.headers
            .iter()
            .find(|(key, _)| key.eq_ignore_ascii_case(name))
            .and_then(|(_, values)| values.first())
            .map(String::as_str)
    }

    /// 按 `Content-Type` 的 charset 解码，未知标签回退 UTF-8（替换非法字节）。
    #[must_use]
    pub fn text(&self) -> String {
        let charset = self
            .header("content-type")
            .and_then(|value| {
                value.split(';').find_map(|part| {
                    part.trim()
                        .strip_prefix("charset=")
                        .map(|value| value.trim_matches('"'))
                })
            })
            .unwrap_or("UTF-8");
        let encoding =
            encoding_rs::Encoding::for_label(charset.as_bytes()).unwrap_or(encoding_rs::UTF_8);
        let (text, _, _) = encoding.decode(&self.body);
        text.into_owned()
    }
}

/// 网络层错误。
#[derive(Debug)]
pub struct NetError {
    message: String,
    source: Option<reqwest::Error>,
}

impl NetError {
    fn new(message: impl Into<String>) -> Self {
        Self {
            message: message.into(),
            source: None,
        }
    }

    pub(crate) fn from_status(status: u16) -> Self {
        Self::new(format!("HTTP status {status}"))
    }

    fn request(error: reqwest::Error) -> Self {
        Self {
            message: error.to_string(),
            source: Some(error),
        }
    }
}

impl std::fmt::Display for NetError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.message)
    }
}

impl std::error::Error for NetError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        self.source.as_ref().map(|error| error as _)
    }
}

/// 原生 HTTP 客户端；重定向开/关各持一个连接池，语义与 TV `client`/`noRedirect` 对齐。
#[derive(Debug, Clone)]
pub struct HttpClient {
    redirect: Client,
    no_redirect: Client,
}

impl HttpClient {
    /// # Errors
    /// DNS/IP、TLS 或头配置非法时返回错误。
    pub fn new(config: &ClientConfig) -> Result<Self, NetError> {
        let redirect = builder(config, true)?.build().map_err(NetError::request)?;
        let no_redirect = builder(config, false)?.build().map_err(NetError::request)?;
        Ok(Self {
            redirect,
            no_redirect,
        })
    }

    /// 执行请求；`options.redirect` 决定使用哪个连接池。
    ///
    /// # Errors
    /// URL、方法、头或网络失败。
    pub fn execute(&self, request: &Request) -> Result<HttpResponse, NetError> {
        let client = if request.options.redirect {
            &self.redirect
        } else {
            &self.no_redirect
        };
        let method = Method::from_bytes(request.options.method.as_bytes()).map_err(|_| {
            NetError::new(format!("invalid HTTP method: {}", request.options.method))
        })?;
        let builder = client
            .request(method, &request.url)
            .timeout(Duration::from_millis(request.options.timeout_ms))
            .headers(headers(&request.options)?);
        let builder = match &request.options.body {
            Some(body) => builder.body(body.clone()),
            None => builder,
        };
        finish(builder)
    }

    /// GET 文本；非 2xx 仍返回正文，由调用方判断。
    ///
    /// # Errors
    /// URL、方法或网络失败。
    pub fn get_text(&self, url: &str) -> Result<String, NetError> {
        self.execute(&Request::new(url))
            .map(|response| response.text())
    }
}

fn builder(config: &ClientConfig, redirect: bool) -> Result<ClientBuilder, NetError> {
    let mut builder = Client::builder()
        .connect_timeout(config.connect_timeout)
        .timeout(config.read_timeout)
        .cookie_store(config.cookie_store)
        .http2_adaptive_window(true)
        .redirect(if redirect {
            reqwest::redirect::Policy::limited(10)
        } else {
            reqwest::redirect::Policy::none()
        });
    if !config.user_agent.trim().is_empty() {
        builder = builder.user_agent(config.user_agent.trim());
    }
    for (host, target) in &config.hosts {
        let address: SocketAddr = target
            .parse()
            .map_err(|_| NetError::new(format!("invalid host mapping: {host}={target}")))?;
        builder = builder.resolve(host, address);
    }
    Ok(builder)
}

fn headers(options: &RequestOptions) -> Result<HeaderMap, NetError> {
    let mut headers = HeaderMap::new();
    for (name, value) in &options.headers {
        let name = HeaderName::from_bytes(name.as_bytes())
            .map_err(|_| NetError::new(format!("invalid header name: {name}")))?;
        let value = HeaderValue::from_str(value)
            .map_err(|_| NetError::new(format!("invalid header value for {name}")))?;
        headers.insert(name, value);
    }
    Ok(headers)
}

fn finish(builder: RequestBuilder) -> Result<HttpResponse, NetError> {
    let response = builder.send().map_err(NetError::request)?;
    let status = response.status().as_u16();
    let url = response.url().to_string();
    let mut headers: BTreeMap<String, Vec<String>> = BTreeMap::new();
    for (name, value) in response.headers() {
        headers
            .entry(name.as_str().to_owned())
            .or_default()
            .push(value.to_str().unwrap_or_default().to_owned());
    }
    let body = response.bytes().map_err(NetError::request)?.to_vec();
    Ok(HttpResponse {
        status,
        url,
        headers,
        body,
    })
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, reason = "测试断言用 unwrap 失败即失败")]

    use super::*;

    #[test]
    fn rejects_invalid_host_mapping() {
        let config = ClientConfig {
            hosts: BTreeMap::from([("a.example".to_owned(), "not-an-ip".to_owned())]),
            ..ClientConfig::default()
        };
        assert!(HttpClient::new(&config).is_err());
    }

    #[test]
    fn rejects_invalid_method_and_url() {
        let client = HttpClient::new(&ClientConfig::default()).unwrap();
        let mut request = Request::new("http://127.0.0.1:1/");
        request.options.method = "GE T".to_owned();
        assert!(client.execute(&request).is_err());

        let mut request = Request::new("not a url");
        request.options.timeout_ms = 1;
        assert!(client.execute(&request).is_err());
    }

    #[test]
    fn text_decodes_declared_charset() {
        let response = HttpResponse {
            status: 200,
            url: String::new(),
            headers: BTreeMap::from([(
                "content-type".to_owned(),
                vec!["text/plain; charset=GBK".to_owned()],
            )]),
            body: vec![0xd6, 0xd0, 0xce, 0xc4],
        };
        assert_eq!(response.text(), "中文");
        assert!(response.is_success());
    }
}

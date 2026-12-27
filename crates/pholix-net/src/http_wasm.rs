//! 浏览器 HTTP 客户端：同步 `XMLHttpRequest`，与原生 `http` 模块同签名。
//!
//! Web 宿主没有线程（项目按单线程 wasm 构建），`catalog` 的调用点都是同步的；
//! 这里用同步 XHR 保持同一套协议解析。跨域请求仍受浏览器 CORS 约束，
//! 代理、DoH、`hosts` 与自定义 Cookie 罐由浏览器网络栈接管。

use std::collections::BTreeMap;
use std::time::Duration;

use wasm_bindgen::JsCast as _;
use wasm_bindgen::JsValue;
use web_sys::{XmlHttpRequest, XmlHttpRequestResponseType};

use crate::doh_config::DohConfig;
use crate::options::RequestOptions;

/// 客户端配置；浏览器只使用请求头，其余字段保留给同一份配置代码。
#[derive(Debug, Clone, Default)]
pub struct ClientConfig {
    pub connect_timeout: Duration,
    pub read_timeout: Duration,
    pub user_agent: String,
    pub cookie_store: bool,
    /// 浏览器无法改写 DNS；保留字段以兼容 `catvod` 配置解析。
    pub hosts: BTreeMap<String, String>,
    pub doh: Option<DohConfig>,
    pub proxies: Vec<ProxyRule>,
    pub headers: Vec<HeaderRule>,
}

/// 命中 `host` 的请求追加（覆盖）这些头。
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct HeaderRule {
    /// 空串表示所有 host 都命中。
    pub host: String,
    pub headers: BTreeMap<String, String>,
}

/// 浏览器不支持自定义代理，保留类型供配置代码使用。
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ProxyRule {
    pub hosts: Vec<String>,
    pub urls: Vec<String>,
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
        (200..300).contains(&self.status)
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
}

impl NetError {
    pub(crate) fn new(message: impl Into<String>) -> Self {
        Self {
            message: message.into(),
        }
    }
}

impl std::fmt::Display for NetError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.message)
    }
}

impl std::error::Error for NetError {}

/// 浏览器无法逐块读取响应；`open_stream` 恒失败，保留类型供签名兼容。
#[derive(Debug)]
pub struct HttpStream {
    pub status: u16,
    pub url: String,
    pub headers: BTreeMap<String, Vec<String>>,
}

impl HttpStream {
    /// # Errors
    /// 浏览器不支持流式读取。
    pub fn read(&mut self, _buffer: &mut [u8]) -> Result<usize, NetError> {
        Err(NetError::new("browser HTTP streaming is not supported"))
    }
}

/// 浏览器 HTTP 客户端；Cookie 与重定向由浏览器按 URL 策略处理。
#[derive(Debug, Clone)]
pub struct HttpClient {
    headers: Vec<HeaderRule>,
}

/// 与原生端同签名：浏览器没有共享 Cookie 罐可写。
pub fn add_shared_cookie(_url: &str, _cookie: &str) -> bool {
    false
}

/// 与原生端同签名：浏览器读不到脚本注入的 Cookie。
#[must_use]
pub fn shared_cookies(_url: &str) -> String {
    String::new()
}

impl HttpClient {
    /// 浏览器没有可预先校验的 DNS/代理配置，因此不会失败。
    ///
    /// # Errors
    /// 当前实现不会返回错误。
    pub fn new(config: &ClientConfig) -> Result<Self, NetError> {
        Ok(Self {
            headers: config.headers.clone(),
        })
    }

    /// 浏览器不允许脚本读取任意站点的 Cookie 罐。
    #[must_use]
    pub fn cookies(&self, _url: &str) -> String {
        String::new()
    }

    /// 浏览器不允许脚本注入跨站 Cookie。
    pub fn add_cookie(&self, _url: &str, _cookie: &str) -> bool {
        false
    }

    /// 与原生端同签名：浏览器没有可写的共享 Cookie 罐。
    ///
    /// # Errors
    /// 当前实现不会返回错误。
    pub fn new_isolated(config: &ClientConfig) -> Result<Self, NetError> {
        Self::new(config)
    }

    /// 执行请求并读完全部正文。
    ///
    /// # Errors
    /// URL、头、同步 XHR 或浏览器安全策略失败。
    pub fn execute(&self, request: &Request) -> Result<HttpResponse, NetError> {
        let xhr = XmlHttpRequest::new().map_err(|error| NetError::new(js_message(&error)))?;
        xhr.open_with_async(&request.options.method, &request.url, false)
            .map_err(|error| NetError::new(js_message(&error)))?;
        xhr.set_with_credentials(true);
        xhr.set_response_type(XmlHttpRequestResponseType::Arraybuffer);
        for (name, value) in self.headers(request) {
            xhr.set_request_header(&name, &value)
                .map_err(|error| NetError::new(js_message(&error)))?;
        }
        match request.options.body.as_deref() {
            Some(body) => xhr
                .send_with_opt_str(Some(body))
                .map_err(|error| NetError::new(js_message(&error)))?,
            None => xhr
                .send()
                .map_err(|error| NetError::new(js_message(&error)))?,
        }
        // `status()` 在两个分支都给出 u16；读失败按 0 处理（与 `is_success()` 判假一致）。
        let status = xhr.status().unwrap_or_default();
        let url = Some(xhr.response_url())
            .filter(|url| !url.is_empty())
            .unwrap_or_else(|| request.url.clone());
        let body = xhr
            .response()
            .ok()
            .and_then(|response| response.dyn_into::<js_sys::ArrayBuffer>().ok())
            .map(|buffer| js_sys::Uint8Array::new(&buffer).to_vec())
            .unwrap_or_default();
        let mut headers: BTreeMap<String, Vec<String>> = BTreeMap::new();
        if let Ok(all) = xhr.get_all_response_headers() {
            for line in all.split(['\r', '\n']) {
                let Some((name, value)) = line.split_once(':') else {
                    continue;
                };
                headers
                    .entry(name.trim().to_ascii_lowercase())
                    .or_default()
                    .push(value.trim().to_owned());
            }
        }
        Ok(HttpResponse {
            status,
            url,
            headers,
            body,
        })
    }

    /// 浏览器不支持流式响应。
    ///
    /// # Errors
    /// 恒返回错误。
    pub fn open_stream(&self, _request: &Request) -> Result<HttpStream, NetError> {
        Err(NetError::new("browser HTTP streaming is not supported"))
    }

    /// GET 文本；非 2xx 仍返回正文，由调用方判断。
    ///
    /// # Errors
    /// URL 或同步 XHR 失败。
    pub fn get_text(&self, url: &str) -> Result<String, NetError> {
        self.execute(&Request::new(url))
            .map(|response| response.text())
    }

    /// 站点头 + 命中配置头；配置头后写覆盖同名值。
    fn headers(&self, request: &Request) -> BTreeMap<String, String> {
        let mut headers = request.options.headers.clone();
        let host = url::Url::parse(&request.url)
            .ok()
            .and_then(|url| url.host_str().map(str::to_owned));
        if let Some(host) = host {
            for rule in &self.headers {
                if host_matches(&host, &rule.host) {
                    headers.extend(rule.headers.clone());
                }
            }
        }
        headers
    }
}

/// 浏览器子集：包含或 `*` 通配；空模式命中所有 host。
fn host_matches(host: &str, pattern: &str) -> bool {
    let pattern = pattern.trim();
    if pattern.is_empty() || host.contains(pattern) {
        return true;
    }
    if !pattern.contains('*') {
        return false;
    }
    let mut remainder = host;
    for (index, part) in pattern
        .split('*')
        .filter(|part| !part.is_empty())
        .enumerate()
    {
        let Some(found) = remainder.find(part) else {
            return false;
        };
        if index == 0 && !pattern.starts_with('*') && found != 0 {
            return false;
        }
        remainder = &remainder[found + part.len()..];
    }
    pattern.ends_with('*') || remainder.is_empty()
}

fn js_message(value: &JsValue) -> String {
    value
        .as_string()
        .or_else(|| {
            js_sys::Reflect::get(value, &JsValue::from_str("message"))
                .ok()?
                .as_string()
        })
        .unwrap_or_else(|| "browser request failed".to_owned())
}

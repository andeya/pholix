//! 阻塞 HTTP 客户端：连接 10s / 读 20s、可选 Cookie 持久化、静态 hosts。

use std::collections::BTreeMap;
use std::net::SocketAddr;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, OnceLock};
use std::time::Duration;

use reqwest::blocking::{Client, ClientBuilder, RequestBuilder};
use reqwest::cookie::CookieStore as _;
use reqwest::header::{HeaderMap, HeaderName, HeaderValue};
use reqwest::{Method, StatusCode};

use crate::doh::{DohConfig, HostResolver};
use crate::options::RequestOptions;
use crate::pattern::host_matches;

/// 客户端配置。
#[derive(Debug, Clone)]
pub struct ClientConfig {
    pub connect_timeout: Duration,
    pub read_timeout: Duration,
    pub user_agent: String,
    pub cookie_store: bool,
    /// `host=ip`，对应 `hosts`；支持包含/正则匹配。
    pub hosts: BTreeMap<String, String>,
    /// 可选 DoH；`hosts` 未命中时使用。
    pub doh: Option<DohConfig>,
    /// 配置级代理规则；按 host 匹配后轮流使用其中的代理地址。
    pub proxies: Vec<ProxyRule>,
    /// 配置级请求头；host 命中后覆盖同名站点头。
    pub headers: Vec<HeaderRule>,
}

/// 命中 `host` 的请求追加（覆盖）这些头。
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct HeaderRule {
    /// 空串表示所有 host 都命中。
    pub host: String,
    pub headers: BTreeMap<String, String>,
}

/// 命中 `hosts` 的请求走 `urls`（`http`/`https`/`socks`）。
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ProxyRule {
    pub hosts: Vec<String>,
    pub urls: Vec<String>,
}

impl Default for ClientConfig {
    fn default() -> Self {
        Self {
            connect_timeout: Duration::from_secs(10),
            read_timeout: Duration::from_secs(20),
            user_agent: String::new(),
            cookie_store: true,
            hosts: BTreeMap::new(),
            doh: None,
            proxies: Vec::new(),
            headers: Vec::new(),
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
    pub(crate) fn new(message: impl Into<String>) -> Self {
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

/// 流式响应：头已到、正文未读；每次 `read` 阻塞等待网络块。
pub struct HttpStream {
    pub status: u16,
    pub url: String,
    pub headers: BTreeMap<String, Vec<String>>,
    response: reqwest::blocking::Response,
}

impl HttpStream {
    fn new(response: reqwest::blocking::Response) -> Self {
        let status = response.status().as_u16();
        let url = response.url().to_string();
        let mut headers: BTreeMap<String, Vec<String>> = BTreeMap::new();
        for (name, value) in response.headers() {
            headers
                .entry(name.as_str().to_owned())
                .or_default()
                .push(value.to_str().unwrap_or_default().to_owned());
        }
        Self {
            status,
            url,
            headers,
            response,
        }
    }

    /// # Errors
    /// 连接中断或读超时。
    pub fn read(&mut self, buffer: &mut [u8]) -> Result<usize, NetError> {
        use std::io::Read as _;
        self.response
            .read(buffer)
            .map_err(|error| NetError::new(error.to_string()))
    }
}

impl std::fmt::Debug for HttpStream {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("HttpStream")
            .field("status", &self.status)
            .field("url", &self.url)
            .finish_non_exhaustive()
    }
}

/// 原生 HTTP 客户端；重定向开/关各持一个连接池，语义与 `client`/`noRedirect` 对齐。
#[derive(Debug, Clone)]
pub struct HttpClient {
    redirect: Client,
    no_redirect: Client,
    jar: Option<Arc<reqwest::cookie::Jar>>,
    proxies: Vec<ProxyRoute>,
    headers: Vec<HeaderRule>,
}

/// 一条代理规则的落地客户端；多个 `urls` 轮询使用。
#[derive(Debug, Clone)]
struct ProxyRoute {
    hosts: Vec<String>,
    clients: Vec<ProxyClients>,
    cursor: Arc<AtomicUsize>,
}

#[derive(Debug, Clone)]
struct ProxyClients {
    redirect: Client,
    no_redirect: Client,
}

/// 进程级共享 Cookie 罐：WebView 登录后写进来，catalog / JS / Python / Jar 插件默认共用，
/// 这样登录一次，后续插件请求和 `getCookie` 都能带上登录态。
fn shared_cookie_jar() -> &'static Arc<reqwest::cookie::Jar> {
    static JAR: OnceLock<Arc<reqwest::cookie::Jar>> = OnceLock::new();
    JAR.get_or_init(|| Arc::new(reqwest::cookie::Jar::default()))
}

/// 把一条 `name=value; ...` Cookie 写进共享罐（`url` 决定作用域）。
pub fn add_shared_cookie(url: &str, cookie: &str) -> bool {
    let Ok(url) = reqwest::Url::parse(url) else {
        return false;
    };
    let cookie = cookie.trim();
    if cookie.is_empty() {
        return false;
    }
    shared_cookie_jar().add_cookie_str(cookie, &url);
    true
}

/// 读取某个 URL 在共享罐里的 Cookie 请求头值（没有则为空串）。
#[must_use]
pub fn shared_cookies(url: &str) -> String {
    let Ok(url) = reqwest::Url::parse(url) else {
        return String::new();
    };
    shared_cookie_jar()
        .cookies(&url)
        .and_then(|value| value.to_str().ok().map(str::to_owned))
        .unwrap_or_default()
}

impl HttpClient {
    /// 普通客户端：默认共享进程级 Cookie 罐（登录态跨插件生效）。
    ///
    /// # Errors
    /// DNS/IP、TLS 或头配置非法时返回错误。
    pub fn new(config: &ClientConfig) -> Result<Self, NetError> {
        Self::with_jar(config, shared_cookie_jar().clone())
    }

    /// 独立 Cookie 罐的客户端：插件 `session()` 等需要隔离登录态的会话使用。
    ///
    /// # Errors
    /// DNS/IP、TLS 或头配置非法时返回错误。
    pub fn new_isolated(config: &ClientConfig) -> Result<Self, NetError> {
        Self::with_jar(config, Arc::new(reqwest::cookie::Jar::default()))
    }

    fn with_jar(
        config: &ClientConfig,
        shared: Arc<reqwest::cookie::Jar>,
    ) -> Result<Self, NetError> {
        validate_hosts(config)?;
        let jar = config.cookie_store.then_some(shared);
        let redirect = builder(config, true, jar.clone(), None)?
            .build()
            .map_err(NetError::request)?;
        let no_redirect = builder(config, false, jar.clone(), None)?
            .build()
            .map_err(NetError::request)?;
        let mut proxies = Vec::new();
        for rule in &config.proxies {
            let clients = proxy_clients(config, rule, jar.clone())?;
            if clients.is_empty() {
                continue;
            }
            proxies.push(ProxyRoute {
                hosts: rule.hosts.clone(),
                clients,
                cursor: Arc::new(AtomicUsize::new(0)),
            });
        }
        // CatVod 把含通配符的规则排在后面，让精确 host 先命中。
        proxies.sort_by_key(|route| route.hosts.iter().any(|host| host.contains('*')));
        Ok(Self {
            redirect,
            no_redirect,
            jar,
            proxies,
            headers: config.headers.clone(),
        })
    }

    /// 该 URL 命中的代理客户端；本地回环与未命中规则直接走直连。
    fn clients(&self, url: &str) -> (&Client, &Client) {
        let Some(route) = self.route(url) else {
            return (&self.redirect, &self.no_redirect);
        };
        let index = route.cursor.fetch_add(1, Ordering::Relaxed) % route.clients.len();
        let clients = &route.clients[index];
        (&clients.redirect, &clients.no_redirect)
    }

    fn route(&self, url: &str) -> Option<&ProxyRoute> {
        let url = reqwest::Url::parse(url).ok()?;
        let host = url.host_str()?;
        if host == "127.0.0.1" || host == "localhost" {
            return None;
        }
        self.proxies.iter().find(|route| {
            route
                .hosts
                .iter()
                .any(|pattern| host_matches(host, pattern))
        })
    }

    /// 站点头 + 命中的配置头；后写入的配置头覆盖同名值。
    fn headers(&self, request: &Request) -> Result<HeaderMap, NetError> {
        let mut headers = HeaderMap::new();
        insert_headers(&mut headers, &request.options.headers)?;
        let Some(host) = reqwest::Url::parse(&request.url)
            .ok()
            .and_then(|url| url.host_str().map(str::to_owned))
        else {
            return Ok(headers);
        };
        for rule in &self.headers {
            if host_matches(&host, &rule.host) {
                insert_headers(&mut headers, &rule.headers)?;
            }
        }
        Ok(headers)
    }

    /// 返回该 URL 会携带的 `Cookie` 头；无 Cookie 或 URL 非法时为空串。
    #[must_use]
    pub fn cookies(&self, url: &str) -> String {
        let Some(jar) = &self.jar else {
            return String::new();
        };
        let Ok(url) = reqwest::Url::parse(url) else {
            return String::new();
        };
        jar.cookies(&url)
            .and_then(|value| value.to_str().ok().map(str::to_owned))
            .unwrap_or_default()
    }

    /// 注入一条 `Set-Cookie` 形式的 Cookie；URL 非法时返回 `false`。
    pub fn add_cookie(&self, url: &str, cookie: &str) -> bool {
        let Some(jar) = &self.jar else {
            return false;
        };
        let Ok(url) = reqwest::Url::parse(url) else {
            return false;
        };
        let cookie = cookie.trim();
        if cookie.is_empty() {
            return false;
        }
        jar.add_cookie_str(cookie, &url);
        true
    }

    /// 执行请求；`options.redirect` 决定使用哪个连接池。
    ///
    /// # Errors
    /// URL、方法、头或网络失败。
    pub fn execute(&self, request: &Request) -> Result<HttpResponse, NetError> {
        finish(self.builder(request)?)
    }

    /// 执行带二进制正文的请求（protobuf 等）。
    ///
    /// # Errors
    /// URL、方法、头或网络失败。
    pub fn execute_bytes(&self, request: &Request, body: &[u8]) -> Result<HttpResponse, NetError> {
        finish(self.builder(request)?.body(body.to_vec()))
    }

    /// 发起请求但不读取正文；调用方按块读取（插件 `stream`/`openStream`）。
    ///
    /// # Errors
    /// URL、方法、头或网络失败。
    pub fn open_stream(&self, request: &Request) -> Result<HttpStream, NetError> {
        let response = self.builder(request)?.send().map_err(NetError::request)?;
        Ok(HttpStream::new(response))
    }

    fn builder(&self, request: &Request) -> Result<RequestBuilder, NetError> {
        let (redirect, no_redirect) = self.clients(&request.url);
        let client = if request.options.redirect {
            redirect
        } else {
            no_redirect
        };
        let method = Method::from_bytes(request.options.method.as_bytes()).map_err(|_| {
            NetError::new(format!("invalid HTTP method: {}", request.options.method))
        })?;
        let builder = client
            .request(method, &request.url)
            .timeout(Duration::from_millis(request.options.timeout_ms))
            .headers(self.headers(request)?);
        Ok(match &request.options.body {
            Some(body) => builder.body(body.clone()),
            None => builder,
        })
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

/// 一条规则的全部代理客户端；非法地址与未知 scheme 按 CatVod 语义跳过。
fn proxy_clients(
    config: &ClientConfig,
    rule: &ProxyRule,
    jar: Option<Arc<reqwest::cookie::Jar>>,
) -> Result<Vec<ProxyClients>, NetError> {
    let mut clients = Vec::new();
    for url in &rule.urls {
        let url = url.trim();
        if url.is_empty() {
            continue;
        }
        // 用 `socks://` 表示 SOCKS 代理，reqwest 要求具体的 SOCKS 版本。
        let normalized = url
            .strip_prefix("socks://")
            .map_or_else(|| url.to_owned(), |rest| format!("socks5h://{rest}"));
        if !["http://", "https://", "socks5://", "socks5h://"]
            .iter()
            .any(|scheme| normalized.starts_with(scheme))
        {
            continue;
        }
        let proxy = reqwest::Proxy::all(&normalized);
        let Ok(proxy) = proxy else {
            continue;
        };
        clients.push(ProxyClients {
            redirect: builder(config, true, jar.clone(), Some(proxy.clone()))?
                .build()
                .map_err(NetError::request)?,
            no_redirect: builder(config, false, jar.clone(), Some(proxy))?
                .build()
                .map_err(NetError::request)?,
        });
    }
    Ok(clients)
}

fn builder(
    config: &ClientConfig,
    redirect: bool,
    jar: Option<Arc<reqwest::cookie::Jar>>,
    proxy: Option<reqwest::Proxy>,
) -> Result<ClientBuilder, NetError> {
    let mut builder = Client::builder()
        .connect_timeout(config.connect_timeout)
        .timeout(config.read_timeout)
        .cookie_store(false)
        .http2_adaptive_window(true)
        .redirect(if redirect {
            reqwest::redirect::Policy::limited(10)
        } else {
            reqwest::redirect::Policy::none()
        });
    if let Some(jar) = jar {
        builder = builder.cookie_provider(jar);
    }
    if let Some(proxy) = proxy {
        builder = builder.proxy(proxy);
    }
    let user_agent = if config.user_agent.trim().is_empty() {
        crate::user_agent()
    } else {
        config.user_agent.trim().to_owned()
    };
    builder = builder.user_agent(user_agent);
    if !config.hosts.is_empty() || config.doh.is_some() {
        builder = builder.dns_resolver(std::sync::Arc::new(HostResolver::new(
            config.hosts.clone(),
            config.doh.clone(),
        )));
    }
    Ok(builder)
}

fn validate_hosts(config: &ClientConfig) -> Result<(), NetError> {
    for (host, target) in &config.hosts {
        let target = target.trim();
        // 值可以是 IP/`ip:port`，也可以是域名别名（TVBox 用它把缓存域名换到 CDN）。
        if target.parse::<std::net::IpAddr>().is_err()
            && target.parse::<SocketAddr>().is_err()
            && crate::doh::host_name(target).is_none()
        {
            return Err(NetError::new(format!(
                "invalid host mapping: {host}={target}"
            )));
        }
    }
    Ok(())
}

fn insert_headers(
    headers: &mut HeaderMap,
    values: &BTreeMap<String, String>,
) -> Result<(), NetError> {
    for (name, value) in values {
        let name = HeaderName::from_bytes(name.as_bytes())
            .map_err(|_| NetError::new(format!("invalid header name: {name}")))?;
        let value = HeaderValue::from_str(value)
            .map_err(|_| NetError::new(format!("invalid header value for {name}")))?;
        headers.insert(name, value);
    }
    Ok(())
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
    fn cookie_jar_round_trips_and_is_shared_by_clones() {
        let client = HttpClient::new(&ClientConfig::default()).unwrap();
        assert!(client.add_cookie("https://a.example/", "sid=1; Path=/"));
        assert_eq!(client.cookies("https://a.example/x"), "sid=1");
        assert_eq!(client.cookies("https://b.example/x"), "");
        assert!(!client.add_cookie("not a url", "sid=1"));
        assert!(!client.add_cookie("https://a.example/", " "));
        let clone = client.clone();
        assert_eq!(clone.cookies("https://a.example/"), "sid=1");
    }

    #[test]
    fn default_clients_share_the_cookie_jar_but_isolated_clients_do_not() {
        let url = "https://shared.example/";
        assert!(add_shared_cookie(url, "sid=shared; Path=/"));
        let a = HttpClient::new(&ClientConfig::default()).unwrap();
        let b = HttpClient::new(&ClientConfig::default()).unwrap();
        assert_eq!(a.cookies(url), "sid=shared");
        assert_eq!(b.cookies(url), "sid=shared");
        assert_eq!(shared_cookies(url), "sid=shared");
        let isolated = HttpClient::new_isolated(&ClientConfig::default()).unwrap();
        assert_eq!(isolated.cookies(url), "");
        assert!(!add_shared_cookie("not a url", "sid=1"));
        assert!(!add_shared_cookie(url, "  "));
    }

    #[test]
    fn proxy_rules_match_hosts_and_skip_local_addresses() {
        let config = ClientConfig {
            proxies: vec![
                ProxyRule {
                    hosts: vec!["a.test".to_owned()],
                    urls: vec!["http://127.0.0.1:9".to_owned()],
                },
                ProxyRule {
                    hosts: vec!["exact.test".to_owned()],
                    urls: vec!["socks://127.0.0.1:9".to_owned(), "bad url".to_owned()],
                },
            ],
            ..ClientConfig::default()
        };
        let client = HttpClient::new(&config).unwrap();
        assert_eq!(client.proxies.len(), 2);
        assert!(client.route("http://a.test/x").is_some());
        assert!(client.route("http://exact.test/x").is_some());
        assert!(client.route("http://127.0.0.1:9/x").is_none());
        assert!(client.route("http://elsewhere.test/x").is_none());
        let clients = client.clients("http://exact.test/x");
        assert!(!std::ptr::eq(clients.0, &client.redirect));
        assert!(proxy_clients(
            &config,
            &ProxyRule {
                hosts: vec!["x.test".to_owned()],
                urls: vec!["ftp://127.0.0.1:9".to_owned()],
            },
            None
        )
        .unwrap()
        .is_empty());
    }

    #[test]
    fn routes_matching_hosts_through_the_http_proxy() {
        use std::io::{Read, Write};

        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let address = listener.local_addr().unwrap();
        let seen = std::thread::spawn(move || {
            let (mut socket, _) = listener.accept().unwrap();
            let mut buffer = [0_u8; 2048];
            let read = socket.read(&mut buffer).unwrap();
            let request = String::from_utf8_lossy(&buffer[..read]).to_string();
            let body = b"proxied";
            let head = format!(
                "HTTP/1.1 200 OK\r\nContent-Type: text/plain\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                body.len()
            );
            socket.write_all(head.as_bytes()).unwrap();
            socket.write_all(body).unwrap();
            request
        });
        let config = ClientConfig {
            proxies: vec![ProxyRule {
                hosts: vec!["proxied.test".to_owned()],
                urls: vec![format!("http://{address}")],
            }],
            ..ClientConfig::default()
        };
        let client = HttpClient::new(&config).unwrap();
        let body = client.get_text("http://proxied.test/path").unwrap();
        assert_eq!(body, "proxied");
        let request = seen.join().unwrap();
        assert!(
            request.starts_with("GET http://proxied.test/path "),
            "请求必须发给代理而不是目标站：{request}"
        );
    }

    #[test]
    fn configured_headers_override_site_headers_by_host() {
        let config = ClientConfig {
            headers: vec![
                HeaderRule {
                    host: "a.test".to_owned(),
                    headers: BTreeMap::from([("Referer".to_owned(), "https://a".to_owned())]),
                },
                HeaderRule {
                    host: String::new(),
                    headers: BTreeMap::from([("User-Agent".to_owned(), "global".to_owned())]),
                },
            ],
            ..ClientConfig::default()
        };
        let client = HttpClient::new(&config).unwrap();
        let mut request = Request::new("http://a.test/x");
        request
            .options
            .headers
            .insert("Referer".to_owned(), "https://site".to_owned());
        let headers = client.headers(&request).unwrap();
        assert_eq!(headers.get("referer").unwrap(), "https://a");
        assert_eq!(headers.get("user-agent").unwrap(), "global");
        let headers = client.headers(&Request::new("http://b.test/x")).unwrap();
        assert!(headers.get("referer").is_none());
        assert_eq!(headers.get("user-agent").unwrap(), "global");
    }

    #[test]
    fn accepts_hostname_alias_mappings_and_rejects_garbage() {
        let alias = ClientConfig {
            hosts: BTreeMap::from([("cache.ott.example".to_owned(), "cdn.example".to_owned())]),
            ..ClientConfig::default()
        };
        assert!(HttpClient::new(&alias).is_ok());

        let garbage = ClientConfig {
            hosts: BTreeMap::from([("a.example".to_owned(), "not an ip".to_owned())]),
            ..ClientConfig::default()
        };
        assert!(HttpClient::new(&garbage).is_err());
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

    #[test]
    fn resolves_hosts_through_doh() {
        use std::io::{Read, Write};

        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let address = listener.local_addr().unwrap();
        let port = address.port();
        let dns = {
            let mut message = vec![
                0, 0, 0x81, 0x80, 0, 1, 0, 1, 0, 0, 0, 0, 1, b'd', 3, b'd', b'o', b'h', 4, b't',
                b'e', b's', b't', 0, 0, 1, 0, 1,
            ];
            message.extend_from_slice(&[0xc0, 0x0c, 0, 1, 0, 1, 0, 0, 0, 60, 0, 4, 127, 0, 0, 1]);
            message
        };
        std::thread::spawn(move || {
            for _ in 0..2 {
                let (mut socket, _) = listener.accept().unwrap();
                let mut buffer = [0_u8; 2048];
                let read = socket.read(&mut buffer).unwrap();
                let request = String::from_utf8_lossy(&buffer[..read]).to_string();
                let (content_type, body) = if request.contains("/dns-query") {
                    ("application/dns-message", dns.clone())
                } else {
                    ("text/plain", b"ok".to_vec())
                };
                let head = format!(
                    "HTTP/1.1 200 OK\r\nContent-Type: {content_type}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                    body.len()
                );
                socket.write_all(head.as_bytes()).unwrap();
                socket.write_all(&body).unwrap();
            }
        });
        let config = ClientConfig {
            doh: Some(DohConfig {
                url: format!("http://{address}/dns-query"),
                ips: Vec::new(),
            }),
            ..ClientConfig::default()
        };
        let client = HttpClient::new(&config).unwrap();
        let body = client
            .get_text(&format!("http://only.doh.test:{port}/ok"))
            .unwrap();
        assert_eq!(body, "ok");
    }
}

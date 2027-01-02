//! 宿主侧的本地代理服务：站点把播放地址指向 `127.0.0.1:9978/proxy?…`，由这里处理。
//!
//! 协议与 TVBox 系一致（参考 TV 项目 `server/process/Proxy.java` 与 `BaseLoader.proxy`）：
//! - 请求：查询参数、请求头、POST 表单体合并成一个 `Map<String,String>`；
//! - 分发：带 `siteKey` 就交给该站点的 `proxy(Map)`，否则交给 jar 里的静态 `proxy(Map)`；
//! - 响应：`Object[]{status, mime, InputStream, headers?}`，按块传输，忽略 `Content-Length` /
//!   `Transfer-Encoding` 两个头（由传输层决定）。
//!
//! 这个模块只管纯逻辑：解析请求、决定分发、拼响应。调用 Java 的部分在 `art.rs`。

use std::collections::BTreeMap;
use std::io::Read;
use std::sync::Arc;

use crate::{Request, Response, Server, ServerError};

/// 代理服务的路径。
pub const PATH: &str = "/proxy";
/// 健康检查：站点起播前对端口段逐个发 `GET /proxy?do=ck`，回 `200` 才认这个端口。
pub const HEALTH_CHECK: &str = "ck";

/// 站点代理请求要分发给谁。
#[derive(Debug, PartialEq, Eq)]
pub enum Target {
    /// `siteKey` 对应站点的实例方法 `proxy(Map)`。
    Site(String),
    /// jar 里的静态方法 `proxy(Map)`。
    Static,
}

/// 把查询参数、请求头、POST 表单体合并成站点 `proxy(Map)` 要的参数表。
///
/// 与 TV 一致：查询参数优先，其次请求头，最后 POST 表单体；同名校后者覆盖。
#[must_use]
pub fn params(
    query: &BTreeMap<String, String>,
    headers: &[(String, String)],
    body: &str,
) -> BTreeMap<String, String> {
    let mut params = query.clone();
    for (name, value) in headers {
        params.insert(name.clone(), value.clone());
    }
    for (name, value) in parse_form(body) {
        params.insert(name, value);
    }
    params
}

/// 按参数表决定分发给谁：带 `siteKey` 给站点实例，否则给 jar 的静态方法。
#[must_use]
pub fn target(params: &BTreeMap<String, String>) -> Target {
    match params.get("siteKey") {
        Some(key) if !key.is_empty() => Target::Site(key.clone()),
        _ => Target::Static,
    }
}

/// `Object[]{status, mime, InputStream, headers?}` 里除流以外的部分。
#[derive(Debug, PartialEq, Eq)]
pub struct ProxyResponse {
    pub status: u16,
    pub mime: String,
    /// 已去掉 `Content-Length` / `Transfer-Encoding`，这两个头由传输层决定。
    pub headers: BTreeMap<String, String>,
}

/// 从 `Object[]` 的三个非流元素构造响应；长度不足（`< 3`）视为非法。
#[must_use]
pub fn response(
    status: i32,
    mime: &str,
    headers: Option<&BTreeMap<String, String>>,
) -> Option<ProxyResponse> {
    let status = u16::try_from(status).ok()?;
    if !(100..=599).contains(&status) {
        return None;
    }
    let headers = headers
        .map(|all| {
            all.iter()
                .filter(|(name, _)| {
                    !name.eq_ignore_ascii_case("content-length")
                        && !name.eq_ignore_ascii_case("transfer-encoding")
                })
                .map(|(name, value)| (name.clone(), value.clone()))
                .collect()
        })
        .unwrap_or_default();
    Some(ProxyResponse {
        status,
        mime: mime.to_owned(),
        headers,
    })
}

/// 健康检查的固定响应，与载荷自带代理一致。
#[must_use]
pub fn health_check_response() -> ProxyResponse {
    ProxyResponse {
        status: 200,
        mime: "text/plain".to_owned(),
        headers: BTreeMap::new(),
    }
}

/// 解析 `a=1&b=2` 形式的表单；键值都做百分号解码，`+` 当空格。
fn parse_form(form: &str) -> BTreeMap<String, String> {
    form.split('&')
        .filter(|pair| !pair.is_empty())
        .map(|pair| match pair.split_once('=') {
            Some((key, value)) => (decode(key), decode(value)),
            None => (decode(pair), String::new()),
        })
        .collect()
}

fn decode(value: &str) -> String {
    let bytes = value.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut index = 0;
    while index < bytes.len() {
        match bytes[index] {
            b'+' => {
                out.push(b' ');
                index += 1;
            }
            b'%' if index + 2 < bytes.len() => {
                if let Ok(byte) = u8::from_str_radix(&value[index + 1..index + 3], 16) {
                    out.push(byte);
                    index += 3;
                } else {
                    out.push(b'%');
                    index += 1;
                }
            }
            byte => {
                out.push(byte);
                index += 1;
            }
        }
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// 站点 `proxy` 的返回值：流以外的字段由 [`response`] 校验，正文按块读。
pub enum Body {
    Bytes(Vec<u8>),
    Stream(Box<dyn Read + Send>),
}

/// 站点 `proxy(Map)` 的原始返回值，由平台层（Android 走 JNI）填好交过来。
pub struct ProxyReply {
    pub status: i32,
    pub mime: String,
    pub headers: Option<BTreeMap<String, String>>,
    pub body: Option<Body>,
}

/// 按 `siteKey` 找到站点实例并调用它的 `proxy(Map)`；由平台层在目录建站点时登记。
pub type Dispatcher =
    Arc<dyn Fn(&BTreeMap<String, String>) -> Result<ProxyReply, String> + Send + Sync>;

/// `siteKey → Dispatcher` 的登记表：目录建站点时写入（唯一写者），代理服务只读。
#[derive(Default)]
pub struct Registry {
    sites: std::sync::RwLock<BTreeMap<String, Dispatcher>>,
}

impl Registry {
    /// 登记一个站点的分发回调；同一个 `siteKey` 再次登记会替换旧的。
    pub fn register(&self, site_key: &str, dispatcher: Dispatcher) {
        if let Ok(mut sites) = self.sites.write() {
            sites.insert(site_key.to_owned(), dispatcher);
        }
    }

    /// 按参数表分发：带 `siteKey` 找站点实例，找不到回 `404` 说明原因。
    ///
    /// 没有 `siteKey` 的请求（jar 级静态 `proxy`）这里不处理：载荷里没有那个入口，回 `404`。
    pub fn dispatch(&self, params: &BTreeMap<String, String>) -> Result<ProxyReply, String> {
        let Some(site) = params.get("siteKey").filter(|key| !key.is_empty()) else {
            return Err("缺少 siteKey".to_owned());
        };
        let dispatcher = self
            .sites
            .read()
            .ok()
            .and_then(|sites| sites.get(site).cloned())
            .ok_or_else(|| format!("没有 siteKey 为 {site} 的站点"));
        match dispatcher {
            Ok(dispatcher) => dispatcher(params),
            Err(message) => Err(message),
        }
    }
}

impl std::fmt::Debug for Registry {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Registry")
            .field(
                "sites",
                &self
                    .sites
                    .read()
                    .map(|sites| sites.keys().cloned().collect::<Vec<_>>()),
            )
            .finish()
    }
}

/// 把一条 HTTP 请求变成站点 `proxy` 的调用参数，并把它的返回值拼成 HTTP 响应。
///
/// `call` 由平台层提供（Android 上把它发给 Java 工作线程）；返回 `(status, mime, headers, body)`。
/// 任何失败都回 `500`，正文写明原因，站点和日志都能看到。
pub fn serve<F>(request: &Request, call: &F) -> Response
where
    F: Fn(&BTreeMap<String, String>) -> Result<ProxyReply, String> + ?Sized,
{
    if request.path != PATH {
        return error_response(404, "not found");
    }
    let params = params(
        &request.query,
        &request_headers(request),
        &request_body(request),
    );
    if params.get("do").map(String::as_str) == Some(HEALTH_CHECK) && !params.contains_key("siteKey")
    {
        let health = health_check_response();
        return Response::bytes(health.status, &health.mime, b"ok".to_vec());
    }
    match call(&params) {
        Ok(ProxyReply {
            status,
            mime,
            headers,
            body,
        }) => {
            let Some(parsed) = response(status, &mime, headers.as_ref()) else {
                return error_response(502, "站点 proxy 返回了非法响应");
            };
            let mut out = match body {
                Some(Body::Stream(reader)) => {
                    Response::stream(parsed.status, &parsed.mime, None, reader)
                }
                Some(Body::Bytes(bytes)) => Response::bytes(parsed.status, &parsed.mime, bytes),
                None => Response::bytes(parsed.status, &parsed.mime, Vec::new()),
            };
            out.headers = parsed.headers;
            out
        }
        Err(message) => error_response(500, &message),
    }
}

fn request_headers(request: &Request) -> Vec<(String, String)> {
    request
        .headers
        .iter()
        .map(|(name, value)| (name.clone(), value.clone()))
        .collect()
}

fn request_body(request: &Request) -> String {
    String::from_utf8_lossy(&request.body).into_owned()
}

fn error_response(status: u16, message: &str) -> Response {
    Response::bytes(status, "text/plain", message.as_bytes().to_vec())
}

/// 站点探测的端口段（含两端），与 TVBox 系 App 的代理端口段一致：站点依次对每个端口发
/// `GET /proxy?do=ck`，回 `200 ok` 才认，所以整段都要有服务。
pub const PROBE_RANGE: (u16, u16) = (9978, 9999);

/// 在 [`PROBE_RANGE`] 内逐个端口起代理服务，某端口被占用则跳过。
///
/// 返回的服务句柄 drop 即停止；`bind_failures` 列出没绑上的端口和原因，供日志诊断。
pub fn start(registry: Arc<Registry>) -> (Vec<Server>, Vec<(u16, ServerError)>) {
    let mut servers = Vec::new();
    let mut bind_failures = Vec::new();
    for port in PROBE_RANGE.0..=PROBE_RANGE.1 {
        let handler = {
            let registry = Arc::clone(&registry);
            Arc::new(move |request: Request| serve(&request, &|params| registry.dispatch(params)))
        };
        match crate::serve_on((std::net::Ipv4Addr::LOCALHOST, port), handler) {
            Ok(server) => servers.push(server),
            Err(error) => bind_failures.push((port, error)),
        }
    }
    (servers, bind_failures)
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, reason = "测试断言用 unwrap 失败即失败")]

    use super::*;

    fn map(pairs: &[(&str, &str)]) -> BTreeMap<String, String> {
        pairs
            .iter()
            .map(|(k, v)| ((*k).to_owned(), (*v).to_owned()))
            .collect()
    }

    /// 三个来源要合并成一张表，顺序是查询参数 → 请求头 → POST 体，后者覆盖前者。
    #[test]
    fn merges_query_headers_and_body() {
        let headers = vec![
            ("User-Agent".to_owned(), "okhttp".to_owned()),
            ("url".to_owned(), "from-header".to_owned()),
        ];
        let params = params(
            &parse_form("do=m3u8&url=from-query"),
            &headers,
            "url=from-body&flag=x",
        );
        assert_eq!(params.get("do").map(String::as_str), Some("m3u8"));
        assert_eq!(params.get("User-Agent").map(String::as_str), Some("okhttp"));
        assert_eq!(params.get("flag").map(String::as_str), Some("x"));
        assert_eq!(
            params.get("url").map(String::as_str),
            Some("from-body"),
            "POST 体覆盖查询参数与请求头"
        );
    }

    /// 播放地址里的 `&`、`=`、中文都是百分号编码的，不解码站点就拿不到正确地址。
    #[test]
    fn decodes_percent_encoding_and_plus() {
        let params = params(
            &parse_form("url=https%3A%2F%2Fa.b%2Fx.m3u8%3Ft%3D1%26s%3D2&q=a+b"),
            &[],
            "",
        );
        assert_eq!(params["url"], "https://a.b/x.m3u8?t=1&s=2");
        assert_eq!(params["q"], "a b");
    }

    /// 没有值、只有键的参数也要保留（站点用它判断某个开关）。
    #[test]
    fn keeps_valueless_keys() {
        let params = params(&parse_form("flag&x="), &[], "");
        assert_eq!(params.get("flag").map(String::as_str), Some(""));
        assert_eq!(params.get("x").map(String::as_str), Some(""));
    }

    /// 带 `siteKey` 分给站点实例；没有或为空就给 jar 的静态方法。
    #[test]
    fn dispatches_by_site_key() {
        assert_eq!(
            target(&map(&[("siteKey", "huashu"), ("do", "m3u8")])),
            Target::Site("huashu".to_owned())
        );
        assert_eq!(target(&map(&[("do", "ck")])), Target::Static);
        assert_eq!(
            target(&map(&[("siteKey", "")])),
            Target::Static,
            "空 siteKey 当作没有"
        );
    }

    /// 响应里的流式传输头必须去掉，否则会和传输层自己的头冲突。
    #[test]
    fn response_strips_transport_headers() {
        let headers = map(&[
            ("Content-Type", "application/vnd.apple.mpegurl"),
            ("Content-Length", "12345"),
            ("transfer-encoding", "chunked"),
        ]);
        let response = response(200, "application/vnd.apple.mpegurl", Some(&headers)).unwrap();
        assert_eq!(response.status, 200);
        assert_eq!(response.mime, "application/vnd.apple.mpegurl");
        assert_eq!(
            response.headers.get("Content-Type").map(String::as_str),
            Some("application/vnd.apple.mpegurl")
        );
        assert!(response
            .headers
            .keys()
            .all(|name| !name.eq_ignore_ascii_case("content-length")));
        assert!(response
            .headers
            .keys()
            .all(|name| !name.eq_ignore_ascii_case("transfer-encoding")));
    }

    /// 状态码超出 HTTP 范围就是站点给了非法响应，不能把它当 200 发出去。
    #[test]
    fn response_rejects_invalid_status() {
        assert!(response(200, "text/plain", None).is_some());
        assert!(response(0, "text/plain", None).is_none());
        assert!(response(999, "text/plain", None).is_none());
        assert!(response(-1, "text/plain", None).is_none());
    }

    #[test]
    fn health_check_is_200_ok() {
        let response = health_check_response();
        assert_eq!(response.status, 200);
        assert!(response.headers.is_empty());
    }
}

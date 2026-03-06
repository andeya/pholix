#![allow(dead_code)]

use std::collections::HashMap;
use std::sync::Arc;

use reqwest::header::{
    HeaderMap, HeaderValue, ACCEPT_RANGES, CONTENT_LENGTH, CONTENT_RANGE, CONTENT_TYPE, RANGE,
    REFERER, USER_AGENT,
};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;
use tokio::sync::RwLock;
use tracing::{debug, error, info};

const PROXY_UA: &str = "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/120.0.0.0 Safari/537.36";

#[derive(Debug, Clone, Default)]
pub struct SourceProxyConfig {
    pub referer: Option<String>,
    pub cookies: Option<String>,
    pub user_agent: Option<String>,
    pub extra_headers: Option<HashMap<String, String>>,
}

pub struct MediaProxy {
    port: u16,
    client: reqwest::Client,
    source_configs: Arc<RwLock<HashMap<String, SourceProxyConfig>>>,
}

impl MediaProxy {
    pub async fn start(
        source_configs: Arc<RwLock<HashMap<String, SourceProxyConfig>>>,
    ) -> Result<Self, crate::error::AppError> {
        let client = reqwest::Client::builder()
            .user_agent(PROXY_UA)
            .redirect(reqwest::redirect::Policy::limited(10))
            .danger_accept_invalid_certs(true)
            .connect_timeout(std::time::Duration::from_secs(10))
            .timeout(std::time::Duration::from_secs(30))
            .build()
            .map_err(|e| crate::error::AppError::Internal(e.to_string()))?;

        let listener = TcpListener::bind("127.0.0.1:0")
            .await
            .map_err(|e| crate::error::AppError::Io(e.to_string()))?;
        let port = listener
            .local_addr()
            .map_err(|e| crate::error::AppError::Io(e.to_string()))?
            .port();

        info!(port, "Media proxy server starting");

        let proxy = Self {
            port,
            client: client.clone(),
            source_configs: source_configs.clone(),
        };

        tokio::spawn(async move {
            Self::serve(listener, client, source_configs, port).await;
        });

        Ok(proxy)
    }

    pub fn port(&self) -> u16 {
        self.port
    }

    pub fn proxy_url(&self, target_url: &str, source_id: &str) -> String {
        make_proxy_url(self.port, target_url, source_id)
    }

    pub async fn set_source_config(&self, source_id: &str, config: SourceProxyConfig) {
        self.source_configs
            .write()
            .await
            .insert(source_id.to_string(), config);
    }

    async fn serve(
        listener: TcpListener,
        client: reqwest::Client,
        configs: Arc<RwLock<HashMap<String, SourceProxyConfig>>>,
        port: u16,
    ) {
        loop {
            match listener.accept().await {
                Ok((stream, _addr)) => {
                    let client = client.clone();
                    let configs = configs.clone();
                    tokio::spawn(async move {
                        if let Err(e) = Self::handle_connection(stream, client, configs, port).await
                        {
                            debug!(error = %e, "Proxy connection error");
                        }
                    });
                }
                Err(e) => {
                    error!(error = %e, "Proxy accept error");
                }
            }
        }
    }

    async fn handle_connection(
        mut stream: tokio::net::TcpStream,
        client: reqwest::Client,
        configs: Arc<RwLock<HashMap<String, SourceProxyConfig>>>,
        proxy_port: u16,
    ) -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
        let mut buf = vec![0u8; 16384];
        let n = stream.read(&mut buf).await?;
        let request = String::from_utf8_lossy(&buf[..n]);

        let first_line = request.lines().next().unwrap_or("");
        let path = first_line.split_whitespace().nth(1).unwrap_or("/");

        if !path.starts_with("/proxy") {
            stream
                .write_all(b"HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\n\r\n")
                .await?;
            return Ok(());
        }

        let method = first_line.split_whitespace().next().unwrap_or("GET");

        if method.eq_ignore_ascii_case("OPTIONS") {
            let cors_resp = "HTTP/1.1 204 No Content\r\n\
                Access-Control-Allow-Origin: *\r\n\
                Access-Control-Allow-Methods: GET, HEAD, OPTIONS\r\n\
                Access-Control-Allow-Headers: Range, Content-Type\r\n\
                Access-Control-Max-Age: 86400\r\n\
                Content-Length: 0\r\n\
                Connection: close\r\n\r\n";
            stream.write_all(cors_resp.as_bytes()).await?;
            return Ok(());
        }

        let (target_url, source_id) = parse_proxy_params(path);
        if target_url.is_empty() {
            stream
                .write_all(b"HTTP/1.1 400 Bad Request\r\nContent-Length: 0\r\n\r\n")
                .await?;
            return Ok(());
        }

        let range_header = request
            .lines()
            .find(|l| l.to_ascii_lowercase().starts_with("range:"))
            .map(|l| l.splitn(2, ':').nth(1).unwrap_or("").trim().to_string());

        let mut headers = Self::build_upstream_headers(&configs, &source_id, &target_url).await;

        if let Some(ref range) = range_header {
            if let Ok(v) = HeaderValue::from_str(range) {
                headers.insert(RANGE, v);
            }
        }

        let resp = match client.get(&target_url).headers(headers).send().await {
            Ok(r) => r,
            Err(e) => {
                let msg = format!("Proxy fetch error: {}", e);
                let h = format!(
                    "HTTP/1.1 502 Bad Gateway\r\nContent-Type: text/plain\r\nContent-Length: {}\r\nAccess-Control-Allow-Origin: *\r\n\r\n",
                    msg.len()
                );
                stream.write_all(h.as_bytes()).await?;
                stream.write_all(msg.as_bytes()).await?;
                return Ok(());
            }
        };

        let status = resp.status();
        let ct = resp
            .headers()
            .get(CONTENT_TYPE)
            .and_then(|v| v.to_str().ok())
            .unwrap_or("application/octet-stream")
            .to_string();
        let content_length = resp
            .headers()
            .get(CONTENT_LENGTH)
            .and_then(|v| v.to_str().ok())
            .map(|s| s.to_string());
        let content_range = resp
            .headers()
            .get(CONTENT_RANGE)
            .and_then(|v| v.to_str().ok())
            .map(|s| s.to_string());
        let accept_ranges = resp
            .headers()
            .get(ACCEPT_RANGES)
            .and_then(|v| v.to_str().ok())
            .map(|s| s.to_string());

        let is_m3u8 =
            ct.contains("mpegurl") || ct.contains("x-mpegURL") || target_url.contains(".m3u8");

        if is_m3u8 {
            // For HLS playlists, read full body and rewrite segment URLs to proxy
            let body_bytes = resp.bytes().await.unwrap_or_default();
            let body_text = String::from_utf8_lossy(&body_bytes);
            let rewritten = rewrite_m3u8(&body_text, &target_url, &source_id, proxy_port);
            let rewritten_bytes = rewritten.as_bytes();

            let resp_header = format!(
                "HTTP/1.1 200 OK\r\nContent-Type: application/vnd.apple.mpegurl\r\nContent-Length: {}\r\nAccess-Control-Allow-Origin: *\r\nConnection: close\r\n\r\n",
                rewritten_bytes.len()
            );
            stream.write_all(resp_header.as_bytes()).await?;
            stream.write_all(rewritten_bytes).await?;
        } else {
            // Streaming pass-through for non-m3u8 content
            let http_status_line = if status.as_u16() == 206 {
                "HTTP/1.1 206 Partial Content"
            } else {
                "HTTP/1.1 200 OK"
            };

            let mut resp_headers = String::new();
            resp_headers.push_str(&format!(
                "{}\r\nContent-Type: {}\r\nAccess-Control-Allow-Origin: *\r\n",
                http_status_line, ct
            ));
            if let Some(ref cl) = content_length {
                resp_headers.push_str(&format!("Content-Length: {}\r\n", cl));
            }
            if let Some(ref cr) = content_range {
                resp_headers.push_str(&format!("Content-Range: {}\r\n", cr));
            }
            if let Some(ref ar) = accept_ranges {
                resp_headers.push_str(&format!("Accept-Ranges: {}\r\n", ar));
            } else {
                resp_headers.push_str("Accept-Ranges: bytes\r\n");
            }
            resp_headers.push_str("Connection: close\r\n\r\n");

            stream.write_all(resp_headers.as_bytes()).await?;

            use futures_util::StreamExt;
            let mut byte_stream = resp.bytes_stream();
            while let Some(chunk) = byte_stream.next().await {
                match chunk {
                    Ok(data) => {
                        if stream.write_all(&data).await.is_err() {
                            break;
                        }
                    }
                    Err(e) => {
                        debug!(error = %e, "Stream read error");
                        break;
                    }
                }
            }
        }

        Ok(())
    }

    async fn build_upstream_headers(
        configs: &Arc<RwLock<HashMap<String, SourceProxyConfig>>>,
        source_id: &str,
        target_url: &str,
    ) -> HeaderMap {
        let mut headers = HeaderMap::new();
        if let Some(cfg) = configs.read().await.get(source_id) {
            if let Some(ref r) = cfg.referer {
                if let Ok(v) = HeaderValue::from_str(r) {
                    headers.insert(REFERER, v);
                }
            }
            if let Some(ref ua) = cfg.user_agent {
                if let Ok(v) = HeaderValue::from_str(ua) {
                    headers.insert(USER_AGENT, v);
                }
            }
            if let Some(ref cookies) = cfg.cookies {
                if let Ok(v) = HeaderValue::from_str(cookies) {
                    headers.insert(reqwest::header::COOKIE, v);
                }
            }
            if let Some(ref extra) = cfg.extra_headers {
                for (k, v) in extra {
                    if let (Ok(name), Ok(val)) = (
                        reqwest::header::HeaderName::from_bytes(k.as_bytes()),
                        HeaderValue::from_str(v),
                    ) {
                        headers.insert(name, val);
                    }
                }
            }
        } else if let Ok(parsed) = url::Url::parse(target_url) {
            if let Some(origin) = parsed.host_str() {
                let referer = format!("{}://{}/", parsed.scheme(), origin);
                if let Ok(v) = HeaderValue::from_str(&referer) {
                    headers.insert(REFERER, v);
                }
            }
        }
        headers
    }
}

/// Rewrite URLs in m3u8 playlist to go through the local proxy.
fn rewrite_m3u8(content: &str, playlist_url: &str, source_id: &str, proxy_port: u16) -> String {
    let base = if let Some(pos) = playlist_url.rfind('/') {
        &playlist_url[..=pos]
    } else {
        playlist_url
    };

    let mut out = String::with_capacity(content.len() * 2);
    for line in content.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() || trimmed.starts_with('#') {
            // For EXT-X-MAP or EXT-X-KEY with URI="...", rewrite the URI
            if trimmed.contains("URI=\"") {
                let rewritten = rewrite_uri_attr(trimmed, base, source_id, proxy_port);
                out.push_str(&rewritten);
            } else {
                out.push_str(line);
            }
            out.push('\n');
        } else {
            // This is a segment URL line
            let absolute_url = resolve_url(base, trimmed);
            out.push_str(&make_proxy_url(proxy_port, &absolute_url, source_id));
            out.push('\n');
        }
    }
    out
}

fn rewrite_uri_attr(line: &str, base: &str, source_id: &str, proxy_port: u16) -> String {
    if let Some(start) = line.find("URI=\"") {
        let after = &line[start + 5..];
        if let Some(end) = after.find('"') {
            let uri = &after[..end];
            let absolute = resolve_url(base, uri);
            let proxied = make_proxy_url(proxy_port, &absolute, source_id);
            return format!("{}URI=\"{}\"{}", &line[..start], proxied, &after[end + 1..]);
        }
    }
    line.to_string()
}

fn resolve_url(base: &str, relative: &str) -> String {
    if relative.starts_with("http://") || relative.starts_with("https://") {
        return relative.to_string();
    }
    if relative.starts_with('/') {
        if let Ok(parsed) = url::Url::parse(base) {
            return format!(
                "{}://{}{}",
                parsed.scheme(),
                parsed.host_str().unwrap_or(""),
                relative
            );
        }
    }
    format!("{}{}", base, relative)
}

fn make_proxy_url(port: u16, target_url: &str, source_id: &str) -> String {
    format!(
        "http://127.0.0.1:{}/proxy?url={}&source_id={}",
        port,
        urlencoding::encode(target_url),
        urlencoding::encode(source_id)
    )
}

fn parse_proxy_params(path: &str) -> (String, String) {
    let query = path.split('?').nth(1).unwrap_or("");
    let mut url = String::new();
    let mut source_id = String::new();

    for param in query.split('&') {
        if let Some(val) = param.strip_prefix("url=") {
            url = urlencoding::decode(val).unwrap_or_default().into_owned();
        } else if let Some(val) = param.strip_prefix("source_id=") {
            source_id = urlencoding::decode(val).unwrap_or_default().into_owned();
        }
    }

    (url, source_id)
}

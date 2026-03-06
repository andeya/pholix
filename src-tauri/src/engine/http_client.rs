use std::collections::HashMap;
use std::time::Duration;

use reqwest::header::{HeaderMap, HeaderName, HeaderValue, COOKIE, REFERER, USER_AGENT};
use reqwest::{Client, Response, StatusCode};
use tracing::{debug, warn};

use crate::error::AppError;

const DEFAULT_UA: &str = "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/120.0.0.0 Safari/537.36";
const DEFAULT_TIMEOUT_SECS: u64 = 10;
const DEFAULT_RETRY_COUNT: u32 = 2;

#[derive(Debug, Clone)]
pub struct FetchOptions {
    pub headers: Option<HashMap<String, String>>,
    pub user_agent: Option<String>,
    pub timeout: Option<u64>,
    pub encoding: Option<String>,
    pub cookies: Option<String>,
    pub referer: Option<String>,
    pub retry_count: Option<u32>,
    pub http_method: Option<String>,
    pub body: Option<String>,
}

impl Default for FetchOptions {
    fn default() -> Self {
        Self {
            headers: None,
            user_agent: None,
            timeout: None,
            encoding: None,
            cookies: None,
            referer: None,
            retry_count: None,
            http_method: None,
            body: None,
        }
    }
}

#[derive(Debug)]
pub struct FetchResult {
    pub body: String,
    pub status: u16,
    pub content_type: Option<String>,
    pub final_url: String,
}

pub struct HttpClient {
    client: Client,
}

impl HttpClient {
    pub fn new() -> Result<Self, AppError> {
        let client = Client::builder()
            .user_agent(DEFAULT_UA)
            .timeout(Duration::from_secs(DEFAULT_TIMEOUT_SECS))
            .cookie_store(true)
            .danger_accept_invalid_certs(false)
            .build()
            .map_err(|e| AppError::Network(e.to_string()))?;
        Ok(Self { client })
    }

    pub async fn fetch(&self, url: &str, opts: &FetchOptions) -> Result<FetchResult, AppError> {
        let max_retries = opts.retry_count.unwrap_or(DEFAULT_RETRY_COUNT);
        let mut last_err: Option<AppError> = None;

        for attempt in 0..=max_retries {
            if attempt > 0 {
                let delay = Duration::from_millis(500 * 2u64.pow(attempt - 1));
                debug!(attempt, ?delay, url, "Retrying fetch");
                tokio::time::sleep(delay).await;
            }

            match self.do_fetch(url, opts).await {
                Ok(result) => return Ok(result),
                Err(e) => {
                    if !Self::is_retryable(&e) {
                        return Err(e);
                    }
                    warn!(attempt, url, error = %e, "Fetch failed, will retry");
                    last_err = Some(e);
                }
            }
        }

        Err(last_err.unwrap_or_else(|| AppError::Network("Unknown fetch error".into())))
    }

    async fn do_fetch(&self, url: &str, opts: &FetchOptions) -> Result<FetchResult, AppError> {
        let timeout = Duration::from_secs(opts.timeout.unwrap_or(DEFAULT_TIMEOUT_SECS));

        let is_post = opts
            .http_method
            .as_deref()
            .map(|m| m.eq_ignore_ascii_case("POST"))
            .unwrap_or(false);
        let mut builder = if is_post {
            let mut b = self.client.post(url).timeout(timeout);
            if let Some(body) = &opts.body {
                if body.starts_with('{') || body.starts_with('[') {
                    b = b
                        .header("content-type", "application/json")
                        .body(body.clone());
                } else {
                    b = b
                        .header("content-type", "application/x-www-form-urlencoded")
                        .body(body.clone());
                }
            }
            b
        } else {
            self.client.get(url).timeout(timeout)
        };

        let mut headers = HeaderMap::new();
        if let Some(ua) = &opts.user_agent {
            headers.insert(
                USER_AGENT,
                HeaderValue::from_str(ua).unwrap_or_else(|_| HeaderValue::from_static(DEFAULT_UA)),
            );
        }
        if let Some(referer) = &opts.referer {
            if let Ok(val) = HeaderValue::from_str(referer) {
                headers.insert(REFERER, val);
            }
        }
        if let Some(cookies) = &opts.cookies {
            if let Ok(val) = HeaderValue::from_str(cookies) {
                headers.insert(COOKIE, val);
            }
        }
        if let Some(custom) = &opts.headers {
            for (k, v) in custom {
                if let (Ok(name), Ok(val)) = (
                    HeaderName::from_bytes(k.as_bytes()),
                    HeaderValue::from_str(v),
                ) {
                    headers.insert(name, val);
                }
            }
        }
        builder = builder.headers(headers);

        let resp: Response = builder.send().await?;
        let status = resp.status();
        let final_url = resp.url().to_string();
        let content_type = resp
            .headers()
            .get("content-type")
            .and_then(|v| v.to_str().ok())
            .map(String::from);

        Self::check_anti_crawl(status, &content_type)?;

        let bytes = resp.bytes().await?;

        let body = if let Some(enc) = &opts.encoding {
            decode_bytes(&bytes, enc)
        } else {
            detect_and_decode(&bytes, content_type.as_deref())
        };

        if body.trim().is_empty() {
            return Err(AppError::AntiCrawl("Empty response body".into()));
        }

        Ok(FetchResult {
            body,
            status: status.as_u16(),
            content_type,
            final_url,
        })
    }

    fn is_retryable(err: &AppError) -> bool {
        matches!(err, AppError::Network(_) | AppError::Timeout(_))
    }

    fn check_anti_crawl(status: StatusCode, content_type: &Option<String>) -> Result<(), AppError> {
        match status {
            StatusCode::FORBIDDEN => {
                return Err(AppError::AntiCrawl(
                    "403 Forbidden — possible anti-crawl".into(),
                ));
            }
            StatusCode::SERVICE_UNAVAILABLE => {
                return Err(AppError::AntiCrawl(
                    "503 Service Unavailable — possible Cloudflare challenge".into(),
                ));
            }
            StatusCode::TOO_MANY_REQUESTS => {
                return Err(AppError::AntiCrawl(
                    "429 Too Many Requests — rate limited".into(),
                ));
            }
            s if s.is_client_error() || s.is_server_error() => {
                return Err(AppError::Network(format!("HTTP {}", s.as_u16())));
            }
            _ => {}
        }

        if let Some(ct) = content_type {
            if ct.contains("text/html") {
                // Will check for Cloudflare challenge pages in content later
            }
        }

        Ok(())
    }
}

fn decode_bytes(bytes: &[u8], encoding: &str) -> String {
    let normalized = encoding.to_lowercase().replace('-', "_");
    let enc = encoding_rs::Encoding::for_label(normalized.as_bytes()).unwrap_or(encoding_rs::UTF_8);
    let (result, _, _) = enc.decode(bytes);
    result.into_owned()
}

fn detect_and_decode(bytes: &[u8], content_type: Option<&str>) -> String {
    if let Some(ct) = content_type {
        if let Some(charset_pos) = ct.to_lowercase().find("charset=") {
            let charset = ct[charset_pos + 8..]
                .split(';')
                .next()
                .unwrap_or("utf-8")
                .trim()
                .trim_matches('"');
            return decode_bytes(bytes, charset);
        }
    }

    match String::from_utf8(bytes.to_vec()) {
        Ok(s) => s,
        Err(_) => {
            let (result, _, _) = encoding_rs::GBK.decode(bytes);
            result.into_owned()
        }
    }
}

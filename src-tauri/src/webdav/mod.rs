//! WebDAV client for cloud backup functionality.

use crate::error::AppError;
use base64::Engine;
use reqwest::Client;

#[derive(Debug, Clone, serde::Serialize)]
pub struct RemoteFile {
    pub name: String,
    pub size: u64,
    pub modified: String,
    pub is_directory: bool,
}

pub struct WebDavClient {
    client: Client,
    base_url: String,
    username: String,
    password: String,
}

impl WebDavClient {
    pub fn new(base_url: &str, username: &str, password: &str) -> Result<Self, AppError> {
        let base_url = base_url.trim_end_matches('/').to_string();
        let client = Client::builder()
            .timeout(std::time::Duration::from_secs(60))
            .build()
            .map_err(|e| AppError::Network(format!("Failed to build HTTP client: {}", e)))?;
        Ok(Self {
            client,
            base_url,
            username: username.to_string(),
            password: password.to_string(),
        })
    }

    fn url(&self, path: &str) -> String {
        let path = path.trim_start_matches('/');
        if path.is_empty() {
            self.base_url.clone()
        } else {
            format!("{}/{}", self.base_url, path)
        }
    }

    fn auth_header(&self) -> String {
        let creds = format!("{}:{}", self.username, self.password);
        let encoded = base64::engine::general_purpose::STANDARD.encode(creds.as_bytes());
        format!("Basic {}", encoded)
    }

    pub async fn test_connection(&self) -> Result<bool, AppError> {
        let url = self.url("");
        let resp = self
            .client
            .request(reqwest::Method::from_bytes(b"PROPFIND").unwrap(), &url)
            .header("Authorization", self.auth_header())
            .header("Depth", "0")
            .body("")
            .send()
            .await
            .map_err(|e| AppError::Network(e.to_string()))?;

        Ok(resp.status().is_success())
    }

    pub async fn ensure_directory(&self, path: &str) -> Result<(), AppError> {
        let path = path.trim_start_matches('/');
        if path.is_empty() {
            return Ok(());
        }

        let parts: Vec<&str> = path.split('/').filter(|s| !s.is_empty()).collect();
        let mut current = String::new();

        for part in parts {
            current.push('/');
            current.push_str(part);

            let url = self.url(&current);
            let resp = self
                .client
                .request(reqwest::Method::from_bytes(b"MKCOL").unwrap(), &url)
                .header("Authorization", self.auth_header())
                .send()
                .await
                .map_err(|e| AppError::Network(e.to_string()))?;

            match resp.status().as_u16() {
                201 | 204 => {}
                405 => {}
                status => {
                    let body = resp.text().await.unwrap_or_default();
                    return Err(AppError::WebDav(format!(
                        "MKCOL failed ({}): {}",
                        status, body
                    )));
                }
            }
        }
        Ok(())
    }

    pub async fn upload(&self, remote_path: &str, data: Vec<u8>) -> Result<(), AppError> {
        let path = remote_path.trim_start_matches('/');
        if let Some(parent_end) = path.rfind('/') {
            let parent = &path[..parent_end];
            if !parent.is_empty() {
                self.ensure_directory(parent).await?;
            }
        }

        let url = self.url(path);
        let resp = self
            .client
            .put(&url)
            .header("Authorization", self.auth_header())
            .header("Content-Type", "application/octet-stream")
            .body(data)
            .send()
            .await
            .map_err(|e| AppError::Network(e.to_string()))?;

        let status = resp.status();
        if !status.is_success() {
            let body = resp.text().await.unwrap_or_default();
            return Err(AppError::WebDav(format!("PUT failed ({}): {}", status, body)));
        }
        Ok(())
    }

    pub async fn download(&self, remote_path: &str) -> Result<Vec<u8>, AppError> {
        let path = remote_path.trim_start_matches('/');
        let url = self.url(path);

        let resp = self
            .client
            .get(&url)
            .header("Authorization", self.auth_header())
            .send()
            .await
            .map_err(|e| AppError::Network(e.to_string()))?;

        let status = resp.status();
        if !status.is_success() {
            let body = resp.text().await.unwrap_or_default();
            return Err(AppError::WebDav(format!("GET failed ({}): {}", status, body)));
        }

        let bytes = resp
            .bytes()
            .await
            .map_err(|e| AppError::Network(e.to_string()))?;
        Ok(bytes.to_vec())
    }

    pub async fn list_files(&self, remote_path: &str) -> Result<Vec<RemoteFile>, AppError> {
        let path = remote_path.trim_start_matches('/');
        let url = self.url(path);

        let propfind_body = r#"<?xml version="1.0" encoding="utf-8"?>
<d:propfind xmlns:d="DAV:">
  <d:prop>
    <d:displayname/>
    <d:getcontentlength/>
    <d:getlastmodified/>
    <d:resourcetype/>
  </d:prop>
</d:propfind>"#;

        let resp = self
            .client
            .request(reqwest::Method::from_bytes(b"PROPFIND").unwrap(), &url)
            .header("Authorization", self.auth_header())
            .header("Depth", "1")
            .header("Content-Type", "application/xml")
            .body(propfind_body)
            .send()
            .await
            .map_err(|e| AppError::Network(e.to_string()))?;

        let status = resp.status();
        if !status.is_success() {
            let body = resp.text().await.unwrap_or_default();
            return Err(AppError::WebDav(format!(
                "PROPFIND failed ({}): {}",
                status, body
            )));
        }

        let body = resp
            .text()
            .await
            .map_err(|e| AppError::Network(e.to_string()))?;

        parse_propfind_response(&body)
    }

    #[allow(dead_code)]
    pub async fn delete(&self, remote_path: &str) -> Result<(), AppError> {
        let path = remote_path.trim_start_matches('/');
        let url = self.url(path);

        let resp = self
            .client
            .delete(&url)
            .header("Authorization", self.auth_header())
            .send()
            .await
            .map_err(|e| AppError::Network(e.to_string()))?;

        let status = resp.status();
        if !status.is_success() && status != reqwest::StatusCode::NOT_FOUND {
            let body = resp.text().await.unwrap_or_default();
            return Err(AppError::WebDav(format!("DELETE failed ({}): {}", status, body)));
        }
        Ok(())
    }
}

/// Parse PROPFIND XML response with simple string-based extraction.
fn parse_propfind_response(xml: &str) -> Result<Vec<RemoteFile>, AppError> {
    let mut files = Vec::new();

    // Split by response blocks - each <d:response> contains one resource
    let response_blocks = split_by_tag(xml, "d:response");

    for block in response_blocks {
        if block.trim().is_empty() {
            continue;
        }

        let href = extract_tag_content(block, "d:href")
            .unwrap_or_default()
            .trim()
            .to_string();

        // Decode URL-encoded path
        let href_decoded =
            urlencoding::decode(&href).unwrap_or(std::borrow::Cow::Borrowed(href.as_str()));

        // Extract filename from path (last segment)
        let path_str = href_decoded.as_ref();
        let name = path_str
            .trim_end_matches('/')
            .rsplit('/')
            .next()
            .unwrap_or("")
            .to_string();

        // Skip "." (current directory) and empty
        if name.is_empty() || name == "." {
            continue;
        }

        let size = extract_tag_content(block, "d:getcontentlength")
            .and_then(|s| s.trim().parse::<u64>().ok())
            .unwrap_or(0);

        let modified = extract_tag_content(block, "d:getlastmodified")
            .map(|s| s.trim().to_string())
            .unwrap_or_default();

        let is_directory = block.contains("<d:collection") || href.ends_with('/');

        files.push(RemoteFile {
            name,
            size,
            modified,
            is_directory,
        });
    }

    Ok(files)
}

/// Split XML by outer tag (e.g. "d:response"). Handles tags with attributes.
fn split_by_tag<'a>(xml: &'a str, tag: &str) -> Vec<&'a str> {
    let tag_start = format!("<{}", tag);
    let close = format!("</{}>", tag);

    let mut results = Vec::new();
    let mut remaining = xml;

    while let Some(start) = remaining.find(&tag_start) {
        let after_tag_start = &remaining[start..];
        let open_end = after_tag_start.find('>').unwrap_or(0);
        let block_start = start;
        let content_start = start + open_end + 1;

        if let Some(close_pos) = remaining[content_start..].find(&close) {
            let block_end = content_start + close_pos;
            results.push(&remaining[block_start..block_end]);
            remaining = &remaining[block_end + close.len()..];
        } else {
            break;
        }
    }
    results
}

fn extract_tag_content<'a>(xml: &'a str, tag: &str) -> Option<&'a str> {
    let open = format!("<{}>", tag);
    let close = format!("</{}>", tag);

    let start = xml.find(&open)?;
    let content_start = start + open.len();
    let end = xml[content_start..].find(&close)?;
    Some(xml[content_start..content_start + end].trim())
}

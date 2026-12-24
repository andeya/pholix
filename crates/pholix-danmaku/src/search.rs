//! 弹幕库搜索（TV `DanmakuApi` + `DanmakuSetting.getEffectiveApiUrl`）。
//!
//! 弹幕库地址由配置 `danmaku` 或设置页 `danmaku_api_url` 提供：含 `{name}`/`{episode}`
//! 时按模板发 GET（占位符百分号编码），否则 POST 表单 `name`/`episode`。
//! 响应是 `[{name,url}]` 的 JSON 数组。

use crate::DanmakuError;

use pholix_net::http::{HttpClient, HttpResponse, Request};

use crate::MAX_RESPONSE_BYTES;

/// 弹幕库返回的一条结果。
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ApiItem {
    pub name: String,
    pub url: String,
}

impl ApiItem {
    /// 展示名：缺省回退地址（TV `Danmaku.getName`）。
    #[must_use]
    pub fn label(&self) -> &str {
        if self.name.trim().is_empty() {
            self.url.trim()
        } else {
            self.name.trim()
        }
    }

    /// 地址为空的结果不可用（TV `Danmaku.isEmpty`）。
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.url.trim().is_empty()
    }
}

/// 一次搜索请求：`body` 为空表示 GET，否则 POST 表单。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SearchRequest {
    pub url: String,
    pub body: Option<String>,
}

/// 有效弹幕库地址：设置页填写的地址优先，其次配置里的 `danmaku`。
#[must_use]
pub fn effective_api_url(user_url: &str, config_url: &str) -> String {
    let user = user_url.trim();
    if user.is_empty() {
        config_url.trim().to_owned()
    } else {
        user.to_owned()
    }
}

/// 构造搜索请求；地址为空返回 `None`。
#[must_use]
pub fn search_request(api_url: &str, name: &str, episode: &str) -> Option<SearchRequest> {
    let api_url = api_url.trim();
    if api_url.is_empty() {
        return None;
    }
    if api_url.contains("{name}") || api_url.contains("{episode}") {
        let url = api_url
            .replace("{name}", &urlencoding::encode(name))
            .replace("{episode}", &urlencoding::encode(episode));
        Some(SearchRequest { url, body: None })
    } else {
        let body = format!(
            "name={}&episode={}",
            urlencoding::encode(name),
            urlencoding::encode(episode)
        );
        Some(SearchRequest {
            url: api_url.to_owned(),
            body: Some(body),
        })
    }
}

/// 解析弹幕库响应：JSON 数组；`null` 视为空列表。
///
/// # Errors
/// 响应不是合法 JSON 或字段类型不符。
pub fn parse_search(text: &str) -> Result<Vec<ApiItem>, DanmakuError> {
    let text = text.trim();
    if text.is_empty() {
        return Err(DanmakuError::new("empty danmaku response"));
    }
    let value: serde_json::Value =
        serde_json::from_str(text).map_err(|error| format!("invalid danmaku response: {error}"))?;
    if value.is_null() {
        return Ok(Vec::new());
    }
    let items = value
        .as_array()
        .ok_or_else(|| "danmaku response is not an array".to_owned())?;
    Ok(items
        .iter()
        .map(|item| ApiItem {
            name: item
                .get("name")
                .and_then(serde_json::Value::as_str)
                .unwrap_or_default()
                .to_owned(),
            url: item
                .get("url")
                .and_then(serde_json::Value::as_str)
                .unwrap_or_default()
                .to_owned(),
        })
        .collect())
}

/// 请求弹幕库并解析结果。
///
/// # Errors
/// 地址为空、HTTP 失败、响应超限或 JSON 非法。
pub fn fetch(
    api_url: &str,
    name: &str,
    episode: &str,
    client: &HttpClient,
) -> Result<Vec<ApiItem>, DanmakuError> {
    let request = search_request(api_url, name, episode)
        .ok_or_else(|| "danmaku api url is empty".to_owned())?;
    let mut http = Request::new(request.url.clone());
    if let Some(body) = request.body {
        http.options.method = "POST".to_owned();
        http.options.headers.insert(
            "Content-Type".to_owned(),
            "application/x-www-form-urlencoded".to_owned(),
        );
        http.options.body = Some(body);
    }
    let response: HttpResponse = client.execute(&http).map_err(|error| error.to_string())?;
    if !response.is_success() {
        return Err(DanmakuError::new(format!(
            "HTTP {} for {}",
            response.status, request.url
        )));
    }
    if response.body.len() > MAX_RESPONSE_BYTES {
        return Err(DanmakuError::new(format!(
            "Danmaku response exceeds limit for {}",
            request.url
        )));
    }
    parse_search(&response.text())
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, reason = "测试断言失败即失败")]

    use super::*;

    #[test]
    fn effective_url_prefers_the_user_setting() {
        assert_eq!(effective_api_url("", "http://cfg"), "http://cfg");
        assert_eq!(
            effective_api_url(" http://user ", "http://cfg"),
            "http://user"
        );
        assert_eq!(effective_api_url("  ", "  "), "");
    }

    #[test]
    fn template_urls_use_get_and_other_urls_post_a_form() {
        let get = search_request(
            "https://api/s?name={name}&ep={episode}",
            "斗罗 大陆",
            "第1集",
        )
        .unwrap();
        assert_eq!(
            get.url,
            "https://api/s?name=%E6%96%97%E7%BD%97%20%E5%A4%A7%E9%99%86&ep=%E7%AC%AC1%E9%9B%86"
        );
        assert_eq!(get.body, None);

        let post = search_request("https://api/search", "剧", "第2集").unwrap();
        assert_eq!(post.url, "https://api/search");
        assert_eq!(
            post.body.as_deref(),
            Some("name=%E5%89%A7&episode=%E7%AC%AC2%E9%9B%86")
        );
        assert!(search_request("  ", "a", "b").is_none());
    }

    #[test]
    fn search_results_parse_names_urls_and_empty_values() {
        let items = parse_search(
            r#"[{"name":"B站","url":"https://www.bilibili.com/video/BV1"},{"name":"","url":"https://x"}]"#,
        )
        .unwrap();
        assert_eq!(items.len(), 2);
        assert_eq!(items[0].label(), "B站");
        assert_eq!(items[1].label(), "https://x");
        assert!(!items[0].is_empty());
        assert!(ApiItem::default().is_empty());
        assert!(parse_search("null").unwrap().is_empty());
        assert!(parse_search("").is_err());
        assert!(parse_search("{}").is_err());
    }
}

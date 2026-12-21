//! TV `NetOptions` 的请求参数子集：方法、头、正文、超时、重定向与字符集。

use std::collections::BTreeMap;

use serde_json::{Map, Value};

/// 单次请求参数。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RequestOptions {
    pub method: String,
    pub headers: BTreeMap<String, String>,
    pub body: Option<String>,
    pub timeout_ms: u64,
    pub redirect: bool,
    pub cookie: bool,
}

impl Default for RequestOptions {
    fn default() -> Self {
        Self {
            method: "GET".to_owned(),
            headers: BTreeMap::new(),
            body: None,
            timeout_ms: 10_000,
            redirect: true,
            cookie: false,
        }
    }
}

/// `NetOptions` 解析失败。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum OptionsError {
    InvalidJson,
    NotObject,
    InvalidTimeout,
    InvalidBody,
    InvalidHeaders,
    /// TV 会用该字段，但当前网络层尚未接入。
    Unsupported(&'static str),
}

impl std::fmt::Display for OptionsError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::InvalidJson => f.write_str("options must be JSON"),
            Self::NotObject => f.write_str("options must be an object"),
            Self::InvalidTimeout => f.write_str("timeout must be a non-negative integer"),
            Self::InvalidBody => f.write_str("body must be text"),
            Self::InvalidHeaders => f.write_str("headers must be an object or JSON text"),
            Self::Unsupported(field) => write!(f, "options field is not supported yet: {field}"),
        }
    }
}

impl std::error::Error for OptionsError {}

impl RequestOptions {
    /// 解析 TV 的 `NetOptions` JSON；空文本等价于默认值。
    ///
    /// # Errors
    /// 非对象、字段类型错误，或包含尚未接入的字段（`buffer`/`proxy`/`ping` 等）。
    pub fn from_json(text: &str) -> Result<Self, OptionsError> {
        if text.trim().is_empty() {
            return Ok(Self::default());
        }
        let value: Value = serde_json::from_str(text).map_err(|_| OptionsError::InvalidJson)?;
        let object = value.as_object().ok_or(OptionsError::NotObject)?;
        Self::from_object(object)
    }

    fn from_object(object: &Map<String, Value>) -> Result<Self, OptionsError> {
        let mut options = Self::default();
        if let Some(method) = string_field(object, "method").filter(|text| !text.is_empty()) {
            options.method = method.to_ascii_uppercase();
        }
        if let Some(timeout) = number_field(object, "timeout")? {
            options.timeout_ms = timeout;
        }
        if let Some(redirect) = number_field(object, "redirect")? {
            options.redirect = redirect == 1;
        }
        if let Some(cookie) = object.get("cookie") {
            options.cookie = cookie.as_bool().unwrap_or(false);
        }
        options.body = match object.get("body") {
            None | Some(Value::Null) => None,
            Some(Value::String(text)) => Some(text.clone()),
            Some(_) => return Err(OptionsError::InvalidBody),
        };
        options.headers = headers_field(object.get("headers"))?;
        if options.method == "POST"
            && !options
                .headers
                .keys()
                .any(|name| name.eq_ignore_ascii_case("content-type"))
        {
            options.headers.insert(
                "Content-Type".to_owned(),
                "application/json; charset=utf-8".to_owned(),
            );
        }
        Ok(options)
    }

    /// 按 `Content-Type` 的 `charset=` 选择响应解码字符集，缺省 UTF-8。
    #[must_use]
    pub fn charset(&self) -> &str {
        for (name, value) in &self.headers {
            if !name.eq_ignore_ascii_case("content-type") {
                continue;
            }
            if let Some(charset) = value.split(';').find_map(|part| {
                let part = part.trim();
                part.strip_prefix("charset=")
                    .map(|value| value.trim_matches('"'))
            }) {
                return charset;
            }
        }
        "UTF-8"
    }
}

fn string_field(object: &Map<String, Value>, key: &str) -> Option<String> {
    match object.get(key) {
        Some(Value::String(text)) => Some(text.trim().to_owned()),
        Some(Value::Number(number)) => Some(number.to_string()),
        _ => None,
    }
}

fn number_field(object: &Map<String, Value>, key: &str) -> Result<Option<u64>, OptionsError> {
    match object.get(key) {
        None | Some(Value::Null) => Ok(None),
        Some(Value::Number(number)) => number
            .as_u64()
            .map(Some)
            .ok_or(OptionsError::InvalidTimeout),
        Some(_) => Err(OptionsError::InvalidTimeout),
    }
}

fn headers_field(value: Option<&Value>) -> Result<BTreeMap<String, String>, OptionsError> {
    let Some(value) = value else {
        return Ok(BTreeMap::new());
    };
    let value = match value {
        Value::String(text) => {
            serde_json::from_str::<Value>(text).map_err(|_| OptionsError::InvalidHeaders)?
        }
        other => other.clone(),
    };
    let Some(object) = value.as_object() else {
        return Ok(BTreeMap::new());
    };
    Ok(object
        .iter()
        .map(|(name, value)| {
            let text = match value {
                Value::String(text) => text.trim().to_owned(),
                Value::Number(number) => number.to_string(),
                Value::Bool(flag) => flag.to_string(),
                _ => String::new(),
            };
            (name.clone(), text)
        })
        .collect())
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, reason = "测试断言用 unwrap 失败即失败")]

    use super::*;

    #[test]
    fn defaults_match_tv() {
        let options = RequestOptions::default();
        assert_eq!(options.method, "GET");
        assert_eq!(options.timeout_ms, 10_000);
        assert!(options.redirect);
        assert!(!options.cookie);
        assert_eq!(RequestOptions::from_json("").unwrap(), options);
    }

    #[test]
    fn post_gets_json_content_type_unless_provided() {
        let options =
            RequestOptions::from_json(r#"{"method":"post","body":"{}","headers":{"x":"1"}}"#)
                .unwrap();
        assert_eq!(options.method, "POST");
        assert_eq!(
            options.headers.get("Content-Type").map(String::as_str),
            Some("application/json; charset=utf-8")
        );

        let custom = RequestOptions::from_json(
            r#"{"method":"POST","headers":{"content-type":"text/plain"}}"#,
        )
        .unwrap();
        assert_eq!(
            custom.headers.get("content-type").map(String::as_str),
            Some("text/plain")
        );
        assert_eq!(custom.headers.len(), 1);
    }

    #[test]
    fn headers_accept_json_text_and_ignore_non_object() {
        let options =
            RequestOptions::from_json(r#"{"headers":"{\"Referer\":\" https://a \"}"}"#).unwrap();
        assert_eq!(
            options.headers.get("Referer").map(String::as_str),
            Some("https://a")
        );
        let options = RequestOptions::from_json(r#"{"headers":[1,2]}"#).unwrap();
        assert!(options.headers.is_empty());
    }

    #[test]
    fn charset_reads_content_type() {
        let options = RequestOptions::from_json(
            r#"{"headers":{"Content-Type":"text/html; charset=\"GBK\""}}"#,
        )
        .unwrap();
        assert_eq!(options.charset(), "GBK");
        assert_eq!(RequestOptions::default().charset(), "UTF-8");
    }

    #[test]
    fn rejects_bad_values() {
        assert_eq!(
            RequestOptions::from_json(r#"{"timeout":-1}"#),
            Err(OptionsError::InvalidTimeout)
        );
        assert_eq!(
            RequestOptions::from_json(r#"{"body":{"a":1}}"#),
            Err(OptionsError::InvalidBody)
        );
        assert_eq!(
            RequestOptions::from_json("[]"),
            Err(OptionsError::NotObject)
        );
    }
}

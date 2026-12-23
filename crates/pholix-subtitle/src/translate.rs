//! 公共字幕翻译 API（TV `PublicSubtitleTranslationApi`）：MyMemory 与 Google gtx。
//!
//! 只构造请求与解析响应；网络、重试与字幕分段批量翻译由调用方负责。

use std::fmt;

use serde_json::Value;
use url::Url;

use crate::service::{Method, Request};

const MYMEMORY_URL: &str = "https://api.mymemory.translated.net/get";
const GOOGLE_URL: &str = "https://translate.googleapis.com/translate_a/single";
const MYMEMORY_MAX_BYTES: usize = 500;

/// 公共翻译服务。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Service {
    MyMemory,
    GoogleGtx,
}

/// 翻译错误；`RateLimited` 对应 MyMemory 配额耗尽或 HTTP 429。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Error {
    RateLimited,
    Message(String),
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::RateLimited => f.write_str("翻译服务已限流或配额耗尽"),
            Self::Message(message) => f.write_str(message),
        }
    }
}

impl std::error::Error for Error {}

/// 构造翻译请求。
///
/// # Errors
/// 目标语言为空/含控制字符、MyMemory 单句超过 500 UTF-8 字节或 URL 无法构造。
pub fn request(service: Service, text: &str, language: &str) -> Result<Request, Error> {
    if language.is_empty() || language.chars().any(char::is_control) {
        return Err(Error::Message("目标语言非法".to_owned()));
    }
    let mut url = Url::parse(match service {
        Service::MyMemory => MYMEMORY_URL,
        Service::GoogleGtx => GOOGLE_URL,
    })
    .map_err(|error| Error::Message(error.to_string()))?;
    {
        let mut query = url.query_pairs_mut();
        match service {
            Service::MyMemory => {
                if text.len() > MYMEMORY_MAX_BYTES {
                    return Err(Error::Message(
                        "MyMemory subtitle exceeds the request limit".to_owned(),
                    ));
                }
                query.append_pair("q", text);
                query.append_pair("langpair", &format!("autodetect|{language}"));
            }
            Service::GoogleGtx => {
                query.append_pair("client", "gtx");
                query.append_pair("sl", "auto");
                query.append_pair("tl", language);
                query.append_pair("dt", "t");
                query.append_pair("q", text);
            }
        }
    }
    Ok(Request {
        method: Method::Get,
        url: url.to_string(),
        headers: Vec::new(),
        body: None,
    })
}

/// 解析翻译响应正文。
///
/// # Errors
/// 响应不是预期 JSON、状态码非 200、限流/配额耗尽或译文不是字符串。
pub fn parse(service: Service, body: &str) -> Result<String, Error> {
    let value: Value =
        serde_json::from_str(body).map_err(|error| Error::Message(error.to_string()))?;
    match service {
        Service::MyMemory => parse_my_memory(&value),
        Service::GoogleGtx => parse_google(&value),
    }
}

fn parse_my_memory(value: &Value) -> Result<String, Error> {
    let object = value
        .as_object()
        .ok_or_else(|| Error::Message("Invalid translation response".to_owned()))?;
    let status = object
        .get("responseStatus")
        .and_then(Value::as_i64)
        .ok_or_else(|| Error::Message("Invalid translation status".to_owned()))?;
    let quota = object
        .get("quotaFinished")
        .and_then(Value::as_bool)
        .unwrap_or(false);
    if status == 429 || quota {
        return Err(Error::RateLimited);
    }
    if status != 200 {
        return Err(Error::Message(format!("MyMemory status {status}")));
    }
    object
        .get("responseData")
        .and_then(|data| data.get("translatedText"))
        .and_then(Value::as_str)
        .map(str::to_owned)
        .ok_or_else(|| Error::Message("Invalid translation text".to_owned()))
}

fn parse_google(value: &Value) -> Result<String, Error> {
    let segments = value
        .as_array()
        .and_then(|array| array.first())
        .and_then(Value::as_array)
        .ok_or_else(|| Error::Message("Invalid translation response".to_owned()))?;
    let mut text = String::new();
    for segment in segments {
        let Some(translation) = segment.as_array().and_then(|items| items.first()) else {
            continue;
        };
        match translation {
            Value::Null => {}
            Value::String(part) => text.push_str(part),
            _ => return Err(Error::Message("Invalid translation text".to_owned())),
        }
    }
    Ok(text)
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, reason = "测试断言用 unwrap 失败即失败")]

    use super::*;

    #[test]
    fn builds_public_translation_requests() {
        let my_memory = request(Service::MyMemory, "你好 世界", "zh-CN").unwrap();
        assert_eq!(my_memory.method, Method::Get);
        assert!(my_memory.url.starts_with(MYMEMORY_URL));
        assert!(my_memory.url.contains("langpair=autodetect%7Czh-CN"));
        assert!(
            my_memory
                .url
                .contains("q=%E4%BD%A0%E5%A5%BD+%E4%B8%96%E7%95%8C")
        );
        let google = request(Service::GoogleGtx, "hello", "zh-CN").unwrap();
        assert!(google.url.starts_with(GOOGLE_URL));
        assert!(google.url.contains("client=gtx"));
        assert!(google.url.contains("tl=zh-CN"));
        assert!(google.url.contains("q=hello"));
        assert!(request(Service::MyMemory, &"x".repeat(501), "zh-CN").is_err());
        assert!(request(Service::GoogleGtx, "hello", "").is_err());
        assert!(request(Service::GoogleGtx, "hello", "zh\nCN").is_err());
    }

    #[test]
    fn parses_public_translation_responses() {
        assert_eq!(
            parse(
                Service::MyMemory,
                r#"{"responseStatus":200,"responseData":{"translatedText":"你好"}}"#
            )
            .unwrap(),
            "你好"
        );
        assert_eq!(
            parse(
                Service::MyMemory,
                r#"{"responseStatus":200,"quotaFinished":true,"responseData":{"translatedText":"x"}}"#
            ),
            Err(Error::RateLimited)
        );
        assert_eq!(
            parse(Service::MyMemory, r#"{"responseStatus":429}"#),
            Err(Error::RateLimited)
        );
        assert_eq!(
            parse(Service::MyMemory, r#"{"responseStatus":403}"#),
            Err(Error::Message("MyMemory status 403".to_owned()))
        );
        assert!(
            parse(
                Service::MyMemory,
                r#"{"responseStatus":200,"responseData":{}}"#
            )
            .is_err()
        );
        assert_eq!(
            parse(
                Service::GoogleGtx,
                r#"[[["你好","hello",null,null,10],[", 世界"," world",null,null,10]],null,"en"]"#
            )
            .unwrap(),
            "你好, 世界"
        );
        assert_eq!(
            parse(Service::GoogleGtx, r#"[[[null,"x",null]]]"#).unwrap(),
            ""
        );
        assert!(parse(Service::GoogleGtx, r#"[[[123,"x",null]]]"#).is_err());
        assert!(parse(Service::GoogleGtx, "{}").is_err());
    }
}

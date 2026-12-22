//! CatVodSpider ABI 与站点运行时选择。
//!
//! 边界与 TV `com.github.catvod.crawler.Spider` 一致：方法只交换 JSON 字符串，
//! 字段名不在这里改写。具体运行时（JS/Python/Node/Jar）在 M4 接入。

pub mod plain;

use std::collections::BTreeMap;

/// 爬虫方法失败；消息进入 UI 错误提示。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SpiderError {
    pub message: String,
}

impl SpiderError {
    #[must_use]
    pub fn new(message: impl Into<String>) -> Self {
        Self {
            message: message.into(),
        }
    }
}

impl std::fmt::Display for SpiderError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.message)
    }
}

impl std::error::Error for SpiderError {}

/// 与 Java `Spider` 一一对应的对象安全 trait。
///
/// 默认实现复刻 Java 基类的空结果，供不覆盖某个方法的站点复用。
pub trait Spider: Send {
    /// `homeContent(filter)`；默认 `{"class":[]}`。
    ///
    /// # Errors
    /// 运行时或站点错误。
    fn home_content(&mut self, _filter: bool) -> Result<String, SpiderError> {
        Ok(r#"{"class":[]}"#.to_owned())
    }

    /// `homeVideoContent()`；默认 `{"list":[]}`。
    ///
    /// # Errors
    /// 运行时或站点错误。
    fn home_video_content(&mut self) -> Result<String, SpiderError> {
        Ok(r#"{"list":[]}"#.to_owned())
    }

    /// `categoryContent(tid, pg, filter, extend)`；默认 `{"list":[]}`。
    ///
    /// # Errors
    /// 运行时或站点错误。
    fn category_content(
        &mut self,
        _tid: &str,
        _page: &str,
        _filter: bool,
        _extend: &BTreeMap<String, String>,
    ) -> Result<String, SpiderError> {
        Ok(r#"{"list":[]}"#.to_owned())
    }

    /// `detailContent(ids)`；默认 `{"list":[]}`。
    ///
    /// # Errors
    /// 运行时或站点错误。
    fn detail_content(&mut self, _ids: &[String]) -> Result<String, SpiderError> {
        Ok(r#"{"list":[]}"#.to_owned())
    }

    /// `searchContent(key, quick, pg)`；默认 `{"list":[]}`。
    ///
    /// # Errors
    /// 运行时或站点错误。
    fn search_content(
        &mut self,
        _key: &str,
        _quick: bool,
        _page: &str,
    ) -> Result<String, SpiderError> {
        Ok(r#"{"list":[]}"#.to_owned())
    }

    /// `playerContent(flag, id, vipFlags)`；默认 `{}`。
    ///
    /// # Errors
    /// 运行时或站点错误。
    fn player_content(
        &mut self,
        _flag: &str,
        _id: &str,
        _vip_flags: &[String],
    ) -> Result<String, SpiderError> {
        Ok("{}".to_owned())
    }

    /// `liveContent(url)`；默认空串。
    ///
    /// # Errors
    /// 运行时或站点错误。
    fn live_content(&mut self, _url: &str) -> Result<String, SpiderError> {
        Ok(String::new())
    }

    /// `action(action)`；默认空串。
    ///
    /// # Errors
    /// 运行时或站点错误。
    fn action(&mut self, _action: &str) -> Result<String, SpiderError> {
        Ok(String::new())
    }

    /// 代理请求；参数键值保持 TV 原样。
    ///
    /// # Errors
    /// 运行时或站点错误。
    fn proxy(&mut self, _params: &BTreeMap<String, String>) -> Result<String, SpiderError> {
        Ok(String::new())
    }

    /// # Errors
    /// 运行时或站点错误。
    fn manual_video_check(&mut self) -> Result<bool, SpiderError> {
        Ok(false)
    }

    /// # Errors
    /// 运行时或站点错误。
    fn is_video_format(&mut self, _url: &str) -> Result<bool, SpiderError> {
        Ok(false)
    }
}

/// 站点 `api` 对应的运行时，判定顺序与 TV `BaseLoader` 一致。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SpiderKind {
    Node,
    Python,
    JavaScript,
    /// `csp_` 前缀，Android 走 DexClassLoader。
    Java,
}

impl SpiderKind {
    /// `node:` 优先，其次 `.py`、`.js`、`csp_`；其余返回 `None`（TV 用 `SpiderNull`）。
    #[must_use]
    pub fn detect(api: &str) -> Option<Self> {
        if api.starts_with("node:") {
            Some(Self::Node)
        } else if api.contains(".py") {
            Some(Self::Python)
        } else if api.contains(".js") {
            Some(Self::JavaScript)
        } else if api.starts_with("csp_") {
            Some(Self::Java)
        } else {
            None
        }
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, reason = "测试断言用 unwrap 失败即失败")]

    use super::*;

    struct Empty;

    impl Spider for Empty {}

    #[test]
    fn defaults_match_the_java_base_class() {
        let mut spider = Empty;
        assert_eq!(spider.home_content(false).unwrap(), r#"{"class":[]}"#);
        assert_eq!(spider.home_video_content().unwrap(), r#"{"list":[]}"#);
        assert_eq!(
            spider
                .category_content("1", "1", true, &BTreeMap::new())
                .unwrap(),
            r#"{"list":[]}"#
        );
        assert_eq!(
            spider.detail_content(&["a".into()]).unwrap(),
            r#"{"list":[]}"#
        );
        assert_eq!(
            spider.search_content("k", false, "1").unwrap(),
            r#"{"list":[]}"#
        );
        assert_eq!(spider.player_content("f", "i", &[]).unwrap(), "{}");
        assert_eq!(spider.live_content("u").unwrap(), "");
        assert_eq!(spider.proxy(&BTreeMap::new()).unwrap(), "");
        assert!(!spider.manual_video_check().unwrap());
        assert!(!spider.is_video_format("u").unwrap());
    }

    #[test]
    fn runtime_detection_follows_tv_order() {
        assert_eq!(SpiderKind::detect("node:abc"), Some(SpiderKind::Node));
        assert_eq!(
            SpiderKind::detect("https://a/x.py"),
            Some(SpiderKind::Python)
        );
        assert_eq!(
            SpiderKind::detect("https://a/x.py.js"),
            Some(SpiderKind::Python)
        );
        assert_eq!(
            SpiderKind::detect("https://a/x.js"),
            Some(SpiderKind::JavaScript)
        );
        assert_eq!(SpiderKind::detect("csp_AppYs"), Some(SpiderKind::Java));
        assert_eq!(SpiderKind::detect("https://a/api"), None);
    }
}

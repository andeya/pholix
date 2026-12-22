//! 直播配置的纯解析层。
//!
//! 对应 TV `api/config/LiveConfig` 中不依赖网络、数据库与 Android 状态的部分：
//! 解析 `lives`、默认 `jar`、按名字去重与选台，并收集网络/规则列表。
//! 文本直播源复用 [`crate::parser`]。

use pholix_core::config::{Doh, Header, Proxy, Rule};
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::model::Live;
use crate::parser;

/// 解析后的直播配置。
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct LiveConfig {
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub lives: Vec<Live>,
    #[serde(skip)]
    pub home: usize,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub ads: Vec<String>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub hosts: Vec<String>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub headers: Vec<Header>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub proxy: Vec<Proxy>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub rules: Vec<Rule>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub doh: Vec<Doh>,
}

impl LiveConfig {
    /// 由单个直播源文本构造配置；`name` 为空时用 TV 的地址回退规则由调用方决定。
    #[must_use]
    pub fn from_text(name: &str, url: &str, text: &str) -> Self {
        let mut live = Live {
            name: name.to_owned(),
            url: url.to_owned(),
            ..Live::default()
        };
        parser::parse(&mut live, text);
        Self {
            lives: vec![live],
            ..Self::default()
        }
    }

    /// 解析普通直播配置对象。
    ///
    /// `spider` 是顶层 `spider` 字段，用于补全每个直播源缺失的 `jar`。
    #[must_use]
    pub fn from_object(object: &serde_json::Map<String, Value>, spider: &str) -> Self {
        let mut lives = match object.get("lives") {
            Some(Value::Array(items)) => items
                .iter()
                .map(|item| live_from_value(item, spider))
                .collect::<Vec<_>>(),
            Some(Value::Object(_)) => vec![live_from_value(&object["lives"], spider)],
            _ => Vec::new(),
        };
        dedup_by_name(&mut lives);
        let home = if lives.is_empty() {
            0
        } else {
            object
                .get("home")
                .and_then(Value::as_str)
                .and_then(|name| lives.iter().position(|live| live.name == name))
                .unwrap_or(0)
        };
        Self {
            lives,
            home,
            ads: string_list(object, "ads"),
            hosts: string_list(object, "hosts"),
            headers: typed_list(object, "headers"),
            proxy: typed_list(object, "proxy"),
            rules: typed_list(object, "rules"),
            doh: typed_list(object, "doh"),
        }
    }

    /// 解析已排序的主页直播源。
    ///
    /// # Errors
    /// 没有可播放的直播源。
    pub fn require_home(&self) -> Result<&Live, &'static str> {
        self.selected().ok_or("live config has no source")
    }

    /// 当前选中的直播源；`home` 越界时回退到第一个。
    #[must_use]
    pub fn selected(&self) -> Option<&Live> {
        self.lives.get(self.home).or_else(|| self.lives.first())
    }

    /// TV `setHome`：按名字选中；未命中时选第一个。
    pub fn select_home(&mut self, name: &str) {
        self.home = self
            .lives
            .iter()
            .position(|live| live.name == name && !live.name.is_empty())
            .or_else(|| (!self.lives.is_empty()).then_some(0))
            .unwrap_or(0);
    }

    /// 当前选中的直播源不可播放。
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.selected().is_none_or(Live::is_empty)
    }
}

fn live_from_value(value: &Value, spider: &str) -> Live {
    let mut live = serde_json::from_value::<Live>(value.clone()).unwrap_or_default();
    if live.jar.is_empty() {
        live.jar = spider.to_owned();
    }
    live
}

fn dedup_by_name(lives: &mut Vec<Live>) {
    let mut seen = std::collections::HashSet::new();
    lives.retain(|live| seen.insert(live.name.clone()));
}

fn string_list(object: &serde_json::Map<String, Value>, key: &str) -> Vec<String> {
    match object.get(key) {
        Some(Value::String(text)) => vec![text.clone()],
        Some(Value::Array(items)) => items
            .iter()
            .filter_map(Value::as_str)
            .map(str::to_owned)
            .collect(),
        _ => Vec::new(),
    }
}

fn typed_list<T: serde::de::DeserializeOwned>(
    object: &serde_json::Map<String, Value>,
    key: &str,
) -> Vec<T> {
    match object.get(key) {
        Some(Value::Array(items)) => items
            .iter()
            .filter_map(|item| serde_json::from_value(item.clone()).ok())
            .collect(),
        Some(Value::Object(_)) => serde_json::from_value(object[key].clone())
            .ok()
            .into_iter()
            .collect(),
        _ => Vec::new(),
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, reason = "测试断言用 unwrap 失败即失败")]

    use serde_json::json;

    use super::*;

    #[test]
    fn lives_default_jar_dedup_by_name_and_select_home() {
        let object = json!({
            "spider": "https://spider.example/live.jar",
            "home": "卫视",
            "lives": [
                {"name": "央视", "url": "https://a.example/txt"},
                {"name": "央视", "url": "https://duplicate.example/txt"},
                {"name": "卫视", "url": "https://b.example/m3u", "jar": "https://spider.example/b.jar"}
            ],
            "ads": ["ad"],
            "headers": [{"host": "a.example", "header": {"Referer": "https://a"}}],
            "proxy": [{"name": "p", "hosts": ["a.example"], "urls": ["http://127.0.0.1:7890"]}],
            "rules": [{"name": "r", "hosts": ["a.example"]}],
            "doh": [{"name": "d", "url": "https://dns.example/dns-query"}]
        });
        let config = LiveConfig::from_object(
            object.as_object().unwrap(),
            "https://spider.example/live.jar",
        );
        assert_eq!(config.lives.len(), 2);
        assert_eq!(config.lives[0].jar, "https://spider.example/live.jar");
        assert_eq!(config.lives[1].jar, "https://spider.example/b.jar");
        assert_eq!(config.selected().unwrap().name, "卫视");
        assert!(!config.is_empty());
        assert_eq!(config.ads, ["ad"]);
        assert_eq!(config.headers[0].host, "a.example");
        assert_eq!(config.proxy[0].hosts, ["a.example"]);
        assert_eq!(config.rules[0].name, "r");
        assert_eq!(config.doh[0].url, "https://dns.example/dns-query");
    }

    #[test]
    fn missing_or_malformed_lives_fall_back_to_empty_source() {
        let config = LiveConfig::from_object(
            json!({"lives": [42, {"name": "ok"}]}).as_object().unwrap(),
            "",
        );
        assert_eq!(config.lives.len(), 2);
        assert!(config.lives[0].is_empty());
        assert!(config.selected().unwrap().is_empty());
        let mut config = config;
        config.select_home("ok");
        assert_eq!(config.selected().unwrap().name, "ok");
        let empty = LiveConfig::from_object(&serde_json::Map::new(), "");
        assert!(empty.is_empty());
        assert_eq!(empty.require_home(), Err("live config has no source"));
    }

    #[test]
    fn text_source_parses_channels_and_source_metadata() {
        let config = LiveConfig::from_text(
            "本地",
            "http://127.0.0.1/live.txt",
            "央视,#genre#\nCCTV-1,https://a.example/1.m3u8\n",
        );
        let live = config.require_home().unwrap();
        assert_eq!(live.url, "http://127.0.0.1/live.txt");
        assert_eq!(live.groups[0].channel[0].name, "CCTV-1");
        assert_eq!(live.groups[0].channel[0].number, "001");
    }

    #[test]
    fn source_headers_and_saved_flags_follow_tv() {
        let mut live = Live {
            header: [("Referer".to_owned(), "old".to_owned())].into(),
            ..Live::default()
        };
        live.ua = "UA".to_owned();
        live.origin = "https://origin".to_owned();
        live.referer = "https://new".to_owned();
        let headers = live.headers();
        assert_eq!(headers["User-Agent"], "UA");
        assert_eq!(headers["Origin"], "https://origin");
        assert_eq!(headers["Referer"], "https://new");
        live.sync_from(&Live {
            boot: true,
            pass: true,
            keep: "央视@@@CCTV-1@@@0".to_owned(),
            ..Live::default()
        });
        assert!(live.boot);
        assert!(live.pass);
        assert_eq!(live.keep, "央视@@@CCTV-1@@@0");
    }
}

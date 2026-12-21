//! 点播配置的纯解析层。
//!
//! 对应 TV `api/config/VodConfig` 中不依赖网络、数据库和 Android 全局状态的部分：
//! 校验 `msg`/`urls`，解析 sites/parses/flags/ads/hosts/rules，并按 key/name 去重。
//! `assets:`/`proxy:`/`file:` 的地址改写与远程子配置展开属于平台宿主阶段。

use std::collections::HashSet;
use std::fmt;

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::model::{Parse, Site};

/// 配置里单个子配置地址（`urls` 字段）。
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Depot {
    #[serde(skip_serializing_if = "String::is_empty")]
    pub url: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub name: String,
}

/// 顶层配置的两种形态：普通点播配置或 depot 列表。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum ConfigDocument {
    /// `{"urls": [...]}`：按顺序加载子配置。
    Depot(Vec<Depot>),
    /// 普通点播配置。
    Vod(Box<VodConfig>),
}

/// 解析后的点播配置。
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct VodConfig {
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub sites: Vec<Site>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub parses: Vec<Parse>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub flags: Vec<String>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub ads: Vec<String>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub hosts: Vec<String>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub headers: Vec<Value>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub proxy: Vec<Value>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub rules: Vec<Value>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub doh: Vec<Value>,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub spider: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub wallpaper: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub logo: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub notice: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub danmaku: String,
}

/// 配置解析失败。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ConfigError {
    /// 顶层不是 JSON 对象。
    NotObject,
    /// 配置自带 `msg`，TV 会把它当作加载失败。
    Message(String),
    /// `urls` 为空。
    EmptyDepot,
}

impl fmt::Display for ConfigError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NotObject => f.write_str("config must be a JSON object"),
            Self::Message(msg) => write!(f, "config error: {msg}"),
            Self::EmptyDepot => f.write_str("config urls is empty"),
        }
    }
}

impl std::error::Error for ConfigError {}

/// 解析配置 JSON 文本。
///
/// # Errors
/// JSON 语法错误返回 `serde_json::Error`；结构不符合 TV 约定返回 [`ConfigError`]。
pub fn parse_json(text: &str) -> Result<ConfigDocument, Box<dyn std::error::Error + Send + Sync>> {
    let value: Value = serde_json::from_str(text)?;
    Ok(parse(&value)?)
}

/// 解析已解码的配置值。
///
/// # Errors
/// 顶层非对象返回 [`ConfigError::NotObject`]；`msg` 原样返回；
/// `urls` 为空返回 [`ConfigError::EmptyDepot`]。
pub fn parse(value: &Value) -> Result<ConfigDocument, ConfigError> {
    let object = value.as_object().ok_or(ConfigError::NotObject)?;
    if let Some(msg) = object.get("msg").and_then(Value::as_str) {
        return Err(ConfigError::Message(msg.to_owned()));
    }
    if object.contains_key("urls") {
        let depots = object
            .get("urls")
            .and_then(Value::as_array)
            .map(|items| {
                items
                    .iter()
                    .filter_map(|item| serde_json::from_value::<Depot>(item.clone()).ok())
                    .filter(|depot| !depot.url.trim().is_empty())
                    .collect::<Vec<_>>()
            })
            .unwrap_or_default();
        return if depots.is_empty() {
            Err(ConfigError::EmptyDepot)
        } else {
            Ok(ConfigDocument::Depot(depots))
        };
    }
    Ok(ConfigDocument::Vod(Box::new(VodConfig::from_object(
        object,
    ))))
}

/// TV 在解析列表前插入的“超级解析”，首个解析器。
pub const SUPER_PARSE_NAME: &str = "超级解析";

impl VodConfig {
    fn from_object(object: &serde_json::Map<String, Value>) -> Self {
        let spider = safe_string(object, "spider");
        let mut sites = object
            .get("sites")
            .map(|value| {
                object_list(value, |item| {
                    serde_json::from_value::<Site>(item.clone()).ok()
                })
            })
            .unwrap_or_default();
        for site in &mut sites {
            if site.jar.is_empty() {
                site.jar.clone_from(&spider);
            }
        }
        dedup_by(&mut sites, |site| site.key.as_str());

        let mut parses = object
            .get("parses")
            .map(|value| {
                object_list(value, |item| {
                    serde_json::from_value::<Parse>(item.clone()).ok()
                })
            })
            .unwrap_or_default();
        dedup_by(&mut parses, |parse| parse.name.as_str());
        if !parses.is_empty() {
            parses.insert(
                0,
                Parse {
                    name: SUPER_PARSE_NAME.to_owned(),
                    kind: Some(4),
                    ..Parse::default()
                },
            );
        }

        Self {
            sites,
            parses,
            flags: string_list(object, "flags"),
            ads: string_list(object, "ads"),
            hosts: string_list(object, "hosts"),
            headers: raw_list(object, "headers"),
            proxy: raw_list(object, "proxy"),
            rules: raw_list(object, "rules"),
            doh: raw_list(object, "doh"),
            spider: spider.clone(),
            wallpaper: safe_string(object, "wallpaper"),
            logo: safe_string(object, "logo"),
            notice: safe_string(object, "notice"),
            danmaku: safe_string(object, "danmaku"),
        }
    }

    /// 按 TV 规则选中首页站点：key 匹配优先，否则第一个。
    pub fn select_site(&mut self, key: &str) -> Option<&Site> {
        let index = self
            .sites
            .iter()
            .position(|site| site.key == key)
            .filter(|index| !self.sites[*index].key.is_empty())
            .or_else(|| (!self.sites.is_empty()).then_some(0))?;
        for (current, site) in self.sites.iter_mut().enumerate() {
            site.selected = current == index;
        }
        self.sites.get(index)
    }

    /// 按 TV 规则选中解析器：name 匹配优先，否则第一个。
    pub fn select_parse(&mut self, name: &str) -> Option<&Parse> {
        let index = self
            .parses
            .iter()
            .position(|parse| parse.name == name)
            .filter(|index| !self.parses[*index].name.is_empty())
            .or_else(|| (!self.parses.is_empty()).then_some(0))?;
        for (current, parse) in self.parses.iter_mut().enumerate() {
            parse.selected = current == index;
        }
        self.parses.get(index)
    }

    /// TV `Site.sync`：只允许数据库中的开关把站点从默认关闭变为开启。
    pub fn sync_site_flags(&mut self, overrides: &[Site]) {
        for site in &mut self.sites {
            let Some(saved) = overrides.iter().find(|saved| saved.key == site.key) else {
                continue;
            };
            if site.changeable.unwrap_or(0) != 0 {
                site.changeable = Some(saved.changeable.unwrap_or(0).max(1));
            }
            if site.searchable.unwrap_or(0) != 0 {
                site.searchable = Some(saved.searchable.unwrap_or(0).max(1));
            }
        }
    }
}

fn safe_string(object: &serde_json::Map<String, Value>, key: &str) -> String {
    match object.get(key) {
        Some(Value::String(text)) => text.trim().to_owned(),
        Some(Value::Number(number)) => number.to_string(),
        Some(Value::Bool(flag)) => flag.to_string(),
        _ => String::new(),
    }
}

fn string_list(object: &serde_json::Map<String, Value>, key: &str) -> Vec<String> {
    let Some(value) = object.get(key) else {
        return Vec::new();
    };
    match value {
        Value::String(text) => vec![text.clone()],
        Value::Array(items) => items
            .iter()
            .filter_map(Value::as_str)
            .map(str::to_owned)
            .collect(),
        _ => Vec::new(),
    }
}

fn raw_list(object: &serde_json::Map<String, Value>, key: &str) -> Vec<Value> {
    match object.get(key) {
        Some(Value::Array(items)) => items.clone(),
        Some(Value::Object(_)) | Some(Value::String(_)) => vec![object[key].clone()],
        _ => Vec::new(),
    }
}

fn object_list<T>(value: &Value, parse: impl Fn(&Value) -> Option<T>) -> Vec<T> {
    match value {
        Value::Array(items) => items.iter().filter_map(parse).collect(),
        Value::Object(_) => parse(value).into_iter().collect(),
        _ => Vec::new(),
    }
}

fn dedup_by<T>(items: &mut Vec<T>, key: impl Fn(&T) -> &str) {
    let mut seen = HashSet::new();
    items.retain(|item| seen.insert(key(item).to_owned()));
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, reason = "测试断言用 unwrap 失败即失败")]

    use serde_json::json;

    use super::*;

    #[test]
    fn vod_config_dedups_sites_by_key_and_defaults_jar() {
        let ConfigDocument::Vod(config) = parse(&json!({
            "spider": "https://spider.example/all.jar",
            "sites": [
                {"key": "a", "name": "A"},
                {"key": "a", "name": "A2"},
                {"key": "b", "name": "B", "jar": "https://spider.example/b.jar"},
                {"name": "missing key"}
            ]
        }))
        .unwrap() else {
            panic!("expected vod config");
        };
        assert_eq!(config.sites.len(), 3);
        assert_eq!(config.sites[0].name, "A");
        assert_eq!(config.sites[0].jar, "https://spider.example/all.jar");
        assert_eq!(config.sites[1].jar, "https://spider.example/b.jar");
        assert_eq!(config.sites[2].key, "");
        assert_eq!(config.sites[2].jar, "https://spider.example/all.jar");
    }

    #[test]
    fn parses_get_super_first_and_dedup_by_name() {
        let ConfigDocument::Vod(config) = parse(&json!({
            "parses": [
                {"name": "Json", "type": 0, "url": "https://p.example/j"},
                {"name": "Json", "type": 1, "url": "https://p.example/other"},
                {"name": "Web", "type": 1, "url": "https://p.example/w"}
            ]
        }))
        .unwrap() else {
            panic!("expected vod config");
        };
        assert_eq!(config.parses.len(), 3);
        assert_eq!(config.parses[0].name, SUPER_PARSE_NAME);
        assert_eq!(config.parses[0].kind, Some(4));
        assert_eq!(config.parses[1].url, "https://p.example/j");
        assert_eq!(config.parses[2].name, "Web");
    }

    #[test]
    fn depot_config_is_detected() {
        let ConfigDocument::Depot(depots) = parse(&json!({
            "urls": [
                {"url": "https://a.example/config", "name": "A"},
                {"url": "  ", "name": "ignored"}
            ]
        }))
        .unwrap() else {
            panic!("expected depot config");
        };
        assert_eq!(depots.len(), 1);
        assert_eq!(depots[0].url, "https://a.example/config");
    }

    #[test]
    fn type4_site_without_ext_parses() {
        let doc = parse_json(
            r#"{"sites":[{"key":"mock","name":"本地测试站","type":4,"api":"http://10.0.2.2:8899/api.php","categories":["电影"]}]}"#,
        )
        .unwrap();
        let ConfigDocument::Vod(config) = doc else {
            panic!("expected vod config");
        };
        assert_eq!(config.sites.len(), 1);
        assert_eq!(config.sites[0].kind, Some(4));
    }

    #[test]
    fn msg_and_empty_depot_are_errors() {
        assert_eq!(
            parse(&json!({"msg": "maintenance"})),
            Err(ConfigError::Message("maintenance".to_owned()))
        );
        assert_eq!(parse(&json!({"urls": []})), Err(ConfigError::EmptyDepot));
        assert_eq!(parse(&json!([])), Err(ConfigError::NotObject));
    }

    #[test]
    fn selection_falls_back_to_first_and_is_exclusive() {
        let ConfigDocument::Vod(mut config) = parse(&json!({
            "sites": [{"key": "a", "name": "A"}, {"key": "b", "name": "B"}],
            "parses": [{"name": "Json", "type": 0}, {"name": "Web", "type": 1}]
        }))
        .unwrap() else {
            panic!("expected vod config");
        };
        assert_eq!(
            config.select_site("missing").map(|site| site.key.as_str()),
            Some("a")
        );
        assert_eq!(
            config.select_site("b").map(|site| site.key.as_str()),
            Some("b")
        );
        assert_eq!(config.sites.iter().filter(|site| site.selected).count(), 1);

        assert_eq!(
            config.select_parse("Web").map(|parse| parse.name.as_str()),
            Some("Web")
        );
        assert_eq!(
            config.parses.iter().filter(|parse| parse.selected).count(),
            1
        );
    }

    #[test]
    fn saved_flags_only_reenable_defaults() {
        let ConfigDocument::Vod(mut config) = parse(&json!({
            "sites": [
                {"key": "a", "name": "A", "searchable": 1},
                {"key": "b", "name": "B", "searchable": 2, "changeable": 0}
            ]
        }))
        .unwrap() else {
            panic!("expected vod config");
        };
        let saved = vec![
            Site {
                key: "a".into(),
                searchable: Some(0),
                changeable: Some(0),
                ..Site::default()
            },
            Site {
                key: "b".into(),
                searchable: Some(1),
                changeable: Some(1),
                ..Site::default()
            },
        ];
        config.sync_site_flags(&saved);
        assert_eq!(config.sites[0].searchable, Some(1));
        assert_eq!(config.sites[1].searchable, Some(1));
        assert_eq!(config.sites[1].changeable, Some(0));
    }
}

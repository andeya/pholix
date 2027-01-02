//! 影视数据 JSON 模型。
//!
//! 字段名与可空性保持兼容；所有类型都可用 `serde_json` 往返解析。

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};
use serde_json::Value;

/// Gson 兼容的字符串反序列化。
///
/// 真实采集站常把 `vod_id`、`type_id`、`vod_year` 等写成 JSON 数字，而
/// Gson 会把这些值强转成字符串；这里按同样口径接受字符串、数字、布尔与 `null`。
mod lenient {
    use std::collections::BTreeMap;
    use std::fmt;

    use serde::Deserializer;
    use serde::de::{self, Visitor};
    use serde_json::Value;

    struct LenientString;

    impl<'de> Visitor<'de> for LenientString {
        type Value = String;

        fn expecting(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
            formatter.write_str("a string, number, boolean, or null")
        }

        fn visit_str<E: de::Error>(self, value: &str) -> Result<String, E> {
            Ok(value.to_owned())
        }

        fn visit_string<E: de::Error>(self, value: String) -> Result<String, E> {
            Ok(value)
        }

        fn visit_i64<E: de::Error>(self, value: i64) -> Result<String, E> {
            Ok(value.to_string())
        }

        fn visit_u64<E: de::Error>(self, value: u64) -> Result<String, E> {
            Ok(value.to_string())
        }

        fn visit_f64<E: de::Error>(self, value: f64) -> Result<String, E> {
            Ok(value.to_string())
        }

        fn visit_bool<E: de::Error>(self, value: bool) -> Result<String, E> {
            Ok(value.to_string())
        }

        fn visit_unit<E: de::Error>(self) -> Result<String, E> {
            Ok(String::new())
        }

        fn visit_none<E: de::Error>(self) -> Result<String, E> {
            Ok(String::new())
        }

        fn visit_some<D: Deserializer<'de>>(self, deserializer: D) -> Result<String, D::Error> {
            string(deserializer)
        }
    }

    /// 接受任意标量并转成字符串；`null` 变为空串。
    pub fn string<'de, D>(deserializer: D) -> Result<String, D::Error>
    where
        D: Deserializer<'de>,
    {
        deserializer.deserialize_any(LenientString)
    }

    /// 显式 `null` 当作空数组；数组里类型不对的条目直接跳过，一条坏数据不废整页。
    pub fn vec<'de, D, T>(deserializer: D) -> Result<Vec<T>, D::Error>
    where
        D: Deserializer<'de>,
        T: serde::de::DeserializeOwned,
    {
        use serde::Deserialize as _;

        let value = Value::deserialize(deserializer)?;
        Ok(match value {
            Value::Array(items) => items
                .into_iter()
                .filter_map(|item| serde_json::from_value(item).ok())
                .collect(),
            _ => Vec::new(),
        })
    }

    /// 显式 `null` 当作空映射；值为 `null` 或类型不对的项直接跳过。
    pub fn map<'de, D, T>(deserializer: D) -> Result<BTreeMap<String, T>, D::Error>
    where
        D: Deserializer<'de>,
        T: serde::de::DeserializeOwned,
    {
        use serde::Deserialize as _;

        let value = Value::deserialize(deserializer)?;
        // jar 站点常把整张表写成 JSON 字符串（`"header":"{\"referer\":…}"`）：先把字符串解成值。
        let value = match value {
            Value::String(text) if text.trim_start().starts_with('{') => {
                serde_json::from_str::<Value>(&text).unwrap_or(Value::Null)
            }
            other => other,
        };
        Ok(match value {
            Value::Object(entries) => entries
                .into_iter()
                .filter_map(|(key, value)| {
                    serde_json::from_value(value).ok().map(|value| (key, value))
                })
                .collect(),
            _ => BTreeMap::new(),
        })
    }

    fn scalar_i64(value: &Value) -> Option<i64> {
        match value {
            Value::Number(number) => number
                .as_i64()
                .or_else(|| number.as_f64().map(|float| float as i64)),
            Value::String(text) => {
                let trimmed = text.trim();
                trimmed
                    .parse::<i64>()
                    .ok()
                    .or_else(|| trimmed.parse::<f64>().ok().map(|float| float as i64))
            }
            _ => None,
        }
    }

    /// 数字或数字字符串 → `Option<i64>`；`null`/无法解析为空。
    pub fn opt_i64<'de, D>(deserializer: D) -> Result<Option<i64>, D::Error>
    where
        D: Deserializer<'de>,
    {
        use serde::Deserialize as _;

        let value = Value::deserialize(deserializer)?;
        Ok(scalar_i64(&value))
    }

    /// 数字或数字字符串 → `Option<i32>`；`null`/越界为空。
    pub fn opt_i32<'de, D>(deserializer: D) -> Result<Option<i32>, D::Error>
    where
        D: Deserializer<'de>,
    {
        use serde::Deserialize as _;

        let value = Value::deserialize(deserializer)?;
        Ok(scalar_i64(&value).and_then(|number| i32::try_from(number).ok()))
    }

    /// 数字或数字字符串 → `i32`；无法解析为 0。
    pub fn int32<'de, D>(deserializer: D) -> Result<i32, D::Error>
    where
        D: Deserializer<'de>,
    {
        Ok(opt_i32(deserializer)?.unwrap_or(0))
    }

    /// 数字或数字字符串 → `i64`；无法解析为 0。
    pub fn int64<'de, D>(deserializer: D) -> Result<i64, D::Error>
    where
        D: Deserializer<'de>,
    {
        Ok(opt_i64(deserializer)?.unwrap_or(0))
    }

    /// 数字或数字字符串 → `Option<f32>`；`null`/无法解析为空。
    pub fn opt_f32<'de, D>(deserializer: D) -> Result<Option<f32>, D::Error>
    where
        D: Deserializer<'de>,
    {
        use serde::Deserialize as _;

        let value = Value::deserialize(deserializer)?;
        let number = match &value {
            Value::Number(number) => number.as_f64(),
            Value::String(text) => text.trim().parse::<f64>().ok(),
            _ => None,
        };
        Ok(number.map(|number| number as f32))
    }

    /// 数字或数字字符串 → `f32`；无法解析为 0。
    pub fn float32<'de, D>(deserializer: D) -> Result<f32, D::Error>
    where
        D: Deserializer<'de>,
    {
        Ok(opt_f32(deserializer)?.unwrap_or(0.0))
    }

    /// `Site.ext` 既可能是字符串也可能是 JSON 对象/数组；统一序列化成字符串。
    pub fn ext<'de, D>(deserializer: D) -> Result<String, D::Error>
    where
        D: Deserializer<'de>,
    {
        use serde::Deserialize as _;

        let value = Value::deserialize(deserializer)?;
        Ok(match value {
            Value::String(text) => text,
            Value::Null => String::new(),
            Value::Number(number) => number.to_string(),
            Value::Bool(flag) => flag.to_string(),
            object @ (Value::Object(_) | Value::Array(_)) => object.to_string(),
        })
    }
}

/// 内容源。JSON 键保持一致。
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Site {
    #[serde(skip_serializing_if = "String::is_empty")]
    pub key: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub name: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub lang: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub api: String,
    #[serde(
        default,
        deserialize_with = "lenient::ext",
        skip_serializing_if = "String::is_empty"
    )]
    pub ext: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub jar: String,
    /// node 多站点配置展开出的站点共享的 bundle 地址（`index.js`，不含 `.md5`）。
    /// 普通配置不填；`catalog::node_bundle_url` 优先使用它。
    #[serde(skip_serializing_if = "String::is_empty")]
    pub bundle: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub click: String,
    #[serde(rename = "playUrl", skip_serializing_if = "String::is_empty")]
    pub play_url: String,
    #[serde(rename = "type", skip_serializing_if = "Option::is_none")]
    #[serde(deserialize_with = "lenient::opt_i32")]
    pub kind: Option<i32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    #[serde(deserialize_with = "lenient::opt_i32")]
    pub hide: Option<i32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    #[serde(deserialize_with = "lenient::opt_i32")]
    pub indexs: Option<i32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    #[serde(deserialize_with = "lenient::opt_i32")]
    pub timeout: Option<i32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    #[serde(deserialize_with = "lenient::opt_i32")]
    pub searchable: Option<i32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    #[serde(deserialize_with = "lenient::opt_i32")]
    pub changeable: Option<i32>,
    #[serde(rename = "quickSearch", skip_serializing_if = "Option::is_none")]
    #[serde(deserialize_with = "lenient::opt_i32")]
    pub quick_search: Option<i32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    #[serde(deserialize_with = "lenient::opt_i32")]
    pub danmaku: Option<i32>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    #[serde(deserialize_with = "lenient::vec")]
    pub categories: Vec<String>,
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    #[serde(deserialize_with = "lenient::map")]
    pub header: BTreeMap<String, String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub style: Option<Style>,
    #[serde(skip)]
    pub selected: bool,
}

/// 站点/分类的展示样式。
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Style {
    #[serde(rename = "type", skip_serializing_if = "String::is_empty")]
    pub kind: String,

    #[serde(deserialize_with = "lenient::float32")]
    pub ratio: f32,
}

/// 播放线路的解析器。
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Parse {
    #[serde(skip_serializing_if = "String::is_empty")]
    pub name: String,
    #[serde(rename = "type", skip_serializing_if = "Option::is_none")]
    #[serde(deserialize_with = "lenient::opt_i32")]
    pub kind: Option<i32>,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub url: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub ext: Option<ParseExt>,
    #[serde(skip)]
    pub selected: bool,
}

/// 解析器扩展：限定线路与请求头。
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct ParseExt {
    #[serde(skip_serializing_if = "Vec::is_empty")]
    #[serde(deserialize_with = "lenient::vec")]
    pub flag: Vec<String>,
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    #[serde(deserialize_with = "lenient::map")]
    pub header: BTreeMap<String, String>,
}

/// 播放线路与剧集。
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Flag {
    #[serde(skip_serializing_if = "String::is_empty")]
    pub flag: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub show: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub urls: String,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    #[serde(deserialize_with = "lenient::vec")]
    pub episodes: Vec<Episode>,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub selected: bool,
    #[serde(skip_serializing_if = "is_zero")]
    #[serde(deserialize_with = "lenient::int32")]
    pub position: i32,
}

impl Flag {
    /// `show` 为空时回退到线路名。
    #[must_use]
    pub fn show_or_flag(&self) -> &str {
        if self.show.is_empty() {
            &self.flag
        } else {
            &self.show
        }
    }
}

/// 单集。
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Episode {
    #[serde(skip_serializing_if = "String::is_empty")]
    pub name: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub desc: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub url: String,
    #[serde(skip_serializing_if = "is_zero")]
    #[serde(deserialize_with = "lenient::int32")]
    pub index: i32,
    #[serde(skip_serializing_if = "is_zero")]
    #[serde(deserialize_with = "lenient::int32")]
    pub number: i32,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub selected: bool,
}

/// 分类树节点；兼容 `type_id`/`id` 与 `type_name`/`name` 两种写法。
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Category {
    #[serde(
        rename = "type_id",
        alias = "id",
        skip_serializing_if = "String::is_empty",
        deserialize_with = "lenient::string"
    )]
    pub type_id: String,
    #[serde(
        rename = "type_name",
        alias = "name",
        skip_serializing_if = "String::is_empty",
        deserialize_with = "lenient::string"
    )]
    pub type_name: String,
    #[serde(
        rename = "type_flag",
        skip_serializing_if = "String::is_empty",
        deserialize_with = "lenient::string"
    )]
    pub type_flag: String,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    #[serde(deserialize_with = "lenient::vec")]
    pub filters: Vec<Filter>,
    #[serde(skip_serializing_if = "Option::is_none")]
    #[serde(deserialize_with = "lenient::opt_i32")]
    pub land: Option<i32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    #[serde(deserialize_with = "lenient::opt_i32")]
    pub circle: Option<i32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    #[serde(deserialize_with = "lenient::opt_f32")]
    pub ratio: Option<f32>,
}

/// 筛选组。
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Filter {
    #[serde(
        skip_serializing_if = "String::is_empty",
        deserialize_with = "lenient::string"
    )]
    pub key: String,
    #[serde(
        skip_serializing_if = "String::is_empty",
        deserialize_with = "lenient::string"
    )]
    pub name: String,
    #[serde(
        skip_serializing_if = "String::is_empty",
        deserialize_with = "lenient::string"
    )]
    pub init: String,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    #[serde(deserialize_with = "lenient::vec")]
    pub value: Vec<FilterValue>,
}

impl Filter {
    /// 这个条件能不能用：有键，且至少有一个能发给站点的值。
    #[must_use]
    pub fn is_usable(&self) -> bool {
        !self.key.is_empty() && self.value.iter().any(|value| !value.v.is_empty())
    }

    /// 能发给站点的值：去掉「全部」那类空值。下标即筛选抽屉里的选项序号。
    pub fn sent_values(&self) -> impl Iterator<Item = &FilterValue> {
        self.value.iter().filter(|value| !value.v.is_empty())
    }

    /// 这个条件里有没有「全部」（空值）这一项。
    #[must_use]
    pub fn has_all_option(&self) -> bool {
        self.value.iter().any(|value| value.v.is_empty())
    }

    /// 默认值：站点用 `init` 指定的那个（按 `v` 或 `n` 命中）；否则有「全部」就没有默认值；
    /// 再否则第一个可发送的值。
    #[must_use]
    pub fn default_value(&self) -> Option<&FilterValue> {
        if !self.init.is_empty() {
            let init = self.init.as_str();
            return self
                .value
                .iter()
                .find(|value| (value.v == init || value.n == init) && !value.v.is_empty());
        }
        if self.has_all_option() {
            return None;
        }
        self.sent_values().next()
    }
}

/// 筛选值：`n` 展示名，`v` 传输值。
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct FilterValue {
    #[serde(skip_serializing_if = "String::is_empty")]
    #[serde(deserialize_with = "lenient::string")]
    pub n: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub v: String,
}

/// 影片条目；字段名与插件/备份 JSON 的键一一对应。
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Vod {
    #[serde(
        rename = "vod_id",
        skip_serializing_if = "String::is_empty",
        deserialize_with = "lenient::string"
    )]
    pub vod_id: String,
    #[serde(
        rename = "vod_name",
        skip_serializing_if = "String::is_empty",
        deserialize_with = "lenient::string"
    )]
    pub vod_name: String,
    #[serde(
        rename = "type_name",
        skip_serializing_if = "String::is_empty",
        deserialize_with = "lenient::string"
    )]
    pub type_name: String,
    #[serde(
        rename = "vod_pic",
        skip_serializing_if = "String::is_empty",
        deserialize_with = "lenient::string"
    )]
    pub vod_pic: String,
    #[serde(
        rename = "vod_remarks",
        skip_serializing_if = "String::is_empty",
        deserialize_with = "lenient::string"
    )]
    pub vod_remarks: String,
    #[serde(
        rename = "vod_year",
        skip_serializing_if = "String::is_empty",
        deserialize_with = "lenient::string"
    )]
    pub vod_year: String,
    #[serde(
        rename = "vod_area",
        skip_serializing_if = "String::is_empty",
        deserialize_with = "lenient::string"
    )]
    pub vod_area: String,
    #[serde(
        rename = "vod_director",
        skip_serializing_if = "String::is_empty",
        deserialize_with = "lenient::string"
    )]
    pub vod_director: String,
    #[serde(
        rename = "vod_actor",
        skip_serializing_if = "String::is_empty",
        deserialize_with = "lenient::string"
    )]
    pub vod_actor: String,
    #[serde(
        rename = "vod_content",
        skip_serializing_if = "String::is_empty",
        deserialize_with = "lenient::string"
    )]
    pub vod_content: String,
    #[serde(
        rename = "vod_play_from",
        skip_serializing_if = "String::is_empty",
        deserialize_with = "lenient::string"
    )]
    pub vod_play_from: String,
    #[serde(
        rename = "vod_play_url",
        skip_serializing_if = "String::is_empty",
        deserialize_with = "lenient::string"
    )]
    pub vod_play_url: String,
    #[serde(
        rename = "vod_play_id",
        skip_serializing_if = "String::is_empty",
        deserialize_with = "lenient::string"
    )]
    pub vod_play_id: String,
    #[serde(
        rename = "vod_tag",
        skip_serializing_if = "String::is_empty",
        deserialize_with = "lenient::string"
    )]
    pub vod_tag: String,
    #[serde(
        skip_serializing_if = "String::is_empty",
        deserialize_with = "lenient::string"
    )]
    pub action: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub cate: Option<Cate>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub style: Option<Style>,
    #[serde(skip_serializing_if = "Option::is_none")]
    #[serde(deserialize_with = "lenient::opt_i32")]
    pub land: Option<i32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    #[serde(deserialize_with = "lenient::opt_i32")]
    pub circle: Option<i32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    #[serde(deserialize_with = "lenient::opt_f32")]
    pub ratio: Option<f32>,
}

/// 影片分类样式。
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Cate {
    #[serde(skip_serializing_if = "Option::is_none")]
    #[serde(deserialize_with = "lenient::opt_i32")]
    pub land: Option<i32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    #[serde(deserialize_with = "lenient::opt_i32")]
    pub circle: Option<i32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    #[serde(deserialize_with = "lenient::opt_f32")]
    pub ratio: Option<f32>,
}

/// 配置条目；`json` 保留原始配置文本。
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Config {
    #[serde(skip_serializing_if = "is_zero")]
    #[serde(deserialize_with = "lenient::int32")]
    pub id: i32,
    #[serde(rename = "type", skip_serializing_if = "is_zero")]
    #[serde(deserialize_with = "lenient::int32")]
    pub kind: i32,
    #[serde(skip_serializing_if = "is_zero_i64")]
    #[serde(deserialize_with = "lenient::int64")]
    pub time: i64,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub url: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub json: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub name: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub logo: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub home: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    #[serde(deserialize_with = "lenient::string")]
    pub parse: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub notice: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub danmaku: String,
}

/// 首页、分类、详情、搜索与播放共用的载荷。
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Result {
    #[serde(rename = "class", skip_serializing_if = "Vec::is_empty")]
    #[serde(deserialize_with = "lenient::vec")]
    pub categories: Vec<Category>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    #[serde(deserialize_with = "lenient::vec")]
    pub list: Vec<Vod>,
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    #[serde(deserialize_with = "lenient::map")]
    pub filters: BTreeMap<String, Vec<Filter>>,
    #[serde(
        skip_serializing_if = "Option::is_none",
        deserialize_with = "deserialize_url"
    )]
    pub url: Option<Url>,
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    #[serde(deserialize_with = "lenient::map")]
    pub header: BTreeMap<String, String>,
    #[serde(rename = "playbackReport", skip_serializing_if = "Option::is_none")]
    pub playback_report: Option<Value>,
    #[serde(
        skip_serializing_if = "String::is_empty",
        deserialize_with = "lenient::string"
    )]
    pub msg: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub web: Option<Web>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    #[serde(deserialize_with = "lenient::vec")]
    pub danmaku: Vec<Danmaku>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    #[serde(deserialize_with = "lenient::vec")]
    pub subs: Vec<Sub>,
    #[serde(rename = "skips", skip_serializing_if = "Vec::is_empty")]
    #[serde(deserialize_with = "lenient::vec")]
    pub skip_segments: Vec<SkipSegment>,
    #[serde(rename = "playUrl", skip_serializing_if = "String::is_empty")]
    pub play_url: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub artwork: String,
    #[serde(rename = "jxFrom", skip_serializing_if = "String::is_empty")]
    pub jx_from: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub flag: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub desc: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    #[serde(deserialize_with = "lenient::string")]
    pub format: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub click: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub key: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    #[serde(deserialize_with = "lenient::opt_i64")]
    pub position: Option<i64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    #[serde(deserialize_with = "lenient::opt_i64")]
    pub pagecount: Option<i64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    #[serde(deserialize_with = "lenient::opt_i32")]
    pub parse: Option<i32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    #[serde(deserialize_with = "lenient::opt_i32")]
    pub code: Option<i32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    #[serde(deserialize_with = "lenient::opt_i32")]
    pub jx: Option<i32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub drm: Option<Drm>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub timeshift: Option<Timeshift>,
}

/// 字符串、`[名字, 地址, ...]` 与对象三种形态都接受。
fn deserialize_url<'de, D>(deserializer: D) -> std::result::Result<Option<Url>, D::Error>
where
    D: serde::Deserializer<'de>,
{
    use serde::de::Error as _;
    use serde_json::Value;

    let value = Value::deserialize(deserializer)?;
    match value {
        Value::Null => Ok(None),
        Value::String(url) => Ok(Some(Url {
            values: vec![FilterValue {
                v: url,
                ..FilterValue::default()
            }],
            position: 0,
        })),
        Value::Array(items) => {
            let mut values = Vec::new();
            let mut iter = items.into_iter();
            while let (Some(name), Some(url)) = (iter.next(), iter.next()) {
                values.push(FilterValue {
                    n: name.as_str().unwrap_or_default().to_owned(),
                    v: url.as_str().unwrap_or_default().to_owned(),
                });
            }
            Ok(Some(Url {
                values,
                position: 0,
            }))
        }
        Value::Object(_) => serde_json::from_value(value)
            .map(Some)
            .map_err(D::Error::custom),
        _ => Err(D::Error::custom("url must be a string, array, or object")),
    }
}

/// 播放地址候选列表与选中项。
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Url {
    #[serde(skip_serializing_if = "Vec::is_empty")]
    #[serde(deserialize_with = "lenient::vec")]
    pub values: Vec<FilterValue>,

    #[serde(deserialize_with = "lenient::int32")]
    pub position: i32,
}

/// WebView 登录配置。
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Web {
    #[serde(skip_serializing_if = "String::is_empty")]
    pub url: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub mode: String,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    #[serde(deserialize_with = "lenient::vec")]
    pub cookie: Vec<WebCookie>,
}

/// WebView 需要抓取的 Cookie 分组。
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct WebCookie {
    #[serde(skip_serializing_if = "String::is_empty")]
    pub url: String,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    #[serde(deserialize_with = "lenient::vec")]
    pub keys: Vec<String>,
}

/// 弹幕源。
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Danmaku {
    #[serde(skip_serializing_if = "String::is_empty")]
    #[serde(deserialize_with = "lenient::string")]
    pub name: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub url: String,
}

/// 字幕轨。
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Sub {
    #[serde(skip_serializing_if = "String::is_empty")]
    #[serde(deserialize_with = "lenient::string")]
    pub url: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    #[serde(deserialize_with = "lenient::string")]
    pub name: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub lang: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub format: String,
    #[serde(skip_serializing_if = "is_zero")]
    #[serde(deserialize_with = "lenient::int32")]
    pub flag: i32,
}

/// 片头/片尾跳过区间，单位毫秒。
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct SkipSegment {
    #[serde(rename = "type", skip_serializing_if = "String::is_empty")]
    pub kind: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    #[serde(deserialize_with = "lenient::opt_i64")]
    pub start: Option<i64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    #[serde(deserialize_with = "lenient::opt_i64")]
    pub end: Option<i64>,
}

/// DRM 参数。
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Drm {
    #[serde(skip_serializing_if = "String::is_empty")]
    pub key: String,
    #[serde(rename = "type", skip_serializing_if = "String::is_empty")]
    pub kind: String,
    #[serde(rename = "forceKey", skip_serializing_if = "std::ops::Not::not")]
    pub force_key: bool,
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    #[serde(deserialize_with = "lenient::map")]
    pub header: BTreeMap<String, String>,
}

/// 直播时移参数。
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Timeshift {
    #[serde(skip_serializing_if = "String::is_empty")]
    pub url: String,
    #[serde(skip_serializing_if = "is_zero_i64")]
    #[serde(deserialize_with = "lenient::int64")]
    pub start: i64,
    #[serde(skip_serializing_if = "is_zero_i64")]
    #[serde(deserialize_with = "lenient::int64")]
    pub window: i64,
}

fn is_zero(value: &i32) -> bool {
    *value == 0
}

fn is_zero_i64(value: &i64) -> bool {
    *value == 0
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, reason = "测试断言用 unwrap 失败即失败")]

    use super::*;
    use serde_json::json;

    /// jar 站点的 `playerContent` 常把 `header` 写成 JSON **字符串**（`"header":"{\"referer\":…}"`）
    /// 而不是对象。只认对象会把请求头静默丢成空表，CDN 随即 403；字符串形式要同样解出来。
    #[test]
    fn header_accepts_a_json_string_as_well_as_an_object() {
        let from_string: Result = serde_json::from_value(json!({
            "url": "https://cdn.example/a.m3u8",
            "header": "{\"referer\":\"https://www.wasu.cn\",\"origin\":\"https://www.wasu.cn\"}"
        }))
        .unwrap();
        assert_eq!(
            from_string.header.get("referer").map(String::as_str),
            Some("https://www.wasu.cn")
        );
        assert_eq!(
            from_string.header.get("origin").map(String::as_str),
            Some("https://www.wasu.cn")
        );

        let from_object: Result = serde_json::from_value(json!({
            "url": "https://cdn.example/a.m3u8",
            "header": {"referer": "https://www.wasu.cn"}
        }))
        .unwrap();
        assert_eq!(
            from_object.header.get("referer").map(String::as_str),
            Some("https://www.wasu.cn")
        );

        // 不是 JSON 的字符串、null、数字：当作没有请求头，不能让整个载荷解析失败。
        for odd in [json!("not json"), json!(null), json!(7)] {
            let parsed: Result =
                serde_json::from_value(json!({"url": "https://cdn.example/a.m3u8", "header": odd}))
                    .unwrap();
            assert!(parsed.header.is_empty(), "header={odd} 应解析为空表");
        }
    }

    /// 筛选项的 key/name/init 允许 `null`：一个 null 不能让整页分类解析失败。
    #[test]
    fn filters_tolerate_null_fields() {
        let result: Result = serde_json::from_value(json!({
            "class": [{"type_id": "1", "type_name": "电影"}],
            "filters": {
                "1": [
                    {"key": "area", "name": null, "init": "", "value": [{"n": "全部", "v": ""}]},
                    {"key": null, "name": "年份", "init": null, "value": []}
                ]
            }
        }))
        .unwrap();
        let filters = &result.filters["1"];
        assert_eq!(filters.len(), 2);
        assert!(filters[0].name.is_empty(), "null 名字降级为空串");
        assert!(filters[1].key.is_empty() && filters[1].init.is_empty());
    }

    #[test]
    fn site_keeps_tv_keys() {
        let site: Site = serde_json::from_value(json!({
            "key": "csp_wex",
            "name": "Wex",
            "type": 3,
            "playUrl": "x?url=",
            "quickSearch": 1,
            "header": {"User-Agent": "okhttp"},
            "style": {"type": "rect", "ratio": 0.75}
        }))
        .unwrap();
        assert_eq!(site.kind, Some(3));
        assert_eq!(site.play_url, "x?url=");
        assert_eq!(site.quick_search, Some(1));
        assert_eq!(site.header["User-Agent"], "okhttp");
        assert_eq!(site.style.as_ref().map(|s| s.kind.as_str()), Some("rect"));

        let encoded = serde_json::to_value(&site).unwrap();
        assert_eq!(encoded["key"], "csp_wex");
        assert_eq!(encoded["playUrl"], "x?url=");
        assert_eq!(encoded["type"], 3);
        assert!(encoded.get("searchable").is_none());
    }

    #[test]
    fn result_accepts_numeric_ids_and_null_strings() {
        let result: Result = serde_json::from_value(json!({
            "class": [{"type_id": 1, "type_name": "电影"}],
            "list": [{
                "vod_id": 84020,
                "vod_name": "示例影片",
                "vod_year": 2026,
                "vod_remarks": null
            }],
            "pagecount": 4293
        }))
        .unwrap();
        assert_eq!(result.categories[0].type_id, "1");
        assert_eq!(result.list[0].vod_id, "84020");
        assert_eq!(result.list[0].vod_year, "2026");
        assert_eq!(result.list[0].vod_remarks, "");
        assert_eq!(result.pagecount, Some(4293));
    }

    #[test]
    fn category_accepts_alias_names() {
        let category: Category = serde_json::from_value(json!({
            "id": "1",
            "name": "电影",
            "filters": [{"key": "area", "name": "地区", "value": [{"n": "全部", "v": ""}]}]
        }))
        .unwrap();
        assert_eq!(category.type_id, "1");
        assert_eq!(category.type_name, "电影");
        assert_eq!(category.filters[0].value[0].n, "全部");

        let encoded = serde_json::to_value(&category).unwrap();
        assert_eq!(encoded["type_id"], "1");
        assert_eq!(encoded["type_name"], "电影");
    }

    #[test]
    fn player_url_accepts_string_and_pair_array() {
        let single: Result =
            serde_json::from_str(r#"{"url":"https://a/1.m3u8","parse":0}"#).unwrap();
        assert_eq!(single.url.unwrap().values[0].v, "https://a/1.m3u8");
        let pairs: Result = serde_json::from_str(
            r#"{"url":["超清","https://a/4k.m3u8","标清","https://a/720.m3u8"]}"#,
        )
        .unwrap();
        let url = pairs.url.unwrap();
        assert_eq!(url.values.len(), 2);
        assert_eq!(url.values[1].n, "标清");
        assert_eq!(url.values[1].v, "https://a/720.m3u8");
    }

    #[test]
    fn result_round_trips_home_payload() {
        let payload = json!({
            "class": [
                {"type_id": "1", "type_name": "电影"},
                {"type_id": "2", "type_name": "剧集"}
            ],
            "filters": {"1": [{"key": "year", "name": "年份", "init": "2026", "value": [{"n": "2025", "v": "2025"}]}]},
            "list": [{
                "vod_id": "42",
                "vod_name": "测试影片",
                "vod_pic": "https://img.example/42.jpg",
                "vod_remarks": "更新至 08",
                "vod_play_from": "wex",
                "vod_play_url": "第1集$https://v.example/1.m3u8"
            }]
        });
        let result: Result = serde_json::from_value(payload.clone()).unwrap();
        assert_eq!(result.categories.len(), 2);
        assert_eq!(result.list[0].vod_id, "42");
        assert_eq!(result.filters["1"][0].value[0].v, "2025");
        assert_eq!(serde_json::to_value(&result).unwrap(), payload);
    }

    #[test]
    fn playback_payload_uses_tv_aliases() {
        let result: Result = serde_json::from_value(json!({
            "playUrl": "https://v.example/a.mp4",
            "flag": "wex",
            "skips": [{"type": "op", "start": 1000, "end": 90000}],
            "subs": [{"url": "https://s.example/a.srt", "name": "中文", "lang": "zh", "format": "srt", "flag": 1}],
            "jxFrom": "json",
            "pagecount": 12
        }))
        .unwrap();
        assert_eq!(result.play_url, "https://v.example/a.mp4");
        assert_eq!(result.skip_segments[0].kind, "op");
        assert_eq!(result.subs[0].lang, "zh");
        assert_eq!(result.jx_from, "json");
        assert_eq!(result.pagecount, Some(12));

        let encoded = serde_json::to_value(&result).unwrap();
        assert_eq!(encoded["playUrl"], "https://v.example/a.mp4");
        assert_eq!(encoded["skips"][0]["type"], "op");
        assert!(encoded.get("skip_segments").is_none());
    }

    #[test]
    fn empty_object_defaults_every_field() {
        let result: Result = serde_json::from_value(json!({})).unwrap();
        assert_eq!(result, Result::default());
        assert_eq!(serde_json::to_value(&result).unwrap(), json!({}));
    }

    #[test]
    fn lenient_payload_accepts_nulls_and_numeric_strings() {
        let result: Result = serde_json::from_value(json!({
            "class": null,
            "list": [
                null,
                {
                    "vod_id": 42,
                    "vod_name": "片名",
                    "vod_play_from": null,
                    "vod_play_url": "第1集$https://a/1.m3u8",
                    "land": "1",
                    "ratio": "0.75"
                }
            ],
            "filters": null,
            "header": {"User-Agent": "okhttp", "X-Drop": null},
            "pagecount": "12",
            "position": "3",
            "parse": "1",
            "msg": null
        }))
        .unwrap();
        assert!(result.categories.is_empty());
        assert_eq!(result.list.len(), 1, "null 条目被丢弃");
        assert_eq!(result.list[0].vod_id, "42");
        assert_eq!(result.list[0].land, Some(1));
        assert_eq!(result.list[0].ratio, Some(0.75));
        assert_eq!(result.pagecount, Some(12));
        assert_eq!(result.position, Some(3));
        assert_eq!(result.parse, Some(1));
        assert_eq!(result.header.len(), 1);
        assert!(result.msg.is_empty());
    }

    #[test]
    fn lenient_site_and_flag_accept_string_numbers() {
        let site: Site = serde_json::from_value(json!({
            "key": "a",
            "type": "3",
            "searchable": "0",
            "categories": null,
            "header": null
        }))
        .unwrap();
        assert_eq!(site.kind, Some(3));
        assert_eq!(site.searchable, Some(0));
        assert!(site.categories.is_empty());

        let flag: Flag = serde_json::from_value(json!({
            "flag": "a",
            "position": "2",
            "episodes": null
        }))
        .unwrap();
        assert_eq!(flag.position, 2);
        assert!(flag.episodes.is_empty());
    }
}

//! TV `bean/{Live,Group,Channel,Catchup}` 的 JSON 形状。

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

/// 时移配置；`source` 为空视为未配置。
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Catchup {
    #[serde(rename = "type", skip_serializing_if = "String::is_empty")]
    pub kind: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub days: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub regex: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub source: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub replace: String,
}

impl Catchup {
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.source.is_empty()
    }

    /// TV `Catchup.PLTV()`：央视 `/PLTV/` 地址的默认回看预设。
    #[must_use]
    pub fn pltv() -> Self {
        Self {
            kind: "append".to_owned(),
            days: "7".to_owned(),
            regex: "/PLTV/".to_owned(),
            source: "?playseek=${(b)yyyyMMddHHmmss}-${(e)yyyyMMddHHmmss}".to_owned(),
            replace: "/PLTV/,/TVOD/".to_owned(),
        }
    }

    /// TV `Catchup.match`：`regex` 为空恒真；否则先看字面量包含，再按正则搜索。
    #[must_use]
    pub fn matches(&self, url: &str) -> bool {
        if self.regex.is_empty() {
            return true;
        }
        url.contains(&self.regex)
            || regex::Regex::new(&self.regex).is_ok_and(|pattern| pattern.is_match(url))
    }

    /// 把 `{...}` token 展开成回看 URL；`default` 只返回 source。
    ///
    /// 支持 `{(b)FMT}`、`{(e)FMT}`、`{utc:...}`、`{utcend:...}`；
    /// 时间格式按 TV 的 `DateTimeFormatter` 惯例（`yyyyMMddHHmmss`、`|UTC` 后缀）。
    #[must_use]
    pub fn format(&self, url: &str, start_ms: i64, end_ms: i64) -> String {
        let mut result = self.source.clone();
        let mut cursor = 0;
        while let Some(open) = result[cursor..].find(['{', '$']) {
            let open = cursor + open;
            let Some(close) = result[open..].find('}') else {
                break;
            };
            let close = open + close;
            let token = &result[open..=close];
            let start = token.find('{').map_or(open, |offset| open + offset);
            let group = &result[start + 1..close];
            let replacement = render_token(group, start_ms, end_ms);
            result.replace_range(open..=close, &replacement);
            cursor = open + replacement.len();
        }
        if self.kind == "default" {
            result
        } else {
            self.append(url, &result)
        }
    }

    fn append(&self, url: &str, result: &str) -> String {
        let mut url = url.to_owned();
        if let Some((from, to)) = self.replace.split_once(',') {
            url = match regex::Regex::new(from) {
                Ok(pattern) => pattern.replace_all(&url, to).into_owned(),
                Err(_) => url.replace(from, to),
            };
        }
        if url.contains('?') {
            return format!("{url}{}", result.replace('?', "&"));
        }
        format!("{url}{result}")
    }

    /// TV `Catchup.decide`：频道级优先，其次播放列表级。
    #[must_use]
    pub fn decide(major: Self, minor: Self) -> Option<Self> {
        if !major.is_empty() {
            Some(major)
        } else if !minor.is_empty() {
            Some(minor)
        } else {
            None
        }
    }
}

fn render_token(group: &str, start_ms: i64, end_ms: i64) -> String {
    if let Some(rest) = group.strip_prefix("(b")
        && let Some((_, fmt)) = rest.split_once(')')
    {
        return format_time(start_ms, fmt);
    }
    if let Some(rest) = group.strip_prefix("(e")
        && let Some((_, fmt)) = rest.split_once(')')
    {
        return format_time(end_ms, fmt);
    }
    if group.starts_with("utcend:") {
        return (end_ms / 1000).to_string();
    }
    if group.starts_with("utc:") {
        return (start_ms / 1000).to_string();
    }
    String::new()
}

fn format_time(millis: i64, fmt: &str) -> String {
    let utc = fmt.ends_with("|UTC");
    let fmt = fmt.strip_suffix("|UTC").unwrap_or(fmt);
    if fmt == "timestamp" {
        return (millis / 1000).to_string();
    }
    let Some(instant) = chrono::DateTime::from_timestamp_millis(millis) else {
        return String::new();
    };
    let pattern = java_pattern(fmt);
    if utc {
        instant.format(&pattern).to_string()
    } else {
        instant
            .with_timezone(&chrono::Local)
            .format(&pattern)
            .to_string()
    }
}

/// TV 的 token 使用 Java `DateTimeFormatter` 字母，而 chrono 使用 strftime。
fn java_pattern(fmt: &str) -> String {
    let mut out = String::with_capacity(fmt.len() + 8);
    let chars: Vec<char> = fmt.chars().collect();
    let mut i = 0;
    while i < chars.len() {
        let ch = chars[i];
        let mut run = 1;
        while i + run < chars.len() && chars[i + run] == ch {
            run += 1;
        }
        match ch {
            'y' if run >= 4 => out.push_str("%Y"),
            'y' => out.push_str("%y"),
            'M' => out.push_str("%m"),
            'd' => out.push_str("%d"),
            'H' => out.push_str("%H"),
            'm' => out.push_str("%M"),
            's' => out.push_str("%S"),
            'S' => out.push_str("%.f"),
            '\'' => {}
            _ => {
                for _ in 0..run {
                    out.push(ch);
                }
                i += run;
                continue;
            }
        }
        i += run;
    }
    out
}

/// 频道头；`header` 用 `BTreeMap` 保持输出稳定。
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Channel {
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub urls: Vec<String>,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub number: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub logo: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub epg: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub name: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub ua: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub click: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub format: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub origin: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub referer: String,
    #[serde(rename = "tvgId", skip_serializing_if = "String::is_empty")]
    pub tvg_id: String,
    #[serde(rename = "tvgName", skip_serializing_if = "String::is_empty")]
    pub tvg_name: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub catchup: Option<Catchup>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub timeshift: Option<pholix_core::model::Timeshift>,
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub header: BTreeMap<String, String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub parse: Option<i32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub drm: Option<pholix_core::model::Drm>,
}

impl Channel {
    /// TV `Channel.equals`：两边都有名字比名字，否则两边都有编号比编号。
    #[must_use]
    pub fn same_as(&self, other: &Self) -> bool {
        if !self.name.is_empty() && !other.name.is_empty() {
            return self.name == other.name;
        }
        !self.number.is_empty() && self.number == other.number
    }

    /// TV `setNumber(int)`：三位零填充。
    pub fn assign_number(&mut self, number: usize) {
        self.number = format!("{number:03}");
    }

    /// TV `Channel.live(Live)`：频道缺省时继承直播源的 UA、点击、请求头、Origin、
    /// Referer 与时移配置，并按直播源的 `epg`/`logo` 模板展开 `{id}`/`{name}`/`{epg}`/`{logo}`。
    pub fn inherit_from(&mut self, live: &Live) {
        if !live.ua.is_empty() && self.ua.is_empty() {
            self.ua.clone_from(&live.ua);
        }
        if !live.click.is_empty() && self.click.is_empty() {
            self.click.clone_from(&live.click);
        }
        if !live.header.is_empty() && self.header.is_empty() {
            self.header.clone_from(&live.header);
        }
        if !live.origin.is_empty() && self.origin.is_empty() {
            self.origin.clone_from(&live.origin);
        }
        if !live.referer.is_empty() && self.referer.is_empty() {
            self.referer.clone_from(&live.referer);
        }
        if let Some(catchup) = &live.catchup
            && !catchup.is_empty()
            && self.catchup.as_ref().is_none_or(Catchup::is_empty)
        {
            self.catchup = Some(catchup.clone());
        }
        if live.epg.contains('{') && !self.epg.starts_with("http") {
            let template = live
                .epg
                .split(',')
                .find(|url| url.contains('{'))
                .unwrap_or(live.epg.as_str());
            self.epg = template
                .replace("{id}", &self.tvg_id)
                .replace("{name}", &self.tvg_name)
                .replace("{epg}", &self.epg);
        }
        if live.logo.contains('{') && !self.logo.starts_with("http") {
            self.logo = live
                .logo
                .replace("{id}", &self.tvg_id)
                .replace("{name}", &self.tvg_name)
                .replace("{logo}", &self.logo);
        }
    }

    /// TV `Channel.getHeaders`：`ua`/`origin`/`referer` 覆盖同名的 `header` 项。
    #[must_use]
    pub fn headers(&self) -> BTreeMap<String, String> {
        let mut headers = self.header.clone();
        if !self.ua.is_empty() {
            headers.insert("User-Agent".to_owned(), self.ua.clone());
        }
        if !self.origin.is_empty() {
            headers.insert("Origin".to_owned(), self.origin.clone());
        }
        if !self.referer.is_empty() {
            headers.insert("Referer".to_owned(), self.referer.clone());
        }
        headers
    }
}

/// 分组；名字里的 `_` 把剩余部分当作密码（隐藏分组）。
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Group {
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub channel: Vec<Channel>,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub name: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub pass: String,
}

impl Group {
    /// TV `Group(String, boolean)`：名字含 `_` 时始终去掉后缀，`pass` 为真则不再把后缀当密码；
    /// 去掉后缀后名字为空时用默认分组名「直播」。
    #[must_use]
    pub fn new(name: &str, pass: bool) -> Self {
        let mut group = Self::default();
        if let Some((head, tail)) = name.split_once('_') {
            group.name = head.to_owned();
            if !pass {
                group.pass = tail.to_owned();
            }
        } else {
            group.name = name.to_owned();
        }
        if group.name.is_empty() {
            group.name = "直播".to_owned();
        }
        group
    }

    #[must_use]
    pub fn is_hidden(&self) -> bool {
        !self.pass.is_empty()
    }

    /// TV `Group.find(Channel)`：按 `same_as` 合并 URL。
    pub fn find_channel(&mut self, mut channel: Channel) -> &mut Channel {
        if let Some(index) = self.channel.iter().position(|item| item.same_as(&channel)) {
            let existing = &mut self.channel[index];
            existing.urls.append(&mut channel.urls);
            existing
        } else {
            self.channel.push(channel);
            self.channel.last_mut().expect("just pushed")
        }
    }
}

/// 直播源；字段与 TV `bean/Live` 对齐，`groups` 顺序即播放列表顺序。
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Live {
    #[serde(skip_serializing_if = "String::is_empty")]
    pub name: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub url: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub api: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub ext: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub jar: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub click: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub logo: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub epg: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub ua: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub origin: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub referer: String,
    #[serde(rename = "timeZone", skip_serializing_if = "String::is_empty")]
    pub time_zone: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub keep: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub timeout: Option<i32>,
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub header: BTreeMap<String, String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub catchup: Option<Catchup>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub core: Option<serde_json::Value>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub groups: Vec<Group>,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub boot: bool,
    #[serde(skip)]
    pub pass: bool,
}

impl Live {
    /// TV `Live.isEmpty`：只看名字。
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.name.is_empty()
    }

    /// TV `Live.getHeaders`：`ua`/`origin`/`referer` 覆盖同名的 `header` 项。
    #[must_use]
    pub fn headers(&self) -> BTreeMap<String, String> {
        let mut headers = self.header.clone();
        if !self.ua.is_empty() {
            headers.insert("User-Agent".to_owned(), self.ua.clone());
        }
        if !self.origin.is_empty() {
            headers.insert("Origin".to_owned(), self.origin.clone());
        }
        if !self.referer.is_empty() {
            headers.insert("Referer".to_owned(), self.referer.clone());
        }
        headers
    }

    /// TV `Live.sync`：数据库里的开关与追看位置覆盖配置默认值。
    pub fn sync_from(&mut self, saved: &Self) {
        self.boot = saved.boot;
        self.pass = saved.pass;
        if !saved.keep.is_empty() {
            self.keep.clone_from(&saved.keep);
        }
    }

    /// 按名字找分组，找不到就追加；与 TV `Live.find` 相同。
    pub fn find_group(&mut self, group: Group) -> &mut Group {
        if let Some(index) = self.groups.iter().position(|item| item.name == group.name) {
            &mut self.groups[index]
        } else {
            self.groups.push(group);
            self.groups.last_mut().expect("just pushed")
        }
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, reason = "测试断言用 unwrap 失败即失败")]

    use super::*;

    #[test]
    fn catchup_formats_timestamp_and_utc_tokens() {
        let catchup = Catchup {
            source: "?start={utc:1}&end={utcend:2}&b={(b)yyyyMMddHHmmss|UTC}&e={(e)timestamp}"
                .to_owned(),
            ..Catchup::default()
        };
        let start = 1_704_067_200_000;
        let end = start + 3_600_000;
        assert_eq!(
            catchup.format("http://x/live.m3u8", start, end),
            "http://x/live.m3u8?start=1704067200&end=1704070800&b=20240101000000&e=1704070800"
        );
    }

    #[test]
    fn catchup_default_type_ignores_the_live_url() {
        let catchup = Catchup {
            kind: "default".to_owned(),
            source: "http://catchup/{utc:1}".to_owned(),
            ..Catchup::default()
        };
        assert_eq!(
            catchup.format("http://live", 1_000, 2_000),
            "http://catchup/1"
        );
    }

    #[test]
    fn catchup_append_replace_supports_regex_groups() {
        let catchup = Catchup {
            kind: "append".to_owned(),
            source: "?playseek={utc:1}".to_owned(),
            replace: r"/PLTV/(\d+),/TVOD/$1".to_owned(),
            ..Catchup::default()
        };
        assert_eq!(
            catchup.format("http://x/PLTV/123.m3u8?token=a", 5_000, 9_000),
            "http://x/TVOD/123.m3u8?token=a&playseek=5"
        );
    }

    #[test]
    fn catchup_append_replace_falls_back_to_literal_for_invalid_regex() {
        let catchup = Catchup {
            kind: "append".to_owned(),
            source: "?playseek={utc:1}".to_owned(),
            replace: "[,/TVOD/".to_owned(),
            ..Catchup::default()
        };
        assert_eq!(
            catchup.format("http://x/[1].m3u8?token=a", 5_000, 9_000),
            "http://x//TVOD/1].m3u8?token=a&playseek=5"
        );
    }

    #[test]
    fn catchup_append_replaces_the_pattern_and_switches_to_an_ampersand() {
        let catchup = Catchup {
            kind: "append".to_owned(),
            source: "?playseek={utc:1}".to_owned(),
            replace: "/PLTV/,/TVOD/".to_owned(),
            ..Catchup::default()
        };
        assert_eq!(
            catchup.format("http://x/PLTV/1.m3u8?token=a", 5_000, 9_000),
            "http://x/TVOD/1.m3u8?token=a&playseek=5"
        );
    }
    #[test]
    fn pltv_preset_and_match_follow_tv() {
        let pltv = Catchup::pltv();
        assert_eq!(pltv.kind, "append");
        assert_eq!(pltv.days, "7");
        assert_eq!(pltv.regex, "/PLTV/");
        assert_eq!(
            pltv.source,
            "?playseek=${(b)yyyyMMddHHmmss}-${(e)yyyyMMddHHmmss}"
        );
        assert_eq!(pltv.replace, "/PLTV/,/TVOD/");
        assert!(pltv.matches("http://x/PLTV/1.m3u8"));
        assert!(!pltv.matches("http://x/live.m3u8"));
        let regex = Catchup {
            regex: r"^http://x/(a|b)/".to_owned(),
            ..Catchup::default()
        };
        assert!(regex.matches("http://x/b/1.m3u8"));
        assert!(!regex.matches("http://x/c/1.m3u8"));
        assert!(Catchup::default().matches("anything"));
        let invalid = Catchup {
            regex: "[".to_owned(),
            ..Catchup::default()
        };
        assert!(invalid.matches("http://x/[1]"));
        assert!(!invalid.matches("http://x/1"));
    }
}

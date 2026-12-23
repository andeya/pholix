//! TV `api/parser/LiveParser` 的 M3U/TXT 解析。
//!
//! 不做网络请求、`Auth`、翻译与 URL 改写；这些由调用方在拿到文本前后处理。

use std::collections::BTreeMap;

use crate::model::{Catchup, Channel, Group, Live};

const MPD: &str = "application/dash+xml";
const M3U8: &str = "application/x-mpegURL";

/// 判断文本是否 M3U：任一含 `#EXTM3U` 且不含 `#genre#` 的行。
#[must_use]
pub fn is_m3u(text: &str) -> bool {
    text.lines()
        .any(|line| line.contains("#EXTM3U") && !line.contains("#genre#"))
}

/// 解析播放列表文本；分组已存在时保持原样，与 TV 的短路一致。
pub fn parse(live: &mut Live, text: &str) {
    if !live.groups.is_empty() {
        return;
    }
    let normalized = text.replace("\r\n", "\n").replace('\r', "");
    if is_m3u(&normalized) {
        parse_m3u(live, &normalized);
    } else {
        parse_txt(live, &normalized);
    }
    apply(live);
}

/// TV `LiveParser.start`：直播源地址返回 JSON 分组数组时按 `Group.arrayFrom` 解析，否则走 M3U/TXT。
pub fn parse_source(live: &mut Live, text: &str) {
    if !live.groups.is_empty() {
        return;
    }
    if text.trim_start().starts_with('[')
        && let Ok(groups) = serde_json::from_str::<Vec<Group>>(text)
    {
        live.groups = groups;
        apply(live);
        return;
    }
    parse(live, text);
}

/// TV `apply`：补编号并按顺序编号，再把直播源的默认请求头与模板继承到频道。
fn apply(live: &mut Live) {
    let defaults = Live {
        ua: live.ua.clone(),
        click: live.click.clone(),
        header: live.header.clone(),
        origin: live.origin.clone(),
        referer: live.referer.clone(),
        catchup: live.catchup.clone(),
        epg: live.epg.clone(),
        logo: live.logo.clone(),
        ..Live::default()
    };
    let mut number = 0;
    for group in &mut live.groups {
        for channel in &mut group.channel {
            if channel.number.is_empty() {
                number += 1;
                channel.assign_number(number);
            }
            channel.inherit_from(&defaults);
        }
    }
}

fn extract_attr(line: &str, key: &str) -> String {
    let needle = format!("{key}=\"");
    if let Some(start) = line.find(&needle) {
        let rest = &line[start + needle.len()..];
        if let Some(end) = rest.find('"') {
            return rest[..end].trim().to_owned();
        }
    }
    // TV 对 tvg-url / url-tvg 还有无引号兜底。
    let needle = format!("{key}=");
    let Some(start) = line.find(&needle) else {
        return String::new();
    };
    let rest = &line[start + needle.len()..];
    rest.split([' ', '"'])
        .next()
        .unwrap_or_default()
        .trim()
        .to_owned()
}

fn extract_keyword(line: &str, keys: &[&str]) -> String {
    for part in line.split(' ') {
        for key in keys {
            if part.contains(key)
                && let Some((_, value)) = part.split_once('=')
            {
                return value.replace('"', "");
            }
        }
    }
    String::new()
}

fn parse_m3u(live: &mut Live, text: &str) {
    let mut setting = Setting::default();
    let mut playlist = Catchup::default();
    let mut current: Option<(usize, usize)> = None;
    for line in text.split('\n') {
        if setting.find(line) {
            setting.check(line);
        } else if line.starts_with("#EXTM3U") {
            playlist.kind = extract_attr(line, "catchup");
            playlist.source = extract_attr(line, "catchup-source");
            playlist.replace = extract_attr(line, "catchup-replace");
            if live.epg.is_empty() {
                let epg = extract_attr(line, "tvg-url");
                let epg = if epg.is_empty() {
                    extract_attr(line, "url-tvg")
                } else {
                    epg
                };
                let epg = if epg.is_empty() {
                    extract_keyword(line, &["tvg-url=", "url-tvg="])
                } else {
                    epg.replace('"', "")
                };
                live.epg = epg;
            }
        } else if line.starts_with("#EXTINF:") {
            let group = Group::new(&extract_attr(line, "group-title"), live.pass);
            let name = line.rsplit_once(',').map_or("", |(_, name)| name.trim());
            let unknown = Catchup {
                kind: extract_attr(line, "catchup"),
                source: extract_attr(line, "catchup-source"),
                replace: extract_attr(line, "catchup-replace"),
                ..Catchup::default()
            };
            let channel = Channel {
                name: name.to_owned(),
                ua: extract_attr(line, "http-user-agent"),
                tvg_name: extract_attr(line, "tvg-name"),
                number: extract_attr(line, "tvg-chno"),
                logo: extract_attr(line, "tvg-logo"),
                tvg_id: extract_attr(line, "tvg-id"),
                catchup: Catchup::decide(unknown, playlist.clone()),
                ..Channel::default()
            };
            let group = live.find_group(group);
            group.channel.push(channel);
            let group_index = live.groups.len() - 1;
            let channel_index = live.groups[group_index].channel.len() - 1;
            current = Some((group_index, channel_index));
        } else if !line.starts_with('#') && line.contains("://") {
            let (url, header) = split_url(line);
            if let Some(header) = header {
                setting.headers(&header);
            }
            if let Some((group, channel)) = current {
                let target = &mut live.groups[group].channel[channel];
                target.urls.push(url);
                setting.copy(target);
            }
            setting.clear();
        }
    }
}

fn parse_txt(live: &mut Live, text: &str) {
    let mut setting = Setting::default();
    for line in text.split('\n') {
        let split: Vec<&str> = line.splitn(2, ',').collect();
        if setting.find(line) {
            setting.check(line);
        }
        if line.contains("#genre#") {
            setting.clear();
            live.groups.push(Group::new(split[0], live.pass));
        }
        if split.len() > 1 && live.groups.is_empty() {
            live.groups.push(Group::new("直播", live.pass));
        }
        if split.len() > 1 && split[1].contains("://") {
            let Some(group) = live.groups.last_mut() else {
                continue;
            };
            let channel = group.find_channel(Channel {
                name: split[0].to_owned(),
                ..Channel::default()
            });
            for url in split[1].split('#') {
                let (url, header) = split_url(url);
                if let Some(header) = header {
                    setting.headers(&header);
                }
                channel.urls.push(url);
                setting.copy(channel);
            }
        }
    }
}

/// `url|Header=Value&...`；第二个 `|` 起忽略，与 TV `split("\\|", 2)` 一致。
fn split_url(line: &str) -> (String, Option<String>) {
    let mut parts = line.splitn(2, '|');
    let url = parts.next().unwrap_or_default().trim().to_owned();
    (url, parts.next().map(str::to_owned))
}

#[derive(Debug, Default)]
struct Setting {
    ua: Option<String>,
    key: Option<String>,
    kind: Option<String>,
    click: Option<String>,
    format: Option<String>,
    origin: Option<String>,
    referer: Option<String>,
    parse: Option<i32>,
    force_key: bool,
    header: BTreeMap<String, String>,
    drm_header: BTreeMap<String, String>,
}

impl Setting {
    fn find(&self, line: &str) -> bool {
        [
            "ua",
            "parse",
            "click",
            "header",
            "format",
            "origin",
            "referer",
            "forceKey",
            "#EXTHTTP:",
            "#EXTVLCOPT:",
            "#KODIPROP:",
        ]
        .iter()
        .any(|prefix| line.starts_with(prefix))
    }

    fn check(&mut self, line: &str) {
        if line.starts_with("ua") {
            self.ua(line);
        } else if line.starts_with("parse") {
            self.parse(line);
        } else if line.starts_with("click") {
            self.click(line);
        } else if line.starts_with("header") || line.starts_with("#EXTHTTP:") {
            self.header(line);
        } else if line.starts_with("format") {
            self.format(line);
        } else if line.starts_with("origin") {
            self.origin(line);
        } else if line.starts_with("referer") {
            self.referer(line);
        } else if line.starts_with("forceKey") {
            self.force_key = line
                .split("forceKey=")
                .nth(1)
                .is_some_and(|value| value.trim().eq_ignore_ascii_case("true"));
        } else if line.starts_with("#EXTVLCOPT:http-cookie") {
            if let Some(value) = value_after_ci(line, "cookie=") {
                self.put_header("Cookie", value);
            }
        } else if line.starts_with("#EXTVLCOPT:http-origin") {
            self.origin = value_after_ci(line, "origin=");
        } else if line.starts_with("#EXTVLCOPT:http-user-agent") {
            self.ua = value_after_ci(line, "user-agent=");
        } else if line.starts_with("#EXTVLCOPT:http-referrer") {
            self.referer = value_after_ci(line, "referrer=");
        } else if line.starts_with("#KODIPROP:inputstream.adaptive.license_key") {
            self.key(line);
        } else if line.starts_with("#KODIPROP:inputstream.adaptive.license_type") {
            self.kind = value_after_ci(line, "license_type=");
        } else if line.starts_with("#KODIPROP:inputstream.adaptive.drm_legacy") {
            self.drm_legacy(line);
        } else if line.starts_with("#KODIPROP:inputstream.adaptive.manifest_type") {
            if let Some(value) = value_after_ci(line, "manifest_type=") {
                self.format = Some(normalize_format(&value));
            }
        } else if (line.starts_with("#KODIPROP:inputstream.adaptive.stream_headers")
            || line.starts_with("#KODIPROP:inputstream.adaptive.common_headers"))
            && let Some(value) = value_after_ci(line, "headers=")
        {
            for pair in value.split(['&', '|']) {
                self.put_pair(pair);
            }
        }
    }

    fn copy(&self, channel: &mut Channel) {
        if let Some(ua) = &self.ua {
            channel.ua.clone_from(ua);
        }
        if self.parse.is_some() {
            channel.parse = self.parse;
        }
        if let Some(click) = &self.click {
            channel.click.clone_from(click);
        }
        if let Some(format) = &self.format {
            channel.format.clone_from(format);
        }
        if let Some(origin) = &self.origin {
            channel.origin.clone_from(origin);
        }
        if let Some(referer) = &self.referer {
            channel.referer.clone_from(referer);
        }
        if !self.header.is_empty() {
            channel.header.clone_from(&self.header);
        }
        if let (Some(key), Some(kind)) = (&self.key, &self.kind) {
            channel.drm = Some(pholix_core::model::Drm {
                key: key.clone(),
                kind: kind.clone(),
                force_key: self.force_key,
                header: self.drm_header.clone(),
            });
        }
    }

    fn clear(&mut self) {
        *self = Self::default();
    }

    fn ua(&mut self, line: &str) {
        self.ua = value_after_ci(line, "user-agent=").or_else(|| value_after_ci(line, "ua="));
    }

    fn parse(&mut self, line: &str) {
        self.parse = line
            .split("parse=")
            .nth(1)
            .and_then(|value| value.trim().parse().ok());
    }

    fn click(&mut self, line: &str) {
        let value = line.split("click=").nth(1).unwrap_or_default().trim();
        if !value.is_empty() {
            self.click = Some(value.to_owned());
        }
    }

    fn format(&mut self, line: &str) {
        if let Some(value) =
            value_after_ci(line, "format=").or_else(|| value_after_ci(line, "manifest_type="))
        {
            self.format = Some(normalize_format(&value));
        }
    }

    fn origin(&mut self, line: &str) {
        self.origin = value_after_ci(line, "origin=");
    }

    fn referer(&mut self, line: &str) {
        self.referer =
            value_after_ci(line, "referer=").or_else(|| value_after_ci(line, "referrer="));
    }

    fn key(&mut self, line: &str) {
        let raw = line.split("license_key=").nth(1).unwrap_or(line).trim();
        if raw.starts_with("http") {
            let (key, headers) = raw
                .split_once('|')
                .map_or((raw, None), |(key, rest)| (key.trim(), Some(rest)));
            if let Some(headers) = headers {
                self.drm_headers(headers);
            }
            self.key = Some(key.to_owned());
        } else {
            // TV 在 localKey 里用 ClearKey 归一；这里保留原始字符串，UUID 归一留给播放层。
            self.key = Some(raw.to_owned());
        }
    }

    fn drm_legacy(&mut self, line: &str) {
        let raw = line.split("drm_legacy=").nth(1).unwrap_or_default().trim();
        if let Some((kind, key)) = raw.split_once('|') {
            let kind = kind.trim();
            self.kind = Some(
                kind.split("license_type=")
                    .nth(1)
                    .map_or(kind, str::trim)
                    .to_owned(),
            );
            self.key(key.trim());
        } else {
            self.kind = None;
            self.key = None;
        }
    }

    fn drm_headers(&mut self, line: &str) {
        if line.contains('|') {
            for text in line.split('|') {
                self.drm_headers(text);
            }
            return;
        }
        for pair in line.trim().split('&') {
            let Some((key, value)) = pair.split_once('=') else {
                continue;
            };
            let key = key.trim().trim_matches('"');
            let value = value.trim().trim_matches('"');
            match key {
                "drmScheme" => self.kind = Some(value.to_owned()),
                "drmLicense" => self.key = Some(value.to_owned()),
                _ if !key.is_empty() => {
                    self.drm_header.insert(key.to_owned(), value.to_owned());
                }
                _ => {}
            }
        }
    }

    fn header(&mut self, line: &str) {
        let json = line
            .split("#EXTHTTP:")
            .nth(1)
            .or_else(|| line.split("header=").nth(1))
            .unwrap_or_default()
            .trim();
        if let Ok(map) = serde_json::from_str::<BTreeMap<String, String>>(json) {
            self.header.extend(map);
        }
    }

    fn headers(&mut self, header: &str) {
        for pair in header.split(['&', '|']) {
            self.put_pair(pair);
        }
    }

    fn put_pair(&mut self, pair: &str) {
        let Some((key, value)) = pair.split_once('=') else {
            return;
        };
        let key = key.trim().trim_matches('"');
        let value = value.trim().trim_matches('"');
        if key.is_empty() {
            return;
        }
        match key {
            "drmScheme" => self.kind = Some(value.to_owned()),
            "drmLicense" => self.key = Some(value.to_owned()),
            _ => {
                self.header.insert(key.to_owned(), value.to_owned());
            }
        }
    }

    fn put_header(&mut self, key: &str, value: String) {
        if !value.is_empty() {
            self.header.insert(key.to_owned(), value);
        }
    }
}

fn value_after_ci(line: &str, key: &str) -> Option<String> {
    let lower = line.to_ascii_lowercase();
    let start = lower.find(&key.to_ascii_lowercase())?;
    let value = line[start + key.len()..]
        .trim()
        .trim_matches('"')
        .split_whitespace()
        .next()
        .unwrap_or_default();
    (!value.is_empty()).then(|| value.to_owned())
}

fn normalize_format(value: &str) -> String {
    match value {
        "mpd" | "dash" | MPD => MPD.to_owned(),
        "hls" | M3U8 => M3U8.to_owned(),
        other => other.to_owned(),
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, reason = "测试断言用 unwrap 失败即失败")]

    use super::*;

    #[test]
    fn detects_m3u_but_not_genre_lists() {
        assert!(is_m3u("#EXTM3U\n#EXTINF:-1,A\nhttp://a"));
        assert!(!is_m3u("#EXTM3U #genre#\nA,http://a"));
        assert!(!is_m3u("分组,#genre#\nA,http://a"));
    }

    #[test]
    fn txt_groups_channels_urls_and_headers() {
        let mut live = Live::default();
        parse(
            &mut live,
            "央视,#genre#\nCCTV1,http://a|UA=foo#http://b\nCCTV2,http://c\n卫视,#genre#\n湖南,http://d\n",
        );
        assert_eq!(live.groups.len(), 2);
        assert_eq!(live.groups[0].name, "央视");
        assert_eq!(live.groups[0].channel.len(), 2);
        assert_eq!(live.groups[0].channel[0].urls, ["http://a", "http://b"]);
        assert_eq!(live.groups[0].channel[0].number, "001");
        assert_eq!(live.groups[0].channel[1].number, "002");
        assert_eq!(live.groups[1].channel[0].number, "003");
    }

    #[test]
    fn txt_applies_header_lines_to_the_next_channel() {
        let mut live = Live::default();
        parse(
            &mut live,
            "#genre#\nA,http://a\n#EXTVLCOPT:http-user-agent=Foo\nB,http://b\n",
        );
        assert_eq!(live.groups[0].channel[1].ua, "Foo");
    }

    #[test]
    fn source_accepts_json_group_arrays() {
        let mut live = Live {
            ua: "LiveUA".to_owned(),
            ..Live::default()
        };
        parse_source(
            &mut live,
            r#"[
                {"name":"央视","channel":[
                    {"name":"CCTV1","urls":["http://a","http://b"]},
                    {"name":"CCTV2","urls":["http://c"],"tvgId":"c2"}
                ]},
                {"name":"卫视","pass":"1234","channel":[{"name":"湖南","urls":["http://d"]}]}
            ]"#,
        );
        assert_eq!(live.groups.len(), 2);
        assert_eq!(live.groups[0].name, "央视");
        assert_eq!(live.groups[0].channel.len(), 2);
        assert_eq!(live.groups[0].channel[0].urls, ["http://a", "http://b"]);
        assert_eq!(live.groups[0].channel[0].number, "001");
        assert_eq!(live.groups[0].channel[0].ua, "LiveUA");
        assert_eq!(live.groups[0].channel[1].number, "002");
        assert_eq!(live.groups[0].channel[1].tvg_id, "c2");
        assert!(live.groups[1].is_hidden());
        assert_eq!(live.groups[1].channel[0].number, "003");
    }

    #[test]
    fn m3u_reads_attributes_catchup_and_epg() {
        let mut live = Live::default();
        parse(
            &mut live,
            "#EXTM3U url-tvg=\"http://epg\" catchup=\"append\" catchup-source=\"?playseek=${(b)yyyyMMddHHmmss}\"\n\
             #EXTINF:-1 tvg-id=\"c1\" tvg-name=\"CCTV1\" tvg-chno=\"7\" tvg-logo=\"http://logo\" group-title=\"央视\",CCTV-1\n\
             #EXTVLCOPT:http-user-agent=UA\n\
             http://a|Referer=http://ref\n",
        );
        assert_eq!(live.epg, "http://epg");
        let channel = &live.groups[0].channel[0];
        assert_eq!(channel.name, "CCTV-1");
        assert_eq!(channel.tvg_id, "c1");
        assert_eq!(channel.number, "7");
        assert_eq!(channel.logo, "http://logo");
        assert_eq!(channel.header.get("Referer").unwrap(), "http://ref");
        assert_eq!(channel.ua, "UA");
        assert!(channel.catchup.as_ref().is_some_and(|c| c.kind == "append"));
    }

    #[test]
    fn group_underscore_is_a_password_unless_pass_is_set() {
        let hidden = Group::new("央视_1234", false);
        assert_eq!(hidden.name, "央视");
        assert_eq!(hidden.pass, "1234");
        assert!(hidden.is_hidden());
        let visible = Group::new("央视_1234", true);
        assert_eq!(visible.name, "央视");
        assert!(visible.pass.is_empty());
        assert!(!visible.is_hidden());
        assert_eq!(Group::new("", false).name, "直播");
        assert_eq!(Group::new("_1234", false).name, "直播");
        assert_eq!(Group::new("_1234", false).pass, "1234");
    }

    #[test]
    fn m3u_and_txt_use_the_default_group_for_empty_names() {
        let mut m3u = Live::default();
        parse(&mut m3u, "#EXTM3U\n#EXTINF:-1,A\nhttp://a\n");
        assert_eq!(m3u.groups[0].name, "直播");
        let mut txt = Live::default();
        parse(&mut txt, ",http://a\n");
        assert_eq!(txt.groups[0].name, "直播");
    }

    #[test]
    fn channels_inherit_live_defaults_and_expand_templates() {
        let mut live = Live {
            ua: "LiveUA".to_owned(),
            origin: "https://origin.example".to_owned(),
            referer: "https://ref.example".to_owned(),
            click: "click".to_owned(),
            header: BTreeMap::from([("X-Live".to_owned(), "1".to_owned())]),
            catchup: Some(Catchup {
                kind: "append".to_owned(),
                source: "?start={utc:1}".to_owned(),
                ..Catchup::default()
            }),
            epg: "http://epg.example/{id}/{name}.xml".to_owned(),
            logo: "http://logo.example/{id}/{name}/{logo}.png".to_owned(),
            ..Live::default()
        };
        parse(
            &mut live,
            "#EXTM3U\n#EXTINF:-1 tvg-id=\"c1\" tvg-name=\"CCTV1\" tvg-logo=\"own.png\",CCTV-1\nhttp://a\n",
        );
        let channel = &live.groups[0].channel[0];
        assert_eq!(channel.ua, "LiveUA");
        assert_eq!(channel.origin, "https://origin.example");
        assert_eq!(channel.referer, "https://ref.example");
        assert_eq!(channel.click, "click");
        assert_eq!(channel.header.get("X-Live").map(String::as_str), Some("1"));
        assert!(channel.catchup.as_ref().is_some_and(|c| c.kind == "append"));
        assert_eq!(channel.epg, "http://epg.example/c1/CCTV1.xml");
        assert_eq!(channel.logo, "http://logo.example/c1/CCTV1/own.png.png");
    }

    #[test]
    fn kodiprop_drm_license_and_legacy_fill_channel_drm() {
        let mut live = Live::default();
        parse(
            &mut live,
            "#EXTM3U\n\
forceKey=true\n\
#KODIPROP:inputstream.adaptive.license_type=com.widevine.alpha\n\
#KODIPROP:inputstream.adaptive.license_key=https://license.example/key|X-Drm=1\n\
#KODIPROP:inputstream.adaptive.stream_headers=drmScheme=override&X-Stream=3\n\
#EXTINF:-1,HTTP DRM\n\
http://a.m3u8\n\
#EXTINF:-1,Legacy DRM\n\
#KODIPROP:inputstream.adaptive.drm_legacy=clearkey|https://license.example/legacy|X-Legacy=2\n\
http://b.m3u8\n",
        );
        let first = &live.groups[0].channel[0];
        let drm = first.drm.as_ref().unwrap();
        assert_eq!(drm.key, "https://license.example/key");
        assert_eq!(drm.kind, "override");
        assert!(drm.force_key);
        assert_eq!(drm.header.get("X-Drm").map(String::as_str), Some("1"));
        assert_eq!(first.header.get("X-Stream").map(String::as_str), Some("3"));
        let second = &live.groups[0].channel[1];
        let drm = second.drm.as_ref().unwrap();
        assert_eq!(drm.key, "https://license.example/legacy");
        assert_eq!(drm.kind, "clearkey");
        assert_eq!(drm.header.get("X-Legacy").map(String::as_str), Some("2"));
    }

    #[test]
    fn channel_json_keeps_timeshift_and_drm() {
        let channel: Channel = serde_json::from_str(
            r#"{"name":"C1","timeshift":{"url":"http://t/{time}","start":100,"window":3600},"drm":{"key":"k","type":"t","forceKey":true,"header":{"X":"1"}}}"#,
        )
        .unwrap();
        let timeshift = channel.timeshift.as_ref().unwrap();
        assert_eq!(timeshift.url, "http://t/{time}");
        assert_eq!((timeshift.start, timeshift.window), (100, 3600));
        let drm = channel.drm.as_ref().unwrap();
        assert_eq!((drm.key.as_str(), drm.kind.as_str()), ("k", "t"));
        assert!(drm.force_key);
        assert_eq!(drm.header.get("X").map(String::as_str), Some("1"));
    }

    #[test]
    fn channel_headers_merge_ua_origin_referer_over_header_map() {
        let channel = Channel {
            header: BTreeMap::from([
                ("Referer".to_owned(), "https://old".to_owned()),
                ("X-Test".to_owned(), "1".to_owned()),
            ]),
            ua: "UA".to_owned(),
            origin: "https://origin".to_owned(),
            referer: "https://ref".to_owned(),
            ..Channel::default()
        };
        let headers = channel.headers();
        assert_eq!(headers.get("User-Agent").map(String::as_str), Some("UA"));
        assert_eq!(
            headers.get("Origin").map(String::as_str),
            Some("https://origin")
        );
        assert_eq!(
            headers.get("Referer").map(String::as_str),
            Some("https://ref")
        );
        assert_eq!(headers.get("X-Test").map(String::as_str), Some("1"));
    }

    #[test]
    fn existing_groups_are_not_reparsed() {
        let mut live = Live {
            groups: vec![Group::new("keep", false)],
            ..Live::default()
        };
        parse(&mut live, "新,#genre#\nA,http://a\n");
        assert_eq!(live.groups.len(), 1);
        assert!(live.groups[0].channel.is_empty());
    }
}

//! XMLTV 节目单：`<tv>` 下的 `channel`/`icon`/`programme`。
//!
//! 只解析 `EpgParser` 用到的字段：频道 id、显示名、台标，以及节目的
//! 标题/起止时间。时区缺失时按调用方给的默认偏移解释；缺 `stop` 的节目
//! 直接丢弃，与 TV 里结束时间未知的节目一致。

use chrono::{FixedOffset, NaiveDateTime, TimeZone};
use quick_xml::Reader;
use quick_xml::events::Event;

/// 一条节目；时间是 Unix 毫秒。
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Program {
    pub title: String,
    pub start_ms: i64,
    pub end_ms: i64,
}

/// 一个 XMLTV 频道。
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct EpgChannel {
    pub id: String,
    pub display_names: Vec<String>,
    pub icon: String,
    /// 按开始时间排序。
    pub programs: Vec<Program>,
}

/// 解析 XMLTV；根节点不是 `tv` 或 XML 有误返回 `None`。
///
/// `default_offset_minutes` 用于没有时区后缀的时间（东八区传 480）。
#[must_use]
pub fn parse(xml: &str, default_offset_minutes: i32) -> Option<Vec<EpgChannel>> {
    let offset = FixedOffset::east_opt(default_offset_minutes.checked_mul(60)?)?;
    let mut reader = Reader::from_str(xml);
    reader.config_mut().trim_text(true);
    let mut channels: Vec<EpgChannel> = Vec::new();
    let mut current: Option<usize> = None;
    let mut programme: Option<Pending> = None;
    let mut capture: Option<&'static str> = None;
    let mut root = false;
    loop {
        match reader.read_event() {
            Ok(Event::Start(tag)) => {
                let name = String::from_utf8_lossy(tag.name().as_ref()).into_owned();
                match name.as_str() {
                    "tv" => root = true,
                    "channel" => {
                        channels.push(EpgChannel {
                            id: attribute(&tag, b"id").unwrap_or_default(),
                            ..EpgChannel::default()
                        });
                        current = Some(channels.len() - 1);
                    }
                    "display-name" => capture = Some("display-name"),
                    "programme" => {
                        programme = Some(Pending {
                            index: current.unwrap_or(0),
                            start: attribute(&tag, b"start").unwrap_or_default(),
                            stop: attribute(&tag, b"stop").unwrap_or_default(),
                            title: String::new(),
                        });
                    }
                    "title" => capture = Some("title"),
                    "icon" => {
                        if let (Some(index), Some(src)) = (
                            current,
                            attribute(&tag, b"src").filter(|src| !src.is_empty()),
                        ) && channels[index].icon.is_empty()
                        {
                            channels[index].icon = src;
                        }
                    }
                    _ => {}
                }
            }
            Ok(Event::Empty(tag)) => {
                if tag.name().as_ref() == b"channel" {
                    channels.push(EpgChannel {
                        id: attribute(&tag, b"id").unwrap_or_default(),
                        ..EpgChannel::default()
                    });
                } else if tag.name().as_ref() == b"icon"
                    && let (Some(index), Some(src)) = (
                        current,
                        attribute(&tag, b"src").filter(|src| !src.is_empty()),
                    )
                    && channels[index].icon.is_empty()
                {
                    channels[index].icon = src;
                }
            }
            Ok(Event::Text(text)) => {
                let value = text
                    .unescape()
                    .map_or_else(|_| String::new(), |text| text.into_owned());
                match capture {
                    Some("display-name") => {
                        if let Some(channel) = current.and_then(|index| channels.get_mut(index))
                            && !value.is_empty()
                        {
                            channel.display_names.push(value);
                        }
                    }
                    Some("title") => {
                        if let Some(pending) = programme.as_mut() {
                            pending.title.push_str(&value);
                        }
                    }
                    _ => {}
                }
            }
            Ok(Event::End(tag)) => match tag.name().as_ref() {
                b"channel" => current = None,
                b"display-name" | b"title" => capture = None,
                b"programme" => {
                    if let Some(pending) = programme.take()
                        && let Some(start_ms) = parse_time(&pending.start, offset)
                        && let Some(end_ms) = parse_stop(&pending.stop, offset)
                        && end_ms > start_ms
                        && let Some(channel) = channels.get_mut(pending.index)
                    {
                        channel.programs.push(Program {
                            title: pending.title,
                            start_ms,
                            end_ms,
                        });
                    }
                }
                _ => {}
            },
            Ok(Event::Eof) => break,
            Err(_) => return None,
            _ => {}
        }
    }
    if !root {
        return None;
    }
    for channel in &mut channels {
        channel.programs.sort_by_key(|program| program.start_ms);
    }
    Some(channels)
}

/// 解析频道级 EPG 文本：JSON 节目对象或 XMLTV。
///
/// TV `Epg.objectFrom`：能解析成 JSON 对象时按 JSON 处理，否则回退 XMLTV。
#[must_use]
pub fn parse_auto(text: &str, default_offset_minutes: i32) -> Option<Vec<EpgChannel>> {
    if text.trim_start().starts_with('{') {
        parse_json(text, default_offset_minutes)
    } else {
        parse(text, default_offset_minutes)
    }
}

/// 展开 `{date}` 模板为昨天、今天、明天三条地址（TV `LiveApi.loadDatedEpg`）。
#[must_use]
pub fn expand_date_urls(source: &str) -> Vec<String> {
    expand_date_urls_on(source, chrono::Local::now().date_naive())
}

fn expand_date_urls_on(source: &str, today: chrono::NaiveDate) -> Vec<String> {
    let source = source.trim();
    if source.is_empty() {
        return Vec::new();
    }
    if !source.contains("{date}") {
        return vec![source.to_owned()];
    }
    (-1..=1)
        .map(|offset| {
            let date = (today + chrono::Duration::days(offset))
                .format("%Y-%m-%d")
                .to_string();
            source.replace("{date}", &date)
        })
        .collect()
}

/// JSON 节目单：`{ key, date, epg_data: [{ title, start, end }] }`。
fn parse_json(text: &str, default_offset_minutes: i32) -> Option<Vec<EpgChannel>> {
    let offset = FixedOffset::east_opt(default_offset_minutes.checked_mul(60)?)?;
    let value: serde_json::Value = serde_json::from_str(text).ok()?;
    let object = value.as_object()?;
    let date = object
        .get("date")
        .and_then(serde_json::Value::as_str)
        .unwrap_or("")
        .trim();
    let items = object.get("epg_data")?.as_array()?;
    let mut programs = Vec::new();
    for item in items {
        let title = item
            .get("title")
            .and_then(serde_json::Value::as_str)
            .unwrap_or("")
            .to_owned();
        let start_raw = item
            .get("start")
            .and_then(serde_json::Value::as_str)
            .unwrap_or("")
            .trim();
        let end_raw = item
            .get("end")
            .and_then(serde_json::Value::as_str)
            .unwrap_or("")
            .trim();
        let Some(start_ms) = parse_json_time(start_raw, date, offset) else {
            continue;
        };
        let Some(mut end_ms) = parse_json_time(end_raw, date, offset) else {
            continue;
        };
        if end_ms < start_ms && end_raw.len() < 16 {
            end_ms += 86_400_000;
        }
        if end_ms > start_ms {
            programs.push(Program {
                title,
                start_ms,
                end_ms,
            });
        }
    }
    programs.sort_by_key(|program| program.start_ms);
    let key = object
        .get("key")
        .and_then(serde_json::Value::as_str)
        .unwrap_or("")
        .to_owned();
    let display_names = if key.is_empty() {
        Vec::new()
    } else {
        vec![key.clone()]
    };
    Some(vec![EpgChannel {
        id: key,
        display_names,
        icon: String::new(),
        programs,
    }])
}

fn parse_json_time(source: &str, date: &str, offset: FixedOffset) -> Option<i64> {
    if source.is_empty() {
        return None;
    }
    let naive = if let Some(clock) = source.strip_prefix("24:") {
        let base = chrono::NaiveDate::parse_from_str(date, "%Y-%m-%d").ok()?;
        let mut value = base.and_hms_opt(0, 0, 0)?;
        if clock == "00" || clock == "00:00" || clock == "00:00:00" {
            value += chrono::Duration::days(1);
        } else {
            return None;
        }
        value
    } else if source.len() >= 19 {
        NaiveDateTime::parse_from_str(source, "%Y-%m-%d %H:%M:%S").ok()?
    } else if source.len() == 16 {
        NaiveDateTime::parse_from_str(source, "%Y-%m-%d %H:%M").ok()?
    } else {
        if date.is_empty() {
            return None;
        }
        let combined = format!("{date}{source}");
        if combined.len() > 16 {
            NaiveDateTime::parse_from_str(&combined, "%Y-%m-%d%H:%M:%S").ok()?
        } else {
            NaiveDateTime::parse_from_str(&combined, "%Y-%m-%d%H:%M").ok()?
        }
    };
    offset
        .from_local_datetime(&naive)
        .single()
        .map(|value| value.timestamp_millis())
}

/// 当前系统时区相对 UTC 的分钟数；给没有时区后缀的 XMLTV 时间用。
#[must_use]
pub fn local_offset_minutes() -> i32 {
    chrono::Local::now().offset().local_minus_utc() / 60
}

/// 找频道在 `now_ms` 正在播出的节目。
///
/// 匹配顺序：`tvg_id` 等于频道 id；否则频道显示名包含 `tvg_name` 或 `name`。
#[must_use]
pub fn find_channel<'a>(
    channels: &'a [EpgChannel],
    tvg_id: &str,
    tvg_name: &str,
    name: &str,
) -> Option<&'a EpgChannel> {
    channels.iter().find(|channel| {
        (!tvg_id.is_empty() && channel.id == tvg_id)
            || channel
                .display_names
                .iter()
                .any(|display| (!tvg_name.is_empty() && display == tvg_name) || display == name)
    })
}

/// 当前节目；匹配规则见 [`find_channel`]。
#[must_use]
pub fn current_program<'a>(
    channels: &'a [EpgChannel],
    tvg_id: &str,
    tvg_name: &str,
    name: &str,
    now_ms: i64,
) -> Option<&'a Program> {
    find_channel(channels, tvg_id, tvg_name, name)?
        .programs
        .iter()
        .find(|program| program.start_ms <= now_ms && now_ms < program.end_ms)
}

/// 本地时区的 `HH:MM`。
#[must_use]
pub fn format_clock(millis: i64) -> String {
    chrono::DateTime::from_timestamp_millis(millis).map_or_else(String::new, |instant| {
        instant
            .with_timezone(&chrono::Local)
            .format("%H:%M")
            .to_string()
    })
}

/// 本地时刻 `HH:MM:SS`（TV 首页工具栏时钟）。
pub fn format_clock_seconds(millis: i64) -> String {
    chrono::DateTime::from_timestamp_millis(millis).map_or_else(String::new, |instant| {
        instant
            .with_timezone(&chrono::Local)
            .format("%H:%M:%S")
            .to_string()
    })
}

struct Pending {
    index: usize,
    start: String,
    stop: String,
    title: String,
}

fn attribute(tag: &quick_xml::events::BytesStart<'_>, key: &[u8]) -> Option<String> {
    tag.attributes()
        .flatten()
        .find(|attribute| attribute.key.as_ref() == key)
        .map(|attribute| String::from_utf8_lossy(&attribute.value).trim().to_owned())
}

/// `20261222190000 +0800`、`...Z`、`...UTC` 或纯数字。
fn parse_time(source: &str, offset: FixedOffset) -> Option<i64> {
    let source = source.trim();
    let digits: String = source.chars().take_while(char::is_ascii_digit).collect();
    if digits.len() < 8 {
        return None;
    }
    let zone = match source[digits.len()..].trim() {
        "" => offset,
        "Z" | "UTC" | "GMT" => FixedOffset::east_opt(0)?,
        other => parse_offset(other)?,
    };
    // XMLTV 允许省略时/分/秒。
    let mut compact = digits;
    while compact.len() < 14 {
        let padding = match compact.len() {
            8 => "0000",
            10 | 12 => "00",
            _ => return None,
        };
        compact.push_str(padding);
    }
    let naive = NaiveDateTime::parse_from_str(&compact, "%Y%m%d%H%M%S").ok()?;
    zone.from_local_datetime(&naive)
        .single()
        .map(|value| value.timestamp_millis())
}

fn parse_offset(source: &str) -> Option<FixedOffset> {
    let (sign, rest) = match source.as_bytes().first()? {
        b'+' => (1, &source[1..]),
        b'-' => (-1, &source[1..]),
        _ => return None,
    };
    let (hours, minutes) = if let Some((hours, minutes)) = rest.split_once(':') {
        (hours.parse::<i32>().ok()?, minutes.parse::<i32>().ok()?)
    } else {
        let digits = rest.parse::<i32>().ok()?;
        (digits / 100, digits % 100)
    };
    FixedOffset::east_opt(sign * (hours * 3600 + minutes * 60))
}

fn parse_stop(source: &str, offset: FixedOffset) -> Option<i64> {
    if source.trim().is_empty() {
        None
    } else {
        parse_time(source, offset)
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, reason = "测试断言用 unwrap 失败即失败")]

    use super::*;

    const XML: &str = r#"<?xml version="1.0" encoding="UTF-8"?>
<tv>
  <channel id="cctv1"><display-name>CCTV-1</display-name><display-name>央视一套</display-name><icon src="http://logo/1.png"/></channel>
  <channel id="cctv2"><display-name>CCTV-2</display-name></channel>
  <programme start="20261222190000 +0800" stop="20261222193000 +0800" channel="cctv1"><title>新闻联播</title></programme>
  <programme start="20261222193000 +0800" channel="cctv1"><title>焦点访谈</title></programme>
</tv>"#;

    #[test]
    fn parses_channels_icons_and_programmes() {
        let channels = parse(XML, 480).unwrap();
        assert_eq!(channels.len(), 2);
        assert_eq!(channels[0].id, "cctv1");
        assert_eq!(channels[0].display_names, ["CCTV-1", "央视一套"]);
        assert_eq!(channels[0].icon, "http://logo/1.png");
        // 没有 stop 的节目丢弃，与 TV 里“结束时间未知”的节目一致。
        assert_eq!(channels[0].programs.len(), 1);
        assert_eq!(channels[0].programs[0].title, "新闻联播");
        assert_eq!(
            channels[0].programs[0].end_ms - channels[0].programs[0].start_ms,
            30 * 60 * 1000
        );
        assert!(channels[1].programs.is_empty());
    }

    #[test]
    fn missing_zone_uses_default_offset_and_z_means_utc() {
        let xml = r#"<tv><channel id="a"><display-name>A</display-name></channel>
        <programme start="20261222190000" stop="20261222193000" channel="a"><title>A</title></programme>
        <programme start="20261222110000 Z" stop="20261222113000 Z" channel="a"><title>B</title></programme>
        </tv>"#;
        let channels = parse(xml, 480).unwrap();
        let programs = &channels[0].programs;
        assert_eq!(programs.len(), 2);
        assert_eq!(programs[0].start_ms, 1797937200000); // 2026-12-22T11:00Z
        assert_eq!(programs[1].start_ms, 1797937200000);
    }

    #[test]
    fn current_program_matches_by_id_or_display_name() {
        let channels = parse(XML, 480).unwrap();
        let inside = channels[0].programs[0].start_ms + 1;
        assert_eq!(
            current_program(&channels, "cctv1", "", "", inside)
                .map(|program| program.title.as_str()),
            Some("新闻联播")
        );
        assert_eq!(
            current_program(&channels, "", "", "央视一套", inside)
                .map(|program| program.title.as_str()),
            Some("新闻联播")
        );
        assert!(current_program(&channels, "nope", "nope", "nope", inside).is_none());
        assert!(current_program(&channels, "cctv1", "", "", 0).is_none());
    }

    #[test]
    fn accepts_short_timestamps_and_rejects_non_tv_root() {
        let xml = r#"<tv><channel id="a"/><programme start="2026122219" stop="2026122220" channel="a"></programme></tv>"#;
        let channels = parse(xml, 480).unwrap();
        assert_eq!(channels[0].programs.len(), 1);
        assert!(parse("<rss><channel/></rss>", 480).is_none());
    }
}

#[cfg(test)]
mod channel_epg_tests {
    #![allow(clippy::unwrap_used, reason = "测试断言用 unwrap 失败即失败")]

    use super::*;

    #[test]
    fn parse_auto_reads_json_epg_days_with_short_times() {
        let json = r#"{
            "key": "c1",
            "date": "2026-12-24",
            "epg_data": [
                {"title": "晚间新闻", "start": "19:00", "end": "19:30"},
                {"title": "跨天节目", "start": "23:30", "end": "00:30"},
                {"title": "坏数据", "start": "", "end": ""}
            ]
        }"#;
        let channels = parse_auto(json, 480).unwrap();
        assert_eq!(channels.len(), 1);
        assert_eq!(channels[0].id, "c1");
        assert_eq!(channels[0].programs.len(), 2);
        assert_eq!(channels[0].programs[0].title, "晚间新闻");
        assert_eq!(
            channels[0].programs[0].end_ms - channels[0].programs[0].start_ms,
            1_800_000
        );
        assert_eq!(
            channels[0].programs[1].end_ms - channels[0].programs[1].start_ms,
            3_600_000
        );
    }

    #[test]
    fn parse_auto_falls_back_to_xmltv() {
        let xml = "<tv><channel id=\"c1\"><display-name>C1</display-name></channel><programme channel=\"c1\" start=\"20261224190000 +0800\" stop=\"20261224200000 +0800\"><title>新闻</title></programme></tv>";
        let channels = parse_auto(xml, 480).unwrap();
        assert_eq!(channels[0].programs[0].title, "新闻");
    }

    #[test]
    fn date_templates_expand_to_yesterday_today_tomorrow() {
        let today = chrono::NaiveDate::from_ymd_opt(2026, 12, 24).unwrap();
        let urls = expand_date_urls_on("http://epg.example/{date}/guide.xml", today);
        assert_eq!(
            urls,
            [
                "http://epg.example/2026-12-23/guide.xml",
                "http://epg.example/2026-12-24/guide.xml",
                "http://epg.example/2026-12-25/guide.xml"
            ]
        );
        assert_eq!(
            expand_date_urls_on(" http://epg.example/guide.xml ", today),
            ["http://epg.example/guide.xml"]
        );
        assert!(expand_date_urls_on("  ", today).is_empty());
    }
}

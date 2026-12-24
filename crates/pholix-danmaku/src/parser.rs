//! 弹幕载荷解析：腾讯 JSON、优酷 JSON、芒果 JSON、爱奇艺 XML。
//!
//! 载荷字段取自 TV 抓取代码与同协议社区实现；未能拿到 media3 私有
//! `*Parser` 源码，字段名按实际响应固定，未知字段忽略。


use crate::DanmakuError;

use serde_json::Value;

use crate::Entry;

/// 解析腾讯 `barrage/segment` JSON。
///
/// # Errors
/// 正文不是 JSON，或顶层没有 `barrage_list` 数组。
pub fn parse_qq(bytes: &[u8]) -> Result<Vec<Entry>, DanmakuError> {
    let root: Value = serde_json::from_slice(bytes).map_err(|error| error.to_string())?;
    let list = root
        .get("barrage_list")
        .and_then(Value::as_array)
        .or_else(|| root.as_array())
        .ok_or_else(|| "QQ danmaku payload has no barrage_list".to_owned())?;
    let mut entries = Vec::with_capacity(list.len());
    for item in list {
        let Some(content) = item.get("content").and_then(Value::as_str) else {
            continue;
        };
        if content.trim().is_empty() {
            continue;
        }
        let Some(time_ms) = number(item.get("time_offset")) else {
            continue;
        };
        let style = match item.get("content_style") {
            Some(Value::String(text)) => serde_json::from_str::<Value>(text).ok(),
            Some(value) if value.is_object() => Some(value.clone()),
            _ => None,
        };
        let mut entry = Entry {
            time: time_ms / 1000.0,
            mode: 1,
            size: 25.0,
            color: 0x00ff_ffff,
            text: content.to_owned(),
        };
        if let Some(style) = &style {
            if let Some(color) = style
                .get("gradient_colors")
                .and_then(Value::as_array)
                .and_then(|colors| colors.first())
                .and_then(Value::as_str)
                .or_else(|| style.get("color").and_then(Value::as_str))
                && let Some(color) = parse_color(color)
            {
                entry.color = color;
            }
            entry.mode = match style.get("position").and_then(Value::as_i64) {
                Some(2) => 5,
                Some(3) => 4,
                _ => 1,
            };
        }
        entries.push(entry);
    }
    sort(&mut entries);
    Ok(entries)
}

/// 解析芒果 TV `data.items` JSON。
///
/// # Errors
/// 正文不是 JSON，或缺少 `data.items`/数组。
pub fn parse_mgtv(bytes: &[u8]) -> Result<Vec<Entry>, DanmakuError> {
    let root: Value = serde_json::from_slice(bytes).map_err(|error| error.to_string())?;
    let list = root
        .get("data")
        .and_then(|data| data.get("items"))
        .and_then(Value::as_array)
        .or_else(|| root.as_array())
        .ok_or_else(|| "MGTV danmaku payload has no data.items".to_owned())?;
    let mut entries = Vec::with_capacity(list.len());
    for item in list {
        let Some(content) = item.get("content").and_then(Value::as_str) else {
            continue;
        };
        if content.trim().is_empty() {
            continue;
        }
        let Some(time_ms) = number(item.get("time")) else {
            continue;
        };
        entries.push(Entry {
            time: time_ms / 1000.0,
            mode: 1,
            size: 25.0,
            color: 0x00ff_ffff,
            text: content.to_owned(),
        });
    }
    sort(&mut entries);
    Ok(entries)
}

/// 解析优酷 `data.result` 字符串（或完整响应）。
///
/// # Errors
/// JSON 层缺失、`code != 1` 或条目结构非法。
pub fn parse_youku(response: &str) -> Result<Vec<Entry>, DanmakuError> {
    let root: Value = serde_json::from_str(response).map_err(|error| error.to_string())?;
    let root = if let Some(inner) = root
        .get("data")
        .and_then(|data| data.get("result"))
        .and_then(Value::as_str)
    {
        serde_json::from_str::<Value>(inner).map_err(|error| error.to_string())?
    } else {
        root
    };
    let code = root.get("code");
    let success =
        code.and_then(Value::as_i64) == Some(1) || code.and_then(Value::as_str) == Some("1");
    if !success {
        let snippet: String = root.to_string().chars().take(160).collect();
        return Err(DanmakuError::new(format!(
            "Youku danmaku API returned a non-success result: {snippet}"
        )));
    }
    let list = root
        .get("data")
        .and_then(|data| data.get("result"))
        .and_then(Value::as_array)
        .or_else(|| root.get("result").and_then(Value::as_array))
        .ok_or_else(|| "Youku danmaku payload has no data.result".to_owned())?;
    let mut entries = Vec::with_capacity(list.len());
    for item in list {
        let Some(content) = item.get("content").and_then(Value::as_str) else {
            continue;
        };
        if content.trim().is_empty() {
            continue;
        }
        // TV 用 playat（毫秒）；部分响应给 timepoint（秒）。
        let time = number(item.get("playat")).map_or_else(
            || number(item.get("timepoint")).unwrap_or_default(),
            |ms| ms / 1000.0,
        );
        let mut entry = Entry {
            time,
            mode: 1,
            size: 25.0,
            color: 0x00ff_ffff,
            text: content.to_owned(),
        };
        let properties = item.get("propertis").and_then(|value| {
            value
                .as_str()
                .and_then(|text| serde_json::from_str::<Value>(text).ok())
                .or_else(|| Some(value.clone()))
        });
        if let Some(properties) = properties {
            if let Some(color) = properties.get("color").and_then(color_value) {
                entry.color = color;
            }
            entry.mode = match properties.get("pos").and_then(Value::as_i64) {
                Some(1) => 5,
                Some(2) => 4,
                _ => 1,
            };
        }
        entries.push(entry);
    }
    sort(&mut entries);
    Ok(entries)
}

/// 解析爱奇艺 `.br` 解压后的载荷。
///
/// 现行接口是 protobuf：顶层 field 6 为分块，块内 field 2 为条目；
/// 条目 field 2 文本、field 3/6/7 时/分/秒、field 8 十六进制颜色。
/// 旧版 XML（`<bulletInfo>`）仍作为回退。
///
/// # Errors
/// 载荷既不是 protobuf 也没有可解析的 XML。
pub fn parse_iqiyi(bytes: &[u8]) -> Result<Vec<Entry>, DanmakuError> {
    if bytes
        .iter()
        .find(|byte| !byte.is_ascii_whitespace())
        .is_some_and(|byte| *byte == b'<')
    {
        return parse_iqiyi_xml(std::str::from_utf8(bytes).map_err(|error| error.to_string())?);
    }
    let mut entries = Vec::new();
    let mut input = bytes;
    while !input.is_empty() {
        let (field, wire) = field_key(&mut input).ok_or("truncated iQIYI protobuf")?;
        if field == 6 && wire == 2 {
            let chunk = length_delimited(&mut input).ok_or("truncated iQIYI chunk")?;
            parse_iqiyi_chunk(chunk, &mut entries);
        } else {
            skip_field(&mut input, wire).ok_or("unsupported iQIYI wire type")?;
        }
    }
    sort(&mut entries);
    Ok(entries)
}

fn parse_iqiyi_chunk(chunk: &[u8], entries: &mut Vec<Entry>) {
    let mut input = chunk;
    while !input.is_empty() {
        let Some((field, wire)) = field_key(&mut input) else {
            return;
        };
        if field == 2 && wire == 2 {
            if let Some(entry) = length_delimited(&mut input).and_then(iqiyi_entry) {
                entries.push(entry);
            }
        } else if skip_field(&mut input, wire).is_none() {
            return;
        }
    }
}

fn iqiyi_entry(entry: &[u8]) -> Option<Entry> {
    let mut input = entry;
    let mut text = String::new();
    let mut hours = 0_u64;
    let mut minutes = 0_u64;
    let mut seconds = 0_u64;
    let mut color = 0x00ff_ffff;
    while !input.is_empty() {
        let (field, wire) = field_key(&mut input)?;
        if wire != 2 {
            skip_field(&mut input, wire)?;
            continue;
        }
        let value = length_delimited(&mut input)?;
        match field {
            2 => text = String::from_utf8_lossy(value).into_owned(),
            3 if value.len() <= 2 => {
                hours = parse_digits(value).unwrap_or_default();
            }
            6 => minutes = parse_digits(value).unwrap_or_default(),
            7 => seconds = parse_digits(value).unwrap_or_default(),
            8 => color = parse_color(&String::from_utf8_lossy(value)).unwrap_or(color),
            _ => {}
        }
    }
    (!text.trim().is_empty()).then(|| Entry {
        time: (hours * 3600 + minutes * 60 + seconds) as f64,
        mode: 1,
        size: 25.0,
        color,
        text,
    })
}

fn parse_iqiyi_xml(xml: &str) -> Result<Vec<Entry>, DanmakuError> {
    use quick_xml::Reader;
    use quick_xml::events::Event;

    let mut reader = Reader::from_str(xml);
    reader.config_mut().trim_text(true);
    let mut entries = Vec::new();
    let mut content = String::new();
    let mut time: Option<f64> = None;
    let mut color: Option<u32> = None;
    let mut mode = 1;
    let mut current: Vec<u8> = Vec::new();
    loop {
        match reader.read_event().map_err(|error| error.to_string())? {
            Event::Start(tag) => {
                current = tag.name().as_ref().to_vec();
                if tag.name().as_ref() == b"bulletInfo" {
                    content.clear();
                    time = None;
                    color = None;
                    mode = 1;
                }
            }
            Event::Text(value) => {
                let text = value.unescape().map_or_else(
                    |_| String::from_utf8_lossy(&value).into_owned(),
                    |text| text.into_owned(),
                );
                if current == b"content" {
                    content.push_str(&text);
                } else if current == b"showTime" {
                    time = text.trim().parse().ok();
                } else if current == b"color" {
                    color = parse_color(text.trim());
                } else if current == b"position" {
                    mode = match text.trim() {
                        "2" => 5,
                        "3" => 4,
                        _ => 1,
                    };
                }
            }
            Event::End(tag) => {
                current.clear();
                if tag.name().as_ref() == b"bulletInfo"
                    && !content.trim().is_empty()
                    && let Some(time) = time
                {
                    entries.push(Entry {
                        time,
                        mode,
                        size: 25.0,
                        color: color.unwrap_or(0x00ff_ffff),
                        text: std::mem::take(&mut content),
                    });
                }
            }
            Event::Eof => break,
            _ => {}
        }
    }
    sort(&mut entries);
    Ok(entries)
}

fn field_key(input: &mut &[u8]) -> Option<(u64, u8)> {
    let key = read_varint(input)?;
    Some((key >> 3, (key & 0x07) as u8))
}

fn read_varint(input: &mut &[u8]) -> Option<u64> {
    let mut value = 0_u64;
    let mut shift = 0;
    while shift < 64 {
        let (&byte, rest) = input.split_first()?;
        *input = rest;
        value |= u64::from(byte & 0x7f) << shift;
        if byte & 0x80 == 0 {
            return Some(value);
        }
        shift += 7;
    }
    None
}

fn length_delimited<'a>(input: &mut &'a [u8]) -> Option<&'a [u8]> {
    let length = usize::try_from(read_varint(input)?).ok()?;
    if input.len() < length {
        return None;
    }
    let (value, rest) = input.split_at(length);
    *input = rest;
    Some(value)
}

fn skip_field(input: &mut &[u8], wire: u8) -> Option<()> {
    match wire {
        0 => read_varint(input).map(|_| ()),
        1 => input.get(8..).map(|rest| *input = rest),
        2 => length_delimited(input).map(|_| ()),
        5 => input.get(4..).map(|rest| *input = rest),
        _ => None,
    }
}

fn parse_digits(bytes: &[u8]) -> Option<u64> {
    std::str::from_utf8(bytes).ok()?.parse().ok()
}

fn number(value: Option<&Value>) -> Option<f64> {
    match value? {
        Value::Number(number) => number.as_f64(),
        Value::String(text) => text.trim().parse().ok(),
        _ => None,
    }
}

fn color_value(value: &Value) -> Option<u32> {
    match value {
        Value::String(text) => parse_color(text),
        Value::Number(number) => number.as_u64().and_then(|value| u32::try_from(value).ok()),
        _ => None,
    }
}

fn parse_color(text: &str) -> Option<u32> {
    let text = text.trim().trim_start_matches('#');
    if text.is_empty() || text.len() > 6 {
        return None;
    }
    u32::from_str_radix(text, 16).ok()
}

fn sort(entries: &mut [Entry]) {
    entries.sort_by(|left, right| left.time.total_cmp(&right.time));
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, reason = "测试断言用 unwrap 失败即失败")]

    use super::*;

    #[test]
    fn qq_parses_style_position_and_color() {
        let payload = br##"{"barrage_list":[
            {"time_offset":1500,"content":"hello","content_style":"{\"color\":\"#ff0000\",\"position\":2}"},
            {"time_offset":500,"content":"plain","content_style":""},
            {"time_offset":700,"content":"  "}
        ]}"##;
        let entries = parse_qq(payload).unwrap();
        assert_eq!(entries.len(), 2);
        assert_eq!(entries[0].text, "plain");
        assert_eq!(entries[0].color, 0x00ff_ffff);
        assert_eq!(entries[1].time, 1.5);
        assert_eq!(entries[1].mode, 5);
        assert_eq!(entries[1].color, 0xff0000);
    }

    #[test]
    fn mgtv_reads_data_items_and_null_is_an_error() {
        let entries = parse_mgtv(
            br#"{"data":{"items":[{"time":2500,"content":"m"},{"time":500,"content":"n"}]}}"#,
        )
        .unwrap();
        assert_eq!(entries.len(), 2);
        assert_eq!(entries[0].time, 0.5);
        assert!(parse_mgtv(br#"{"data":{"items":null}}"#).is_err());
    }

    #[test]
    fn youku_unwraps_result_and_reads_playat_and_properties() {
        let inner = r#"{"code":1,"data":{"result":[
            {"playat":"12000","content":"youku","propertis":"{\"color\":\"00ff00\",\"pos\":2}"},
            {"playat":3000,"content":"first"}
        ]}}"#;
        let outer = format!(
            r#"{{"data":{{"result":{}}}}}"#,
            serde_json::to_string(inner).unwrap()
        );
        let entries = parse_youku(&outer).unwrap();
        assert_eq!(entries.len(), 2);
        assert_eq!(entries[0].time, 3.0);
        assert_eq!(entries[1].time, 12.0);
        assert_eq!(entries[1].mode, 4);
        assert_eq!(entries[1].color, 0x00ff00);
        assert!(parse_youku(r#"{"code":-1,"data":{"result":[]}}"#).is_err());
    }

    #[test]
    fn iqiyi_protobuf_reads_chunks_and_clock_fields() {
        let payload = [
            0x0a, 0x06, 0x41, 0x30, 0x30, 0x30, 0x30, 0x30, 0x32, 0x1a, 0x0a, 0x01, 0x31, 0x12,
            0x15, 0x12, 0x02, 0x68, 0x69, 0x1a, 0x01, 0x30, 0x32, 0x01, 0x31, 0x3a, 0x01, 0x35,
            0x42, 0x06, 0x66, 0x66, 0x30, 0x30, 0x30, 0x30, 0x3a, 0x01, 0x31,
        ];
        let entries = parse_iqiyi(&payload).unwrap();
        assert_eq!(entries.len(), 1);
        assert_eq!(entries[0].time, 65.0);
        assert_eq!(entries[0].text, "hi");
        assert_eq!(entries[0].color, 0xff0000);
    }

    #[test]
    fn iqiyi_xml_parses_bullet_info() {
        let xml = r#"<root><bulletInfo><content>a</content><showTime>12.5</showTime><color>ffffff</color></bulletInfo>
        <bulletInfo><content>b</content><showTime>1.5</showTime><color>ff0000</color><position>2</position></bulletInfo></root>"#;
        let entries = parse_iqiyi(xml.as_bytes()).unwrap();
        assert_eq!(entries.len(), 2);
        assert_eq!(entries[0].text, "b");
        assert_eq!(entries[0].mode, 5);
        assert_eq!(entries[0].color, 0xff0000);
        assert_eq!(entries[1].time, 12.5);
    }
}

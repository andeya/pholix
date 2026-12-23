//! `application/x-www-form-urlencoded` 查询串/表单解码。

use std::collections::BTreeMap;

/// 解析 `a=b&c=d`；`+` 与 `%XX` 按 UTF-8 解码，非法转义原样保留，同名取后者。
#[must_use]
pub fn parse_query(query: &str) -> BTreeMap<String, String> {
    query
        .split('&')
        .filter(|pair| !pair.is_empty())
        .filter_map(|pair| pair.split_once('='))
        .map(|(name, value)| (decode(name), decode(value)))
        .collect()
}

/// 解码 `%XX` 与 `+`；非法转义原样保留。
#[must_use]
pub fn decode(text: &str) -> String {
    let bytes = text.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut index = 0;
    while index < bytes.len() {
        match bytes[index] {
            b'%' if index + 2 < bytes.len() => {
                let hex = std::str::from_utf8(&bytes[index + 1..index + 3]).ok();
                if let Some(byte) = hex.and_then(|hex| u8::from_str_radix(hex, 16).ok()) {
                    out.push(byte);
                    index += 3;
                } else {
                    out.push(bytes[index]);
                    index += 1;
                }
            }
            b'+' => {
                out.push(b' ');
                index += 1;
            }
            byte => {
                out.push(byte);
                index += 1;
            }
        }
    }
    String::from_utf8_lossy(&out).into_owned()
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, reason = "测试断言用 unwrap 失败即失败")]

    use super::*;

    #[test]
    fn parses_pairs_and_decodes_escapes() {
        let parsed = parse_query("url=https%3A%2F%2Fcdn.test%2Fa.m3u8&title=%E7%94%B5%E5%BD%B1");
        assert_eq!(
            parsed.get("url").map(String::as_str),
            Some("https://cdn.test/a.m3u8")
        );
        assert_eq!(parsed.get("title").map(String::as_str), Some("电影"));
        assert_eq!(
            parse_query("a=1+2&b&c=%zz&d=1&d=2")
                .get("a")
                .map(String::as_str),
            Some("1 2")
        );
        assert!(!parse_query("b").contains_key("b"), "缺少等号的段忽略");
        assert_eq!(
            parse_query("c=%zz").get("c").map(String::as_str),
            Some("%zz")
        );
        assert_eq!(
            parse_query("d=1&d=2").get("d").map(String::as_str),
            Some("2")
        );
    }
}

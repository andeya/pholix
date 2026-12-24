//! TV `thunder/.../XLUtil.java`：迅雷下载库的设备标识与 AppKey 工具。
//!
//! 随机部分通过调用方传入的取样闭包注入，便于测试与宿主替换随机源；
//! `generate_app_key` 复刻 Android `Base64.encode(bytes, 0)`（标准字母表、
//! 每 76 字符换行、末尾换行后 `trim`）。

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;

const MAC_BASE: &str = "ABCDEF0123456";
const IMEI_BASE: &str = "0123456";
const MAC_LENGTH: usize = 12;
const IMEI_LENGTH: usize = 15;
const PEER_SUFFIX: &str = "004V";
const PEER_HEAD_LENGTH: usize = 12;

/// TV `XLUtil.random`：按 `pick(bound)` 给出的索引从 `base` 取 `length` 个字符。
fn random(base: &str, length: usize, mut pick: impl FnMut(usize) -> usize) -> String {
    let chars: Vec<char> = base.chars().collect();
    let mut out = String::with_capacity(length);
    for _ in 0..length {
        let index = pick(chars.len()) % chars.len();
        if let Some(character) = chars.get(index) {
            out.push(*character);
        }
    }
    out
}

/// TV `XLUtil.getMAC`：从 `ABCDEF0123456` 随机取 12 位并转大写。
#[must_use]
pub fn mac(pick: impl FnMut(usize) -> usize) -> String {
    random(MAC_BASE, MAC_LENGTH, pick).to_uppercase()
}

/// TV `XLUtil.getIMEI`：从 `0123456` 随机取 15 位。
#[must_use]
pub fn imei(pick: impl FnMut(usize) -> usize) -> String {
    random(IMEI_BASE, IMEI_LENGTH, pick)
}

/// TV `XLUtil.getGuid`：`IMEI + "_" + MAC`，两次取样共用同一个闭包。
#[must_use]
pub fn guid(mut pick: impl FnMut(usize) -> usize) -> String {
    let imei = imei(&mut pick);
    let mac = mac(pick);
    format!("{imei}_{mac}")
}

/// TV `XLUtil.getPeerId`：UUID 去掉 `-` 后取前 12 位大写并追加 `004V`。
///
/// UUID 去掉连字符后不足 12 位时返回 `None`（Java 会抛越界异常）。
#[must_use]
pub fn peer_id_from_uuid(uuid: &str) -> Option<String> {
    let cleaned: String = uuid.chars().filter(|character| *character != '-').collect();
    if cleaned.chars().count() < PEER_HEAD_LENGTH {
        return None;
    }
    let head: String = cleaned.chars().take(PEER_HEAD_LENGTH).collect();
    Some(format!("{}{PEER_SUFFIX}", head.to_ascii_uppercase()))
}

/// TV `XLUtil.generateAppKey`：`text` 字节 + NUL + `s` 小端两字节 + `b`，
/// 经 Android `Base64.encode(bytes, 0)` 编码后 `trim`。
#[must_use]
pub fn generate_app_key(text: &str, s: i16, b: u8) -> String {
    let mut data = Vec::with_capacity(text.len() + 4);
    data.extend_from_slice(text.as_bytes());
    data.push(0);
    data.extend_from_slice(&s.to_le_bytes());
    data.push(b);
    android_base64(&data)
}

/// TV `Thunder.decode`：`thunder://` 之后是 `AA<真实地址>ZZ` 的 base64。
///
/// URL 安全字母表（`-`/`_`）与缺省填充也接受；非法输入返回 `None`。
#[must_use]
pub fn decode(url: &str) -> Option<String> {
    const PREFIX: &str = "thunder://";
    let trimmed = url.trim();
    let prefix = trimmed.get(..PREFIX.len())?;
    if !prefix.eq_ignore_ascii_case(PREFIX) {
        return None;
    }
    let body = trimmed.get(PREFIX.len()..)?;
    if body.is_empty() {
        return None;
    }
    let padded = body.replace('-', "+").replace('_', "/");
    let bytes = STANDARD
        .decode(&padded)
        .or_else(|_| base64::engine::general_purpose::STANDARD_NO_PAD.decode(&padded))
        .ok()?;
    let text = std::str::from_utf8(&bytes).ok()?;
    let inner = text.strip_prefix("AA")?.strip_suffix("ZZ")?;
    if inner.is_empty() {
        return None;
    }
    Some(inner.to_owned())
}

/// Android `Base64.encode(input, 0)`：标准 base64，每 76 字符插入 LF，末尾 LF。
fn android_base64(data: &[u8]) -> String {
    let encoded = STANDARD.encode(data);
    let mut wrapped = String::with_capacity(encoded.len() + encoded.len() / 76 + 1);
    for chunk in encoded.as_bytes().chunks(76) {
        wrapped.extend(chunk.iter().map(|byte| char::from(*byte)));
        wrapped.push('\n');
    }
    wrapped.trim().to_owned()
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, reason = "测试断言用 unwrap 失败即失败")]

    use super::*;
    use base64::engine::general_purpose::STANDARD_NO_PAD;

    #[test]
    fn mac_imei_and_guid_follow_tv_bases() {
        assert_eq!(mac(|_| 0), "AAAAAAAAAAAA");
        assert_eq!(imei(|_| 0), "000000000000000");
        assert_eq!(guid(|_| 0), "000000000000000_AAAAAAAAAAAA");

        let mut next = 0usize;
        let mac_value = mac(|bound| {
            let value = next % bound;
            next += 1;
            value
        });
        assert_eq!(mac_value, "ABCDEF012345");
        let mut next = 0usize;
        let imei_value = imei(|bound| {
            let value = next % bound;
            next += 1;
            value
        });
        assert_eq!(imei_value, "012345601234560");
    }

    #[test]
    fn peer_id_takes_twelve_uppercase_hex_chars_and_suffix() {
        assert_eq!(
            peer_id_from_uuid("550e8400-e29b-41d4-a716-446655440000").as_deref(),
            Some("550E8400E29B004V")
        );
        assert_eq!(
            peer_id_from_uuid("550e8400e29b41d4a716446655440000").as_deref(),
            Some("550E8400E29B004V")
        );
        assert_eq!(peer_id_from_uuid("short"), None);
        assert_eq!(peer_id_from_uuid(""), None);
    }

    #[test]
    fn decode_unwraps_thunder_links() {
        let url = "https://example.com/movie.mp4";
        let encoded = STANDARD.encode(format!("AA{url}ZZ"));
        assert_eq!(
            decode(&format!("thunder://{encoded}")).as_deref(),
            Some(url)
        );
        assert_eq!(
            decode(&format!("THUNDER://{encoded}")).as_deref(),
            Some(url)
        );
        let unpadded = STANDARD_NO_PAD.encode(format!("AA{url}ZZ"));
        assert_eq!(
            decode(&format!("thunder://{unpadded}")).as_deref(),
            Some(url)
        );
        assert_eq!(decode("https://example.com"), None);
        assert_eq!(decode("thunder://"), None);
        assert_eq!(decode("thunder://%%%"), None);
        assert_eq!(
            decode(&format!("thunder://{}", STANDARD.encode("plain"))),
            None
        );
    }

    #[test]
    fn app_key_matches_android_base64_and_wraps_long_lines() {
        assert_eq!(
            generate_app_key("com.android.providers.downloads", 123, 1),
            "Y29tLmFuZHJvaWQucHJvdmlkZXJzLmRvd25sb2FkcwB7AAE="
        );
        assert_eq!(generate_app_key("abc", -2, 255), "YWJjAP7//w==");

        let long = "x".repeat(60);
        let key = generate_app_key(&long, 0, 0);
        let lines: Vec<&str> = key.split('\n').collect();
        assert_eq!(lines.len(), 2);
        assert_eq!(lines[0].len(), 76);
        assert_eq!(lines[1].len(), 12);
        assert!(!key.ends_with('\n'));
    }
}

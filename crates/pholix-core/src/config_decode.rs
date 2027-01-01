//! 把下载到的配置正文还原成 JSON 文本。
//!
//! 社区配置常以非明文下发。还原逻辑是一串「钥匙」：对每一份正文按 TVBox 兼容顺序
//! 逐把尝试（明文 → 图片伪装 `xxxxxxxx**`+base64 → `2423` AES-CBC → 外部密钥 AES-ECB →
//! 整段 base64），解出来还是编码文本就再试一轮。没有钥匙匹配时原样返回 UTF-8 文本，
//! 交给宽松解析器给出具体错误。新格式只需在 [`KEYS`] 里加一把钥匙。

use base64::Engine as _;
use cipher::{BlockDecryptMut, KeyInit, KeyIvInit};

/// 还原时的最大嵌套层数（解出来仍是编码文本时继续解）。
const MAX_DEPTH: usize = 3;

/// 一把钥匙：把正文变成若干候选明文（找不到就用空列表）。
type Key = fn(&[u8], &str, Option<&str>) -> Vec<String>;

/// 钥匙串；顺序与 TVBox 兼容实现一致。
const KEYS: &[Key] = &[image_marked_key, cbc_key, ecb_key, base64_key];

/// 把配置正文还原成 JSON 文本；`key` 是地址里 `;pk;` 带的外部 ECB 密钥。
#[must_use]
pub fn decode_body(bytes: &[u8], key: Option<&str>) -> String {
    decode(bytes, key, 0)
}

fn decode(bytes: &[u8], key: Option<&str>, depth: usize) -> String {
    let cleaned = utf8_text(bytes);
    let cleaned = cleaned.trim();
    if looks_like_json(cleaned) || depth >= MAX_DEPTH {
        return cleaned.to_owned();
    }
    for key_fn in KEYS {
        for candidate in key_fn(bytes, cleaned, key) {
            let plain = decode(candidate.as_bytes(), key, depth + 1);
            if looks_like_json(&plain) {
                return plain;
            }
        }
    }
    cleaned.to_owned()
}

/// 去掉 BOM 后按 UTF-8 解码；非法序列替换成 U+FFFD。
fn utf8_text(bytes: &[u8]) -> String {
    let body = bytes.strip_prefix(&[0xEF, 0xBB, 0xBF]).unwrap_or(bytes);
    String::from_utf8_lossy(body).into_owned()
}

/// 跳过开头的空白和 `//`、`/* */` 注释后以 `{` 或 `[` 开头（社区配置常带作者声明注释）。
fn looks_like_json(text: &str) -> bool {
    let mut rest = text.trim_start();
    loop {
        if let Some(after) = rest.strip_prefix("//") {
            rest = after
                .split_once('\n')
                .map_or("", |(_, tail)| tail)
                .trim_start();
        } else if let Some(after) = rest.strip_prefix("/*") {
            rest = after
                .split_once("*/")
                .map_or("", |(_, tail)| tail)
                .trim_start();
        } else {
            return rest.starts_with('{') || rest.starts_with('[');
        }
    }
}

/// 图片伪装：二进制里每个 `xxxxxxxx**` 标记之后的 ASCII 都是 base64，每个标记一个候选。
fn image_marked_key(bytes: &[u8], _cleaned: &str, _key: Option<&str>) -> Vec<String> {
    let mut candidates = Vec::new();
    let mut rest = bytes;
    while let Some(index) = rest.windows(2).position(|pair| pair == b"**") {
        let (head, tail) = rest.split_at(index);
        let marked = head.len() >= 8 && head[index - 8..].iter().all(u8::is_ascii_alphanumeric);
        rest = &tail[2..];
        if !marked {
            continue;
        }
        if let Some(plain) = base64_lenient(rest)
            && let Ok(text) = String::from_utf8(plain)
        {
            candidates.push(text);
        }
    }
    candidates
}

/// `2423` 开头的十六进制文本，AES-CBC 自解密。
fn cbc_key(_bytes: &[u8], cleaned: &str, _key: Option<&str>) -> Vec<String> {
    if !cleaned.starts_with("2423") {
        return Vec::new();
    }
    cbc(cleaned).into_iter().collect()
}

/// 全十六进制文本 + 地址带 `;pk;` 密钥，AES-ECB 解密。
fn ecb_key(_bytes: &[u8], cleaned: &str, key: Option<&str>) -> Vec<String> {
    let Some(key) = key.filter(|key| !key.is_empty()) else {
        return Vec::new();
    };
    if !is_hex(cleaned) {
        return Vec::new();
    }
    ecb(cleaned, key).into_iter().collect()
}

/// 整段 base64。
fn base64_key(_bytes: &[u8], cleaned: &str, _key: Option<&str>) -> Vec<String> {
    if cleaned.len() < 8 {
        return Vec::new();
    }
    base64_lenient(cleaned.as_bytes())
        .and_then(|plain| String::from_utf8(plain).ok())
        .into_iter()
        .collect()
}

/// 只保留 base64 字母表里的字符后解码（兼容换行、URL-safe 变体与缺省填充）。
fn base64_lenient(bytes: &[u8]) -> Option<Vec<u8>> {
    let filtered: Vec<u8> = bytes
        .iter()
        .copied()
        .filter(|byte| byte.is_ascii_alphanumeric() || b"+/-_".contains(byte))
        .collect();
    if filtered.is_empty() {
        return None;
    }
    base64::engine::general_purpose::STANDARD_NO_PAD
        .decode(&filtered)
        .ok()
        .or_else(|| {
            base64::engine::general_purpose::URL_SAFE_NO_PAD
                .decode(&filtered)
                .ok()
        })
}

/// 逐字节映射成字符（ISO-8859-1），密钥/iv 这类 ASCII 片段不受影响。
fn latin1(bytes: &[u8]) -> String {
    bytes.iter().map(|&byte| byte as char).collect()
}

fn is_hex(text: &str) -> bool {
    !text.is_empty() && text.bytes().all(|byte| byte.is_ascii_hexdigit())
}

fn hex_decode(text: &str) -> Option<Vec<u8>> {
    if !is_hex(text) {
        return None;
    }
    text.as_bytes()
        .as_chunks::<2>()
        .0
        .iter()
        .map(|pair| {
            let high = (pair[0] as char).to_digit(16)?;
            let low = (pair[1] as char).to_digit(16)?;
            Some((high << 4 | low) as u8)
        })
        .collect()
}

/// `2423` 布局（整体十六进制）：`$#` + key + `#$` + 密文 + 13 位 iv。
///
/// key 不足 16 位右补 `0`；iv 不足 16 位右补 `0`。密钥和 iv 是原始字节，不能改大小写。
fn cbc(data: &str) -> Option<String> {
    let decoded = hex_decode(data)?;
    let key_start = find_bytes(&decoded, b"$#")? + 2;
    let key_end = key_start + find_bytes(&decoded[key_start..], b"#$")?;
    let key = pad_key(&latin1(&decoded[key_start..key_end]))?;
    let iv_start = decoded.len().checked_sub(13)?;
    let iv = pad_key(&latin1(&decoded[iv_start..]))?;
    let plain = decrypt_padded(&decoded[key_end + 2..iv_start], &key, Some(&iv))?;
    Some(String::from_utf8_lossy(&plain).into_owned())
}

fn find_bytes(haystack: &[u8], needle: &[u8]) -> Option<usize> {
    haystack
        .windows(needle.len())
        .position(|window| window == needle)
}

fn ecb(data: &str, key: &str) -> Option<String> {
    let plain = decrypt_padded(&hex_decode(data)?, &pad_key(key)?, None)?;
    Some(String::from_utf8_lossy(&plain).into_owned())
}

/// 按密钥长度选择 AES-128/192/256，PKCS7 去填充；`iv` 为空即 ECB。
fn decrypt_padded(body: &[u8], key: &str, iv: Option<&str>) -> Option<Vec<u8>> {
    let mut buffer = body.to_vec();
    let key = key.as_bytes();
    let plain = match (key.len(), iv) {
        (16, Some(iv)) => cbc::Decryptor::<aes::Aes128>::new_from_slices(key, iv.as_bytes())
            .ok()?
            .decrypt_padded_mut::<cipher::block_padding::Pkcs7>(&mut buffer)
            .ok()?,
        (24, Some(iv)) => cbc::Decryptor::<aes::Aes192>::new_from_slices(key, iv.as_bytes())
            .ok()?
            .decrypt_padded_mut::<cipher::block_padding::Pkcs7>(&mut buffer)
            .ok()?,
        (32, Some(iv)) => cbc::Decryptor::<aes::Aes256>::new_from_slices(key, iv.as_bytes())
            .ok()?
            .decrypt_padded_mut::<cipher::block_padding::Pkcs7>(&mut buffer)
            .ok()?,
        (16, None) => ecb::Decryptor::<aes::Aes128>::new_from_slice(key)
            .ok()?
            .decrypt_padded_mut::<cipher::block_padding::Pkcs7>(&mut buffer)
            .ok()?,
        (24, None) => ecb::Decryptor::<aes::Aes192>::new_from_slice(key)
            .ok()?
            .decrypt_padded_mut::<cipher::block_padding::Pkcs7>(&mut buffer)
            .ok()?,
        (32, None) => ecb::Decryptor::<aes::Aes256>::new_from_slice(key)
            .ok()?
            .decrypt_padded_mut::<cipher::block_padding::Pkcs7>(&mut buffer)
            .ok()?,
        _ => return None,
    };
    Some(plain.to_vec())
}

/// 密钥右补 `0` 到 16 位；其它长度截到 16 位。
fn pad_key(key: &str) -> Option<String> {
    match key.len() {
        16 | 24 | 32 => Some(key.to_owned()),
        n if n < 16 => Some(format!("{key:0<16}")),
        _ => key.get(..16).map(str::to_owned),
    }
}

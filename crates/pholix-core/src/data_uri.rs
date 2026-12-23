//! 内嵌图片 data URI 解码（TV `ImgUtil.decode`）。

use base64::Engine as _;

/// data URI 原始长度上限（TV `MAX_DATA_URI_LENGTH`）。
pub const MAX_DATA_URI_LENGTH: usize = 8 * 1024 * 1024;

/// 解码后的内嵌图片。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DataImage {
    /// 小写 `image/*` 类型，例如 `image/png`。
    pub mime: String,
    /// 解码后的图片字节。
    pub bytes: Vec<u8>,
}

/// 是否以 `data:` 开头（忽略大小写）。
#[must_use]
pub fn is_data_uri(value: &str) -> bool {
    value
        .as_bytes()
        .get(..5)
        .is_some_and(|prefix| prefix.eq_ignore_ascii_case(b"data:"))
}

/// 解析 `data:image/<type>;base64,...`；非图片、非 base64、空内容或超限返回 `None`。
#[must_use]
pub fn decode_image(value: &str) -> Option<DataImage> {
    let value = value.trim();
    if !is_data_uri(value) || value.len() > MAX_DATA_URI_LENGTH {
        return None;
    }
    let (meta, body) = value.get(5..)?.split_once(',')?;
    let metadata = meta.to_ascii_lowercase();
    let mime = metadata.split(';').next().unwrap_or_default();
    if !is_image_mime(mime) || !metadata.ends_with(";base64") {
        return None;
    }
    let body: String = body
        .chars()
        .filter(|ch| !ch.is_ascii_whitespace())
        .collect();
    let bytes = base64::engine::general_purpose::STANDARD
        .decode(body)
        .ok()?;
    if bytes.is_empty() {
        return None;
    }
    Some(DataImage {
        mime: mime.to_owned(),
        bytes,
    })
}

/// `image/<type>`，`<type>` 只含小写字母、数字与 `.`、`+`、`-`（TV `IMAGE_MIME`）。
fn is_image_mime(mime: &str) -> bool {
    mime.strip_prefix("image/").is_some_and(|kind| {
        !kind.is_empty()
            && kind.bytes().all(|byte| {
                byte.is_ascii_lowercase()
                    || byte.is_ascii_digit()
                    || matches!(byte, b'.' | b'+' | b'-')
            })
    })
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, reason = "测试断言用 unwrap 失败即失败")]

    use super::*;

    const PNG: &[u8] = &[
        137, 80, 78, 71, 13, 10, 26, 10, 0, 0, 0, 13, 73, 72, 68, 82, 0, 0, 0, 1, 0, 0, 0, 1, 8, 4,
        0, 0, 0, 181, 28, 12, 2, 0, 0, 0, 11, 73, 68, 65, 84, 120, 218, 99, 100, 248, 15, 0, 1, 5,
        1, 1, 39, 24, 227, 102, 0, 0, 0, 0, 73, 69, 78, 68, 174, 66, 96, 130,
    ];

    #[test]
    fn decodes_base64_image_data_uris() {
        let encoded = base64::engine::general_purpose::STANDARD.encode(PNG);
        let image = decode_image(&format!("data:image/png;base64,{encoded}")).unwrap();
        assert_eq!(image.mime, "image/png");
        assert_eq!(image.bytes, PNG);

        let upper = decode_image(&format!("DATA:IMAGE/PNG;BASE64,{encoded}")).unwrap();
        assert_eq!(upper.mime, "image/png");
        assert_eq!(upper.bytes, PNG);

        let spaced = format!("data:image/png;base64,{}\n{}", &encoded[..4], &encoded[4..]);
        assert_eq!(decode_image(&spaced).unwrap().bytes, PNG);
    }

    #[test]
    fn rejects_non_image_or_non_base64_data_uris() {
        let encoded = base64::engine::general_purpose::STANDARD.encode(PNG);
        for bad in [
            "https://img/1.jpg".to_owned(),
            format!("data:text/plain;base64,{encoded}"),
            "data:image/svg+xml,<svg/>".to_owned(),
            "data:image/;base64,AAAA".to_owned(),
            "data:image/png;base64,".to_owned(),
            "data:image/png;base64,@@@".to_owned(),
            format!("data:image/png;base64,{}", "A".repeat(MAX_DATA_URI_LENGTH)),
        ] {
            assert!(decode_image(&bad).is_none(), "{bad:.40}");
        }
    }
}

//! 复刻 TV `UrlUtil.convert`：把配置里的 `assets://`、`proxy://`、`file://` 改写到本机服务。
//!
//! `server` 是带尾斜杠的本机服务基址（如 `http://127.0.0.1:1234/`）；未启动服务时传空串，
//! 所有地址原样返回。

/// 按本机服务基址改写协议前缀；其它协议与空基址原样返回。
///
/// - `assets://js/lib/catvod.js` → `{server}js/lib/catvod.js`（静态资源）
/// - `proxy://do=js&siteKey=x` → `{server}proxy?do=js&siteKey=x`（插件代理）
/// - `file://Download/a.mp4` → `{server}file/Download/a.mp4`（本机文件服务，路径百分号编码）
#[must_use]
pub fn convert(url: &str, server: &str) -> String {
    let server = server.trim();
    if server.is_empty() {
        return url.to_owned();
    }
    let Some((scheme, rest)) = url.split_once("://") else {
        return url.to_owned();
    };
    let base = format!("{}/", server.trim_end_matches('/'));
    match scheme.to_ascii_lowercase().as_str() {
        "assets" => format!("{base}{}", rest.trim_start_matches('/')),
        "proxy" => format!("{base}proxy?{rest}"),
        "file" => format!("{base}file/{}", encode_path(rest.trim_start_matches('/'))),
        _ => url.to_owned(),
    }
}

/// 与 Android `Uri.encode(path, "/")` 对齐：保留非保留字符与 `/`，其余按 UTF-8 字节编码。
fn encode_path(path: &str) -> String {
    const HEX: &[u8; 16] = b"0123456789ABCDEF";
    let mut out = String::with_capacity(path.len());
    for &byte in path.as_bytes() {
        if byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_' | b'.' | b'~' | b'/') {
            out.push(char::from(byte));
        } else {
            out.push('%');
            out.push(char::from(HEX[usize::from(byte >> 4)]));
            out.push(char::from(HEX[usize::from(byte & 0x0f)]));
        }
    }
    out
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, reason = "测试断言用 unwrap 失败即失败")]

    use super::*;

    #[test]
    fn rewrites_assets_proxy_and_file_against_the_server_base() {
        let server = "http://127.0.0.1:8080/";
        assert_eq!(
            convert("assets://js/lib/catvod.js", server),
            "http://127.0.0.1:8080/js/lib/catvod.js"
        );
        assert_eq!(
            convert("proxy://do=js&siteKey=abc", server),
            "http://127.0.0.1:8080/proxy?do=js&siteKey=abc"
        );
        assert_eq!(
            convert("file://Download/My Video.mp4", server),
            "http://127.0.0.1:8080/file/Download/My%20Video.mp4"
        );
        assert_eq!(
            convert("FILE:///sdcard/a.srt", server),
            "http://127.0.0.1:8080/file/sdcard/a.srt"
        );
    }

    #[test]
    fn leaves_other_schemes_and_missing_base_untouched() {
        let server = "http://127.0.0.1:8080";
        assert_eq!(
            convert("https://example.com/a", server),
            "https://example.com/a"
        );
        assert_eq!(convert("assets://js/lib/x.js", ""), "assets://js/lib/x.js");
        assert_eq!(convert("plain/path", server), "plain/path");
        assert_eq!(convert("assets:no-slash", server), "assets:no-slash");
    }
}

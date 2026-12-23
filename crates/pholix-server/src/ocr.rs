//! TV `Ocr.java`：仅回环可用的图片文字识别。
//!
//! Rune 没有 OCR 运行时：`/ocr/status` 固定 `installed=false`，识别请求在参数校验后
//! 返回 503 `ocr_module_missing`（对应 TV `RuntimeModule.OCR` 缺失）。

use crate::{Request, Response};

const STATUS_PATH: &str = "/ocr/status";
const MAX_IMAGE_BYTES: u64 = 32 * 1024 * 1024;

/// 处理 `/ocr` 与 `/ocr/status`；其它路径返回 `None`。
#[must_use]
pub fn handle(request: &Request) -> Option<Response> {
    if request.path != "/ocr" && request.path != STATUS_PATH {
        return None;
    }
    Some(serve(request))
}

fn serve(request: &Request) -> Response {
    if !is_loopback(request) {
        return error(403, "loopback_required");
    }
    if request.path == STATUS_PATH {
        return if request.method == "GET" {
            response(200, r#"{"installed":false}"#)
        } else {
            method_not_allowed("GET")
        };
    }
    if request.method != "POST" {
        return method_not_allowed("POST");
    }
    let mime = request
        .headers
        .get("content-type")
        .map_or("", |value| {
            value.split(';').next().unwrap_or_default().trim()
        })
        .to_ascii_lowercase();
    if !matches!(mime.as_str(), "image/png" | "image/jpeg" | "image/bmp") {
        return error(415, "unsupported_image_type");
    }
    let model = request.query.get("model").map_or("latin", String::as_str);
    if !matches!(model, "latin" | "chinese" | "japanese" | "auto") {
        return error(400, "invalid_model");
    }
    if request.headers.contains_key("expect") {
        return error(417, "expectation_unsupported");
    }
    if request.headers.contains_key("transfer-encoding") {
        return error(411, "content_length_required");
    }
    let Some(length) = request.headers.get("content-length") else {
        return error(411, "content_length_required");
    };
    let Ok(length) = length.trim().parse::<u64>() else {
        return error(400, "invalid_content_length");
    };
    if length == 0 {
        return error(400, "invalid_content_length");
    }
    if length > MAX_IMAGE_BYTES {
        return error(413, "image_too_large");
    }
    error(503, "ocr_module_missing")
}

fn is_loopback(request: &Request) -> bool {
    let remote = request.remote.is_some_and(|address| address.is_loopback());
    let host = request
        .headers
        .get("host")
        .map(String::as_str)
        .unwrap_or_default();
    remote && loopback_host(host)
}

fn loopback_host(host: &str) -> bool {
    let host = host.trim();
    let (name, port) = if let Some(rest) = host.strip_prefix('[') {
        let Some((name, tail)) = rest.split_once(']') else {
            return false;
        };
        if !tail.is_empty() && !tail.starts_with(':') {
            return false;
        }
        (
            format!("[{name}]"),
            tail.strip_prefix(':').map(str::to_owned),
        )
    } else if let Some((name, port)) = host.split_once(':') {
        (name.to_owned(), Some(port.to_owned()))
    } else {
        (host.to_owned(), None)
    };
    if let Some(port) = port {
        if port.is_empty() || port.len() > 5 || !port.bytes().all(|byte| byte.is_ascii_digit()) {
            return false;
        }
    }
    name.eq_ignore_ascii_case("localhost")
        || name.eq_ignore_ascii_case("127.0.0.1")
        || name.eq_ignore_ascii_case("[::1]")
}

fn method_not_allowed(allow: &str) -> Response {
    let mut response = error(405, &format!("{}_required", allow.to_ascii_lowercase()));
    response
        .headers
        .insert("Allow".to_owned(), allow.to_owned());
    response
}

fn error(status: u16, code: &str) -> Response {
    response(status, &format!(r#"{{"error":"{code}"}}"#))
}

fn response(status: u16, body: &str) -> Response {
    let mut response = Response::text(status, "application/json; charset=utf-8", body);
    response
        .headers
        .insert("Cache-Control".to_owned(), "no-store".to_owned());
    response
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, reason = "测试断言用 unwrap 失败即失败")]

    use super::*;
    use std::collections::BTreeMap;
    use std::net::{IpAddr, Ipv4Addr};

    fn request(
        method: &str,
        path: &str,
        headers: &[(&str, &str)],
        query: &[(&str, &str)],
    ) -> Request {
        Request {
            method: method.to_owned(),
            path: path.to_owned(),
            query: query
                .iter()
                .map(|(name, value)| ((*name).to_owned(), (*value).to_owned()))
                .collect::<BTreeMap<_, _>>(),
            headers: headers
                .iter()
                .map(|(name, value)| ((*name).to_owned(), (*value).to_owned()))
                .collect::<BTreeMap<_, _>>(),
            body: Vec::new(),
            remote: Some(IpAddr::V4(Ipv4Addr::LOCALHOST)),
        }
    }

    #[test]
    fn status_reports_missing_runtime_on_loopback_only() {
        let ok = handle(&request(
            "GET",
            "/ocr/status",
            &[("host", "127.0.0.1:8080")],
            &[],
        ))
        .unwrap();
        assert_eq!(ok.status, 200);
        assert_eq!(
            String::from_utf8(ok.body).unwrap(),
            r#"{"installed":false}"#
        );
        assert_eq!(
            ok.headers.get("Cache-Control").map(String::as_str),
            Some("no-store")
        );
        let method = handle(&request(
            "POST",
            "/ocr/status",
            &[("host", "localhost")],
            &[],
        ))
        .unwrap();
        assert_eq!(method.status, 405);
        assert_eq!(method.headers.get("Allow").map(String::as_str), Some("GET"));
        assert_eq!(
            String::from_utf8(method.body).unwrap(),
            r#"{"error":"get_required"}"#
        );
        for (remote, host) in [
            (Some("127.0.0.1"), "evil.test"),
            (Some("192.168.1.2"), "localhost"),
            (None, "localhost"),
        ] {
            let mut request = request("GET", "/ocr/status", &[("host", host)], &[]);
            request.remote = remote.map(|ip| ip.parse().unwrap());
            assert_eq!(handle(&request).unwrap().status, 403, "{host}");
        }
        for host in ["localhost:8080", "[::1]:12345", "LOCALHOST", "[::1]"] {
            let request = request("GET", "/ocr/status", &[("host", host)], &[]);
            assert_eq!(handle(&request).unwrap().status, 200, "{host}");
        }
    }

    #[test]
    fn ocr_validates_requests_before_reporting_the_missing_runtime() {
        let base = || {
            request(
                "POST",
                "/ocr",
                &[
                    ("host", "localhost"),
                    ("content-type", "image/png"),
                    ("content-length", "3"),
                ],
                &[],
            )
        };
        let missing = handle(&base()).unwrap();
        assert_eq!(missing.status, 503);
        assert_eq!(
            String::from_utf8(missing.body).unwrap(),
            r#"{"error":"ocr_module_missing"}"#
        );
        let get = handle(&request("GET", "/ocr", &[("host", "localhost")], &[])).unwrap();
        assert_eq!(get.status, 405);
        assert_eq!(get.headers.get("Allow").map(String::as_str), Some("POST"));
        let mut bad = base();
        bad.headers
            .insert("content-type".to_owned(), "text/plain".to_owned());
        assert_eq!(handle(&bad).unwrap().status, 415);
        let mut bad = base();
        bad.query.insert("model".to_owned(), "klingon".to_owned());
        assert_eq!(handle(&bad).unwrap().status, 400);
        let mut bad = base();
        bad.headers
            .insert("expect".to_owned(), "100-continue".to_owned());
        assert_eq!(handle(&bad).unwrap().status, 417);
        let mut bad = base();
        bad.headers.remove("content-length");
        assert_eq!(handle(&bad).unwrap().status, 411);
        let mut bad = base();
        bad.headers
            .insert("content-length".to_owned(), "0".to_owned());
        assert_eq!(handle(&bad).unwrap().status, 400);
        let mut bad = base();
        bad.headers.insert(
            "content-length".to_owned(),
            (MAX_IMAGE_BYTES + 1).to_string(),
        );
        assert_eq!(handle(&bad).unwrap().status, 413);
        let mut ok = base();
        ok.query.insert("model".to_owned(), "auto".to_owned());
        assert_eq!(handle(&ok).unwrap().status, 503);
        assert!(handle(&request("GET", "/other", &[("host", "localhost")], &[])).is_none());
    }
}

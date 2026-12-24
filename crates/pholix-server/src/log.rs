//! TV `HttpServer` 的 `/log`：把 Android logcat 最近若干行回给插件调试页。
//!
//! `Response` 只能是内存正文或文件，没有流式响应，所以这里取 `logcat -d` 的快照
//! （TV 用持续子进程流式输出）。非 Android 目标没有 logcat 路由语义，返回 `None`。

use crate::{Request, Response};

const PATH: &str = "/log";
#[cfg(target_os = "android")]
const MAX_LINES: &str = "500";

/// 处理 `/log`；其它路径返回 `None`。
#[must_use]
pub fn handle(request: &Request) -> Option<Response> {
    if request.path != PATH {
        return None;
    }
    if request.method != "GET" {
        let mut response = error(405, "get_required");
        response
            .headers
            .insert("Allow".to_owned(), "GET".to_owned());
        return Some(response);
    }
    Some(serve())
}

#[cfg(target_os = "android")]
fn serve() -> Response {
    match std::process::Command::new("logcat")
        .args(["-d", "-v", "time", "-t", MAX_LINES])
        .output()
    {
        Ok(output) if output.status.success() => {
            let body = String::from_utf8_lossy(&output.stdout).into_owned();
            let mut response = Response::text(200, "text/plain; charset=utf-8", body);
            response
                .headers
                .insert("Cache-Control".to_owned(), "no-store".to_owned());
            response
        }
        _ => error(500, "logcat_unavailable"),
    }
}

#[cfg(not(target_os = "android"))]
fn serve() -> Response {
    error(500, "logcat_unavailable")
}

fn error(status: u16, code: &str) -> Response {
    let mut response = Response::text(
        status,
        "application/json; charset=utf-8",
        format!(r#"{{"error":"{code}"}}"#),
    );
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

    fn request(method: &str, path: &str) -> Request {
        Request {
            method: method.to_owned(),
            path: path.to_owned(),
            query: BTreeMap::new(),
            headers: BTreeMap::new(),
            body: Vec::new(),
            remote: None,
        }
    }

    #[test]
    fn ignores_other_paths() {
        assert!(handle(&request("GET", "/logs")).is_none());
    }

    #[test]
    fn rejects_non_get() {
        let response = handle(&request("POST", "/log")).expect("routed");
        assert_eq!(response.status, 405);
        assert_eq!(
            response.headers.get("Allow").map(String::as_str),
            Some("GET")
        );
    }

    #[cfg(not(target_os = "android"))]
    #[test]
    fn reports_unavailable_without_logcat() {
        let response = handle(&request("GET", "/log")).expect("routed");
        assert_eq!(response.status, 500);
    }
}

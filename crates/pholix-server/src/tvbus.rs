//! TV `/tvbus`：TVBUS P2P 播放通道。
//!
//! TVBUS 是闭源原生引擎（`libtvbus`），仓库与上游 Rune 都没有可链接产物，纯 Rust
//! 无法实现；这里固定回 501 `tvbus_unavailable`，播放请求由宿主转交外部应用。

use crate::{Request, Response};

const PATH: &str = "/tvbus";

/// 处理 `/tvbus`；其它路径返回 `None`。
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
    let url = request
        .query
        .get("url")
        .map(|value| value.trim())
        .filter(|value| !value.is_empty());
    Some(if url.is_some() {
        error(501, "tvbus_unavailable")
    } else {
        error(400, "invalid_url")
    })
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

    fn request(method: &str, query: &[(&str, &str)]) -> Request {
        Request {
            method: method.to_owned(),
            path: PATH.to_owned(),
            query: query
                .iter()
                .map(|(key, value)| ((*key).to_owned(), (*value).to_owned()))
                .collect::<BTreeMap<_, _>>(),
            headers: BTreeMap::new(),
            body: Vec::new(),
            remote: None,
        }
    }

    #[test]
    fn ignores_other_paths() {
        assert!(
            handle(&Request {
                path: "/tv".to_owned(),
                ..request("GET", &[])
            })
            .is_none()
        );
    }

    #[test]
    fn requires_url() {
        let response = handle(&request("GET", &[])).expect("routed");
        assert_eq!(response.status, 400);
    }

    #[test]
    fn reports_unavailable_with_url() {
        let response = handle(&request("GET", &[("url", "tvbus://abc")])).expect("routed");
        assert_eq!(response.status, 501);
        assert_eq!(
            response.headers.get("Allow").map(String::as_str),
            None,
            "501 不带 Allow"
        );
    }

    #[test]
    fn rejects_non_get() {
        let response = handle(&request("POST", &[("url", "tvbus://abc")])).expect("routed");
        assert_eq!(response.status, 405);
    }
}

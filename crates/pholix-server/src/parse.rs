//! TV `Parse.java`：`/parse?jxs=...&url=...` 返回解析 iframe 页面。
//!
//! TV 直接把参数拼进 JS 字符串（`const jxs = "%s"`）；这里改用 JSON 字符串字面量注入，
//! 引号、反斜杠与换行都由 `serde_json` 转义，避免参数破坏页面脚本。

use crate::local::params;
use crate::{Request, Response};

const TEMPLATE: &str = include_str!("../assets/parse.html");

/// 处理 `/parse` 路由；其他路径返回 `None`。
#[must_use]
pub fn handle(request: &Request) -> Option<Response> {
    if !request.path.starts_with("/parse") {
        return None;
    }
    if !request.method.eq_ignore_ascii_case("GET") && !request.method.eq_ignore_ascii_case("HEAD") {
        return Some(Response::text(
            405,
            "text/plain; charset=utf-8",
            "GET required",
        ));
    }
    let values = params(request);
    let jxs = values.get("jxs").map_or("", String::as_str);
    let url = values.get("url").map_or("", String::as_str);
    let html = TEMPLATE
        .replace("__PHOLIX_JXS__", &js_string(jxs))
        .replace("__PHOLIX_URL__", &js_string(url));
    Some(Response::text(200, "text/html; charset=utf-8", html))
}

fn js_string(value: &str) -> String {
    serde_json::to_string(value).unwrap_or_else(|_| "\"\"".to_owned())
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, reason = "测试断言用 unwrap 失败即失败")]

    use std::collections::BTreeMap;

    use super::*;

    fn get(path: &str, query: &[(&str, &str)]) -> Request {
        Request {
            method: "GET".to_owned(),
            path: path.to_owned(),
            query: query
                .iter()
                .map(|(name, value)| ((*name).to_owned(), (*value).to_owned()))
                .collect::<BTreeMap<_, _>>(),
            headers: BTreeMap::new(),
            body: Vec::new(),
            remote: None,
        }
    }

    #[test]
    fn parse_page_injects_jxs_and_url_as_js_strings() {
        let response = handle(&get(
            "/parse",
            &[
                ("jxs", "https://a.example/?u=;https://b.example/?u="),
                ("url", "https://v.example/1"),
            ],
        ))
        .unwrap();
        assert_eq!(response.status, 200);
        assert_eq!(response.content_type, "text/html; charset=utf-8");
        let html = String::from_utf8(response.body).unwrap();
        assert!(html.contains(r#"const jxs = "https://a.example/?u=;https://b.example/?u=";"#));
        assert!(html.contains(r#"const url = "https://v.example/1";"#));
        assert!(html.contains("iframe.sandbox"));
    }

    #[test]
    fn parse_page_escapes_quotes_and_defaults_missing_params() {
        let response = handle(&get(
            "/parse",
            &[("jxs", r#"https://a.example/";alert(1);//"#)],
        ))
        .unwrap();
        let html = String::from_utf8(response.body).unwrap();
        assert!(html.contains(r#"const jxs = "https://a.example/\";alert(1);//";"#));
        assert!(html.contains(r#"const url = "";"#));

        let mut post = get("/parse", &[]);
        post.method = "POST".to_owned();
        assert_eq!(handle(&post).unwrap().status, 405);
        assert!(handle(&get("/other", &[])).is_none());
    }
}

#![cfg(not(target_arch = "wasm32"))]
//! JS 爬虫运行时（rquickjs 宿主）。
//!
//! 目标是对齐 TV 的 `quickjs` 插件协议；当前先提供最小可用的执行内核：
//! 同步求值、JSON 结果、按名字调用全局函数，以及 `console.log` 捕获。
//! HTTP/`req`、`base64`、Web `crypto` 等宿主 API 见 `PORTING.md` 的待移植列表。
//! wasm 目标不编译本 crate（浏览器侧应使用 Web Worker，见 `PORTING.md`）。

use std::cell::RefCell;
use std::rc::Rc;

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD as BASE64;
use md5::{Digest as _, Md5};
use rquickjs::{Context, Function, Runtime, Value};
use sha2::Sha256;

/// 运行期错误；消息保留 rquickjs 的原文。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct JsError(String);

impl JsError {
    fn new(message: impl Into<String>) -> Self {
        Self(message.into())
    }
}

impl std::fmt::Display for JsError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for JsError {}

/// 同步 JS 引擎；不跨线程（`Runtime` 是 `!Send`），调用方放在工作线程里。
pub struct JsEngine {
    runtime: Runtime,
    context: Context,
    logs: Rc<RefCell<Vec<String>>>,
}

impl std::fmt::Debug for JsEngine {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("JsEngine").finish_non_exhaustive()
    }
}

impl JsEngine {
    /// 创建运行时并安装 `console`/日志钩子。
    ///
    /// # Errors
    /// quickjs 运行时或上下文创建失败。
    pub fn new() -> Result<Self, JsError> {
        let runtime = Runtime::new().map_err(|error| JsError::new(format!("{error:?}")))?;
        let context =
            Context::full(&runtime).map_err(|error| JsError::new(format!("{error:?}")))?;
        let logs = Rc::new(RefCell::new(Vec::new()));
        let sink = Rc::clone(&logs);
        let client = pholix_net::http::HttpClient::new(&pholix_net::http::ClientConfig::default())
            .map_err(|error| JsError::new(format!("HTTP 客户端初始化失败：{error}")))?;
        let request_log = Rc::clone(&logs);
        context
            .with(|ctx| {
                let log = Function::new(ctx.clone(), move |line: String| {
                    let mut lines = sink.borrow_mut();
                    if lines.len() >= 200 {
                        lines.remove(0);
                    }
                    lines.push(line);
                })?;
                ctx.globals().set("__pholix_log", log)?;
                let request = Function::new(
                    ctx.clone(),
                    move |url: String, options: String| -> String {
                        match send(&client, &url, &options) {
                            Ok(body) => body,
                            Err(error) => {
                                let mut lines = request_log.borrow_mut();
                                if lines.len() >= 200 {
                                    lines.remove(0);
                                }
                                lines.push(format!("req {url}: {error}"));
                                String::new()
                            }
                        }
                    },
                )?;
                ctx.globals().set("__pholix_req", request)?;
                let base64_encode = Function::new(ctx.clone(), |input: String| {
                    BASE64.encode(input.as_bytes())
                })?;
                ctx.globals().set("__pholix_base64", base64_encode)?;
                let base64_decode = Function::new(ctx.clone(), |input: String| {
                    BASE64
                        .decode(input.trim())
                        .map(|bytes| String::from_utf8_lossy(&bytes).into_owned())
                        .unwrap_or_default()
                })?;
                ctx.globals().set("__pholix_base64_decode", base64_decode)?;
                let md5 = Function::new(ctx.clone(), |input: String| {
                    let mut hasher = Md5::new();
                    hasher.update(input.as_bytes());
                    hex(&hasher.finalize())
                })?;
                ctx.globals().set("__pholix_md5", md5)?;
                let sha256 = Function::new(ctx.clone(), |input: String| {
                    let mut hasher = Sha256::new();
                    hasher.update(input.as_bytes());
                    hex(&hasher.finalize())
                })?;
                ctx.globals().set("__pholix_sha256", sha256)?;
                ctx.eval::<(), _>(
                    r#"globalThis.console = {
                        log: (...args) => __pholix_log(args.map((v) => typeof v === "string" ? v : JSON.stringify(v)).join(" ")),
                    };
                    globalThis.req = (url, options) =>
                        __pholix_req(url, options == null ? "" : JSON.stringify(options));
                    globalThis.base64 = globalThis.base64Encode = (input) => __pholix_base64(String(input));
                    globalThis.base64Decode = (input) => __pholix_base64_decode(String(input));
                    globalThis.md5 = (input) => __pholix_md5(String(input));
                    globalThis.sha256 = (input) => __pholix_sha256(String(input));"#,
                )?;
                Ok::<_, rquickjs::Error>(())
            })
            .map_err(|error| JsError::new(format!("{error:?}")))?;
        Ok(Self {
            runtime,
            context,
            logs,
        })
    }

    /// 求值并返回结果的 JSON 文本；`undefined` 返回 `"null"`。
    ///
    /// # Errors
    /// 语法错误、运行时异常或结果无法序列化。
    pub fn eval_json(&self, source: &str) -> Result<String, JsError> {
        self.context
            .with(|ctx| {
                let value = ctx.eval::<Value, _>(source)?;
                Ok::<_, rquickjs::Error>(json(ctx.json_stringify(&value)?))
            })
            .map_err(|error| JsError::new(format!("{error:?}")))
    }

    /// 调用全局函数并返回结果的 JSON 文本；`args_json` 必须是 JSON 数组（逐个展开为参数）。
    ///
    /// # Errors
    /// 名称不是标识符、函数不存在、参数不是合法 JSON 或函数抛错。
    pub fn call_json(&self, name: &str, args_json: &str) -> Result<String, JsError> {
        if !is_identifier(name) {
            return Err(JsError::new(format!("非法函数名：{name}")));
        }
        // 参数以 JSON 文本注入，避免拼接进源码时被改写。
        self.context
            .with(|ctx| {
                ctx.globals().set("__pholix_args", args_json)?;
                let source = format!(
                    "JSON.stringify((globalThis[\"{name}\"])(...JSON.parse(__pholix_args)))"
                );
                match ctx.eval::<rquickjs::String<'_>, _>(source) {
                    Ok(text) => text.to_string().map_err(|error| {
                        rquickjs::Error::new_from_js_message("result", "json", format!("{error:?}"))
                    }),
                    Err(error) => {
                        let caught = ctx.catch();
                        let detail = caught
                            .as_exception()
                            .and_then(rquickjs::Exception::message)
                            .unwrap_or_else(|| format!("{caught:?}"));
                        Err(rquickjs::Error::new_from_js_message(
                            "call",
                            "js",
                            format!("{error:?}: {detail}"),
                        ))
                    }
                }
            })
            .map_err(|error| JsError::new(format!("{error:?}")))
    }

    /// 取走累计的 `console.log` 文本（最多保留最近 200 行）。
    #[must_use]
    pub fn take_logs(&self) -> Vec<String> {
        std::mem::take(&mut *self.logs.borrow_mut())
    }

    /// 运行时句柄，供后续安装宿主函数使用。
    #[must_use]
    pub fn runtime(&self) -> &Runtime {
        &self.runtime
    }

    /// 上下文句柄，供后续安装宿主函数使用。
    #[must_use]
    pub fn context(&self) -> &Context {
        &self.context
    }
}

/// CatVod `req(url, options)`：同步 HTTP，失败返回空串并把原因写进日志。
fn send(client: &pholix_net::http::HttpClient, url: &str, options: &str) -> Result<String, String> {
    let options = pholix_net::options::RequestOptions::from_json(options)
        .map_err(|error| error.to_string())?;
    let request = pholix_net::http::Request {
        url: url.to_owned(),
        options,
    };
    client
        .execute(&request)
        .map(|response| response.text())
        .map_err(|error| error.to_string())
}

fn hex(bytes: &[u8]) -> String {
    const DIGITS: &[u8; 16] = b"0123456789abcdef";
    let mut out = String::with_capacity(bytes.len() * 2);
    for byte in bytes {
        out.push(char::from(DIGITS[usize::from(byte >> 4)]));
        out.push(char::from(DIGITS[usize::from(byte & 0x0f)]));
    }
    out
}

fn json(value: Option<rquickjs::String<'_>>) -> String {
    value.map_or_else(
        || "null".to_owned(),
        |text| text.to_string().unwrap_or_default(),
    )
}

/// TV 插件入口名都是 JS 标识符；拒绝其它字符以免注入源码。
fn is_identifier(name: &str) -> bool {
    let mut chars = name.chars();
    let Some(first) = chars.next() else {
        return false;
    };
    (first.is_ascii_alphabetic() || first == '_' || first == '$')
        && chars.all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '$')
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, reason = "测试断言用 unwrap 失败即失败")]

    use super::*;

    #[test]
    fn evaluates_json_results() {
        let engine = JsEngine::new().unwrap();
        assert_eq!(engine.eval_json("1 + 1").unwrap(), "2");
        assert_eq!(
            engine.eval_json("({ a: [1, 'b'] })").unwrap(),
            r#"{"a":[1,"b"]}"#
        );
        assert_eq!(engine.eval_json("undefined").unwrap(), "null");
    }

    #[test]
    fn calls_a_global_function_with_json_arguments() {
        let engine = JsEngine::new().unwrap();
        engine
            .eval_json(
                "globalThis.home = (arg) => ({ echo: arg.keyword, len: arg.keyword.length })",
            )
            .unwrap();
        assert_eq!(
            engine.call_json("home", r#"[{"keyword":"影院"}]"#).unwrap(),
            r#"{"echo":"影院","len":2}"#
        );
        assert!(engine.call_json("home(); bad", "[]").is_err());
        assert_eq!(
            engine.eval_json("typeof missing").unwrap(),
            r#""undefined""#
        );
    }

    #[test]
    fn req_fetches_text_and_logs_failures() {
        use std::io::{Read, Write};
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let address = listener.local_addr().unwrap();
        std::thread::spawn(move || {
            let (mut socket, _) = listener.accept().unwrap();
            let mut buffer = [0_u8; 1024];
            let _ = socket.read(&mut buffer);
            let _ = socket
                .write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 2\r\nConnection: close\r\n\r\nok");
        });
        let engine = JsEngine::new().unwrap();
        let url = format!("http://{address}/x");
        assert_eq!(
            engine.eval_json(&format!("req(\"{url}\")")).unwrap(),
            r#""ok""#
        );
        assert_eq!(
            engine.eval_json("req(\"http://127.0.0.1:1/x\")").unwrap(),
            r#""""#
        );
        assert!(
            engine
                .take_logs()
                .iter()
                .any(|line| line.starts_with("req "))
        );
    }

    #[test]
    fn hashes_and_base64_match_the_catvod_host() {
        let engine = JsEngine::new().unwrap();
        assert_eq!(
            engine.eval_json("md5(\"abc\")").unwrap(),
            r#""900150983cd24fb0d6963f7d28e17f72""#
        );
        assert_eq!(
            engine.eval_json("sha256(\"abc\")").unwrap(),
            r#""ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad""#
        );
        assert_eq!(
            engine.eval_json("base64(\"hello\")").unwrap(),
            r#""aGVsbG8=""#
        );
        assert_eq!(
            engine.eval_json("base64Decode(\"5L2g5aW9\")").unwrap(),
            r#""你好""#
        );
        assert_eq!(engine.eval_json("base64Decode(\"%%%\")").unwrap(), r#""""#);
    }

    #[test]
    fn captures_console_log() {
        let engine = JsEngine::new().unwrap();
        engine
            .eval_json(r#"console.log("a", 1, { b: 2 })"#)
            .unwrap();
        assert_eq!(engine.take_logs(), vec![r#"a 1 {"b":2}"#]);
        assert!(engine.take_logs().is_empty());
    }
}

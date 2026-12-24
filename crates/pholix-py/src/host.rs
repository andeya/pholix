//! `pholix_host` 原生模块：HTTP、base64、插件日志。
//!
//! TV 的 Python 插件靠 `requests`；这里不提供 CPython 生态，只暴露白名单函数：
//!
//! - `http_get(url, headers_json=None) -> str`
//! - `http_post(url, body, headers_json=None) -> str`
//! - `b64_encode(text) -> str` / `b64_decode(text) -> str`
//! - `log(message)`：写入当前工作线程的日志环形缓冲，可经 [`crate::PySpider::logs`] 取回。

use std::cell::RefCell;
use std::collections::VecDeque;

use rustpython_vm::pymodule;

pub(crate) use pholix_host::module_def;

const LOG_CAPACITY: usize = 200;

thread_local! {
    /// 插件 `host.log` 输出；只在 Python 工作线程内读写。
    static LOGS: RefCell<VecDeque<String>> = const { RefCell::new(VecDeque::new()) };
}

/// 取走当前线程收集的日志。
pub(crate) fn take_logs() -> Vec<String> {
    LOGS.with(|logs| logs.borrow_mut().drain(..).collect())
}

#[pymodule]
mod pholix_host {
    use std::collections::BTreeMap;
    use std::sync::OnceLock;

    use base64::Engine as _;
    use base64::engine::general_purpose::STANDARD;
    use pholix_net::http::{HttpClient, Request};
    use pholix_net::options::RequestOptions;
    use rustpython_vm::builtins::PyStrRef;
    use rustpython_vm::function::OptionalArg;
    use rustpython_vm::{PyResult, VirtualMachine};

    use super::{LOG_CAPACITY, LOGS};

    /// Python `str` → `String`；含孤立代理项的字符串按 `ValueError` 拒绝。
    fn text_arg(value: &PyStrRef, vm: &VirtualMachine, name: &str) -> PyResult<String> {
        value
            .to_str()
            .map(str::to_owned)
            .ok_or_else(|| vm.new_value_error(format!("{name} 必须是合法 UTF-8 字符串")))
    }

    fn client() -> Result<&'static HttpClient, String> {
        static CLIENT: OnceLock<Result<HttpClient, String>> = OnceLock::new();
        CLIENT
            .get_or_init(|| {
                HttpClient::new(&pholix_net::http::ClientConfig::default())
                    .map_err(|error| error.to_string())
            })
            .as_ref()
            .map_err(Clone::clone)
    }

    /// GET 文本；`headers` 是 JSON 对象文本。
    #[pyfunction]
    pub fn http_get(
        url: PyStrRef,
        headers: Option<PyStrRef>,
        vm: &VirtualMachine,
    ) -> PyResult<String> {
        let url = text_arg(&url, vm, "url")?;
        let mut request = Request::new(&url);
        if let Some(headers) = headers {
            let headers = text_arg(&headers, vm, "headers")?;
            let parsed: BTreeMap<String, String> =
                serde_json::from_str(&headers).map_err(|error| {
                    vm.new_value_error(format!("headers 必须是 JSON 对象：{error}"))
                })?;
            request.options = RequestOptions {
                headers: parsed,
                ..RequestOptions::default()
            };
        }
        run(request, vm)
    }

    /// POST 文本正文（`body` 原样发送，`headers` 是 JSON 对象文本）。
    #[pyfunction]
    pub fn http_post(
        url: PyStrRef,
        body: PyStrRef,
        headers: OptionalArg<PyStrRef>,
        vm: &VirtualMachine,
    ) -> PyResult<String> {
        let url = text_arg(&url, vm, "url")?;
        let body = text_arg(&body, vm, "body")?;
        let mut request = Request::new(&url);
        request.options = RequestOptions {
            method: "POST".to_owned(),
            body: Some(body),
            ..RequestOptions::default()
        };
        if let Some(headers) = headers.into_option() {
            let headers = text_arg(&headers, vm, "headers")?;
            let parsed: BTreeMap<String, String> =
                serde_json::from_str(&headers).map_err(|error| {
                    vm.new_value_error(format!("headers 必须是 JSON 对象：{error}"))
                })?;
            request.options.headers = parsed;
        }
        run(request, vm)
    }

    /// 执行一次请求并返回响应文本。
    fn run(request: Request, vm: &VirtualMachine) -> PyResult<String> {
        let client = client().map_err(|error| vm.new_runtime_error(error))?;
        client
            .execute(&request)
            .map(|response| response.text())
            .map_err(|error| vm.new_runtime_error(error.to_string()))
    }

    /// 标准 base64 编码。
    #[pyfunction]
    pub fn b64_encode(text: PyStrRef, vm: &VirtualMachine) -> PyResult<String> {
        let text = text_arg(&text, vm, "text")?;
        Ok(STANDARD.encode(text.as_bytes()))
    }

    /// 标准 base64 解码；非法输入抛 `ValueError`。
    #[pyfunction]
    pub fn b64_decode(text: PyStrRef, vm: &VirtualMachine) -> PyResult<String> {
        let text = text_arg(&text, vm, "text")?;
        let bytes = STANDARD
            .decode(text.trim())
            .map_err(|error| vm.new_value_error(error.to_string()))?;
        String::from_utf8(bytes).map_err(|error| vm.new_value_error(error.to_string()))
    }

    /// 记录一条插件日志（保留最近 200 条）。
    #[pyfunction]
    pub fn log(message: PyStrRef) {
        let Some(message) = message.to_str() else {
            return;
        };
        LOGS.with(|logs| {
            let mut logs = logs.borrow_mut();
            while logs.len() >= LOG_CAPACITY {
                logs.pop_front();
            }
            logs.push_back(message.to_owned());
        });
    }
}

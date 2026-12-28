//! `pholix_host` 原生模块：HTTP、Cookie、插件日志与依赖模块加载。
//!
//! Python 插件靠 `requests` 或 `runtime.net`；这里不提供 CPython 生态，只暴露白名单函数：
//!
//! - `http_get(url, headers_json=None) -> str`
//! - `http_post(url, body, headers_json=None) -> str`
//! - `net_request(url, options_json="") -> str`：按规则发请求，返回 JSON
//! - `net_user_agent() -> str` / `cookie_get(url) -> str` / `cookie_set(url, cookie) -> bool`
//! - `py_load_module(name)` / `py_load_spider(name)`：按插件地址加载相对依赖模块
//! - `b64_encode(text) -> str` / `b64_decode(text) -> str`
//! - `log(message)`：写入当前工作线程的日志环形缓冲，可经 [`crate::PySpider::logs`] 取回。

use std::cell::RefCell;
use std::collections::VecDeque;

use pholix_net::http::HttpClient;
use rustpython_vm::pymodule;

pub(crate) use pholix_host::module_def;

const LOG_CAPACITY: usize = 200;

thread_local! {
    /// 插件 `host.log` 输出；只在 Python 工作线程内读写。
    static LOGS: RefCell<VecDeque<String>> = const { RefCell::new(VecDeque::new()) };
    /// 插件地址（`api`）；`getDependence`/`loadModule` 按它解析相对依赖。
    static SITE_BASE: RefCell<Option<String>> = const { RefCell::new(None) };
}

/// 记录当前插件的地址（`api`），依赖解析以此为基准。
pub(crate) fn set_site_base(api: &str) {
    SITE_BASE.with(|slot| *slot.borrow_mut() = (!api.trim().is_empty()).then(|| api.to_owned()));
}

/// 依赖引用 → 模块名：去 `./` 前缀与 `.py` 后缀，`/` 换成 `.`（与一致）。
pub(crate) fn module_name(reference: &str) -> String {
    let reference = reference.strip_prefix("./").unwrap_or(reference);
    let reference = reference.strip_suffix(".py").unwrap_or(reference);
    reference.replace('/', ".")
}

/// 取走当前线程收集的日志。
pub(crate) fn take_logs() -> Vec<String> {
    LOGS.with(|logs| logs.borrow_mut().drain(..).collect())
}

fn http_client() -> Result<&'static HttpClient, String> {
    static CLIENT: std::sync::OnceLock<Result<HttpClient, String>> = std::sync::OnceLock::new();
    CLIENT
        .get_or_init(|| {
            HttpClient::new(&pholix_net::http::ClientConfig::default())
                .map_err(|error| error.to_string())
        })
        .as_ref()
        .map_err(Clone::clone)
}

/// 按插件地址解析并读取依赖源码：http(s) 走相对 URL，其余按本机路径相对目录读取。
pub(crate) fn dependency_source(reference: &str) -> Result<String, String> {
    let base = SITE_BASE
        .with(|slot| slot.borrow().clone())
        .unwrap_or_default();
    if base.is_empty() {
        return Err(format!("插件地址未知，无法加载依赖 {reference}"));
    }
    let reference = reference.strip_prefix("./").unwrap_or(reference);
    if base.starts_with("http://") || base.starts_with("https://") {
        let url = ::url::Url::parse(&base)
            .ok()
            .and_then(|url| url.join(reference).ok())
            .ok_or_else(|| format!("无法解析依赖地址：{reference}"))?;
        let response = http_client()?
            .execute(&pholix_net::http::Request::new(url.as_str()))
            .map_err(|error| format!("下载依赖 {url} 失败：{error}"))?;
        if !response.is_success() {
            return Err(format!("下载依赖 {url} 失败：HTTP {}", response.status));
        }
        Ok(response.text())
    } else {
        let path = base.strip_prefix("file://").unwrap_or(&base);
        let file = std::path::Path::new(path)
            .parent()
            .unwrap_or_else(|| std::path::Path::new("."))
            .join(reference);
        std::fs::read_to_string(&file)
            .map_err(|error| format!("读取依赖 {} 失败：{error}", file.display()))
    }
}

#[pymodule]
mod pholix_host {
    use std::collections::BTreeMap;

    use base64::Engine as _;
    use base64::engine::general_purpose::STANDARD;
    use pholix_net::http::Request;
    use pholix_net::options::RequestOptions;
    use rustpython_vm::builtins::{PyStrRef, PyType};
    use rustpython_vm::function::OptionalArg;
    use rustpython_vm::{PyObjectRef, PyResult, VirtualMachine};
    use serde_json::{Map, Value};

    use super::{LOG_CAPACITY, LOGS, http_client};

    /// Python `str` → `String`；含孤立代理项的字符串按 `ValueError` 拒绝。
    fn text_arg(value: &PyStrRef, vm: &VirtualMachine, name: &str) -> PyResult<String> {
        value
            .to_str()
            .map(str::to_owned)
            .ok_or_else(|| vm.new_value_error(format!("{name} 必须是合法 UTF-8 字符串")))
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
        let client = http_client().map_err(|error| vm.new_runtime_error(error))?;
        client
            .execute(&request)
            .map(|response| response.text())
            .map_err(|error| vm.new_runtime_error(error.to_string()))
    }

    /// 按发一次请求：返回 `{code, headers, content, buffer, error}`；
    /// `buffer` 为 1/2/3 时 `content` 是 base64（1 字节列表 / 2 base64 文本 / 3 bytes）。
    #[pyfunction]
    pub fn net_request(
        url: PyStrRef,
        options: OptionalArg<PyStrRef>,
        vm: &VirtualMachine,
    ) -> PyResult<String> {
        let url = text_arg(&url, vm, "url")?;
        let options_text = match options.into_option() {
            Some(value) => text_arg(&value, vm, "options")?,
            None => String::new(),
        };
        Ok(request(&url, &options_text))
    }

    fn request(url: &str, options_text: &str) -> String {
        let failure = |error: String| {
            serde_json::json!({
                "code": "",
                "headers": {},
                "content": "",
                "buffer": 0,
                "error": error,
            })
            .to_string()
        };
        let raw: Value = if options_text.trim().is_empty() {
            Value::Null
        } else {
            match serde_json::from_str(options_text) {
                Ok(value) => value,
                Err(_) => return failure("Invalid request options".to_owned()),
            }
        };
        let options = match RequestOptions::from_json(options_text) {
            Ok(options) => options,
            Err(error) => return failure(error.to_string()),
        };
        let buffer = raw.get("buffer").map_or(0, |value| match value {
            Value::Bool(true) => 1,
            Value::Number(number) => number
                .as_u64()
                .filter(|value| (1..=3).contains(value))
                .unwrap_or(0),
            _ => 0,
        });
        let request = Request {
            url: with_params(url, raw.get("params")),
            options,
        };
        let client = match http_client() {
            Ok(client) => client,
            Err(error) => return failure(error),
        };
        let response = match client.execute(&request) {
            Ok(response) => response,
            Err(error) => return failure(error.to_string()),
        };
        let headers: Map<String, Value> = response
            .headers
            .iter()
            .map(|(name, values)| {
                let value = if values.len() == 1 {
                    Value::String(values[0].clone())
                } else {
                    Value::Array(values.iter().cloned().map(Value::String).collect())
                };
                (name.clone(), value)
            })
            .collect();
        let content = if buffer == 0 {
            response.text()
        } else {
            STANDARD.encode(&response.body)
        };
        serde_json::json!({
            "code": response.status,
            "headers": headers,
            "content": content,
            "buffer": buffer,
            "error": "",
        })
        .to_string()
    }

    fn with_params(url: &str, params: Option<&Value>) -> String {
        let Some(Value::Object(params)) = params else {
            return url.to_owned();
        };
        let Ok(mut parsed) = ::url::Url::parse(url) else {
            return url.to_owned();
        };
        let mut query =
            ::url::form_urlencoded::Serializer::new(parsed.query().unwrap_or_default().to_owned());
        for (name, value) in params {
            append_param(&mut query, name, value);
        }
        parsed.set_query(Some(&query.finish()));
        parsed.to_string()
    }

    fn append_param(
        query: &mut ::url::form_urlencoded::Serializer<'_, String>,
        name: &str,
        value: &Value,
    ) {
        match value {
            Value::Null => {}
            Value::Array(values) => {
                for value in values {
                    append_param(query, name, value);
                }
            }
            Value::String(text) => {
                query.append_pair(name, text);
            }
            Value::Number(number) => {
                query.append_pair(name, &number.to_string());
            }
            Value::Bool(flag) => {
                query.append_pair(name, if *flag { "true" } else { "false" });
            }
            Value::Object(_) => {}
        }
    }

    /// 当前生效的插件 UA（设置页覆盖优先，否则默认移动端 UA）。
    #[pyfunction]
    pub fn net_user_agent() -> String {
        pholix_net::user_agent()
    }

    /// 读取共享 Cookie 罐里某个 URL 的 Cookie 请求头值。
    #[pyfunction]
    pub fn cookie_get(url: PyStrRef, vm: &VirtualMachine) -> PyResult<String> {
        let url = text_arg(&url, vm, "url")?;
        Ok(pholix_net::http::shared_cookies(&url))
    }

    /// 往共享 Cookie 罐注入一条 `Set-Cookie` 形式的 Cookie。
    #[pyfunction]
    pub fn cookie_set(url: PyStrRef, cookie: PyStrRef, vm: &VirtualMachine) -> PyResult<bool> {
        let url = text_arg(&url, vm, "url")?;
        let cookie = text_arg(&cookie, vm, "cookie")?;
        Ok(pholix_net::http::add_shared_cookie(&url, &cookie))
    }

    fn load_module(vm: &VirtualMachine, reference: &str) -> PyResult<PyObjectRef> {
        let name = super::module_name(reference);
        if let Some(module) = crate::shims::loaded_module(vm, &name)? {
            return Ok(module);
        }
        let source = super::dependency_source(reference)
            .map_err(|error| vm.new_import_error(error, vm.ctx.new_str(name.clone())))?;
        crate::shims::register_module(vm, &name, &source)
    }

    /// 按模块名查找依赖源码：`{source, package}` 的 JSON，找不到返回 `null`。
    #[pyfunction]
    pub fn py_dependency_lookup(name: PyStrRef, vm: &VirtualMachine) -> PyResult<String> {
        let name = text_arg(&name, vm, "name")?;
        if name.is_empty() || name.contains("..") || name.starts_with('.') {
            return Ok("null".to_owned());
        }
        let base = name.replace('.', "/");
        if let Ok(source) = super::dependency_source(&format!("{base}.py")) {
            return Ok(serde_json::json!({ "source": source, "package": false }).to_string());
        }
        if let Ok(source) = super::dependency_source(&format!("{base}/__init__.py")) {
            return Ok(serde_json::json!({ "source": source, "package": true }).to_string());
        }
        Ok("null".to_owned())
    }

    /// `Spider.loadModule(name)`：按相对路径加载依赖模块（已加载则直接返回）。
    #[pyfunction]
    pub fn py_load_module(name: PyStrRef, vm: &VirtualMachine) -> PyResult<PyObjectRef> {
        let reference = text_arg(&name, vm, "name")?;
        load_module(vm, &reference)
    }

    /// `Spider.loadSpider(name)`：加载依赖模块导出的 `Spider` 子类并实例化。
    #[pyfunction]
    pub fn py_load_spider(name: PyStrRef, vm: &VirtualMachine) -> PyResult<PyObjectRef> {
        let reference = text_arg(&name, vm, "name")?;
        let module = load_module(vm, &reference)?;
        let base = crate::compat::spider_type(vm)?;
        let value = module.get_attr("Spider", vm).map_err(|_| {
            vm.new_type_error("Python 源码必须导出 base.spider.Spider 的子类".to_owned())
        })?;
        let Some(class) = value.downcast_ref::<PyType>() else {
            return Err(vm.new_type_error("Python 源码导出的 Spider 必须是类".to_owned()));
        };
        if !class.fast_issubclass(&base) {
            return Err(
                vm.new_type_error("Python 源码必须导出 base.spider.Spider 的子类".to_owned())
            );
        }
        value.call((), vm)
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

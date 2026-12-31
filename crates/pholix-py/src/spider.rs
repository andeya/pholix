//! `Spider` 的 Python 实现：独立工作线程持有解释器，主线程只投递调用。

use std::sync::mpsc::{self, Receiver, Sender, SyncSender};
use std::thread::{self, JoinHandle};

use pholix_spider::{Spider, SpiderError};
use rustpython_vm::builtins::{PyStr, PyType, PyTypeRef};
use rustpython_vm::scope::Scope;
use rustpython_vm::{Interpreter, PyObjectRef, PyResult, Settings, VirtualMachine};

use crate::host;
use crate::native;

/// 预置：把 JSON 数组展开成位置参数，结果再序列化回 JSON 文本。
const PRELUDE: &str = r#"
import json as _pholix_json
import sys as _pholix_sys

import pholix_host as _pholix_host

class _PholixLoader:
    def __init__(self, source):
        self._source = source

    def create_module(self, spec):
        return None

    def exec_module(self, module):
        exec(compile(self._source, module.__name__, "exec"), module.__dict__)

class _PholixSpec:
    def __init__(self, name, loader, is_package):
        self.name = name
        self.loader = loader
        self.origin = "pholix:" + name
        self.loader_state = None
        self.submodule_search_locations = [] if is_package else None
        self.has_location = False
        self.cached = None
        self.parent = name if is_package else name.rpartition(".")[0]
        self._initializing = False
        self._uninitialized_submodules = []

class _PholixFinder:
    def find_spec(self, fullname, path=None, target=None):
        found = _pholix_json.loads(_pholix_host.py_dependency_lookup(fullname))
        if not found:
            return None
        return _PholixSpec(fullname, _PholixLoader(found["source"]), found["package"])

_pholix_sys.meta_path.append(_PholixFinder())

def _pholix_call(name, payload):
    func = globals().get(name)
    if func is None:
        spider = globals().get("_pholix_spider")
        if spider is not None:
            func = getattr(spider, name, None)
    if func is None:
        raise NameError("plugin function not found: " + name)
    return _pholix_json.dumps(func(*_pholix_json.loads(payload or "[]")), ensure_ascii=False)

def _pholix_bind(spider, site_key):
    from runtime.dialog import DialogAdapter
    from runtime.net import JsAdapter, LocalAdapter, NetAdapter
    spider.net = NetAdapter()
    spider.local = LocalAdapter()
    spider.js = JsAdapter()
    spider.dialog = DialogAdapter()
    spider.siteKey = site_key
    return spider

def _pholix_dependence(spider):
    values = spider.getDependence()
    if not values:
        return "[]"
    return _pholix_json.dumps([str(value) for value in values], ensure_ascii=False)
"#;

/// 启动参数。
#[derive(Debug, Clone, Default)]
pub struct PySpiderOptions {
    /// 插件地址（`api`）：诊断用，同时作为 `getDependence`/`loadModule` 相对依赖的基准。
    pub api: String,
    /// 站点键；绑定到实例的 `siteKey`。
    pub site_key: String,
    /// `init` 的 JSON 参数；`None` 表示不调用。
    pub init: Option<String>,
}

enum Job {
    Call {
        name: String,
        args: String,
        reply: Sender<Result<String, String>>,
    },
    Logs(Sender<Vec<String>>),
    Stop,
}

/// Python 爬虫：句柄线程安全，解释器留在工作线程内。
pub struct PySpider {
    sender: Sender<Job>,
    worker: Option<JoinHandle<()>>,
    api: String,
}

impl PySpider {
    /// 载入模块源码并完成 `init`；失败时工作线程退出。
    ///
    /// # Errors
    /// 线程创建失败、解释器初始化失败、源码语法错误或 `init` 抛异常。
    pub fn spawn(source: &str, options: PySpiderOptions) -> Result<Self, SpiderError> {
        let (sender, jobs) = mpsc::channel();
        let (ready, started) = mpsc::sync_channel(1);
        let worker = thread::Builder::new()
            .name("pholix-py".to_owned())
            .stack_size(8 * 1024 * 1024)
            .spawn({
                let source = source.to_owned();
                let init = options.init.clone();
                let api = options.api.clone();
                let site_key = options.site_key.clone();
                move || run(&source, &api, &site_key, init, jobs, ready)
            })
            .map_err(|error| SpiderError::new(format!("Python 工作线程启动失败：{error}")))?;
        match started.recv() {
            Ok(Ok(())) => Ok(Self {
                sender,
                worker: Some(worker),
                api: options.api,
            }),
            Ok(Err(message)) => {
                let _ = worker.join();
                Err(SpiderError::new(message))
            }
            Err(_) => {
                let _ = worker.join();
                Err(SpiderError::new("Python 工作线程未就绪"))
            }
        }
    }

    /// 站点 `api`，只用于诊断。
    #[must_use]
    pub fn api(&self) -> &str {
        &self.api
    }

    /// 调用模块级函数：`args` 是 JSON 数组文本，返回值的 JSON 文本。
    ///
    /// # Errors
    /// 工作线程已退出、插件未定义该方法、参数非法或函数抛异常。
    pub fn invoke(&self, name: &str, args: &str) -> Result<String, SpiderError> {
        let (reply, answer) = mpsc::channel();
        self.sender
            .send(Job::Call {
                name: name.to_owned(),
                args: args.to_owned(),
                reply,
            })
            .map_err(|_| SpiderError::new("Python 工作线程已退出"))?;
        answer
            .recv()
            .map_err(|_| SpiderError::new("Python 工作线程未返回结果"))?
            .map_err(SpiderError::new)
    }

    /// 取走插件用 `host.log` 记录的日志。
    ///
    /// # Errors
    /// 工作线程已退出。
    pub fn logs(&self) -> Result<Vec<String>, SpiderError> {
        let (reply, answer) = mpsc::channel();
        self.sender
            .send(Job::Logs(reply))
            .map_err(|_| SpiderError::new("Python 工作线程已退出"))?;
        answer
            .recv()
            .map_err(|_| SpiderError::new("Python 工作线程未返回结果"))
    }
}

impl std::fmt::Debug for PySpider {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("PySpider").field("api", &self.api).finish()
    }
}

impl Drop for PySpider {
    fn drop(&mut self) {
        let _ = self.sender.send(Job::Stop);
        if let Some(worker) = self.worker.take() {
            let _ = worker.join();
        }
    }
}

fn run(
    source: &str,
    api: &str,
    site_key: &str,
    init: Option<String>,
    jobs: Receiver<Job>,
    ready: SyncSender<Result<(), String>>,
) {
    // 原生模块（`_json`/`math`/`hashlib`…）与冻结的 Python 层标准库（`json`/`re`/`urllib`…）
    // 缺一不可：插件基本都 `import json`。
    // 嵌入模式：不装信号处理器、不写 `.pyc`、不导入 `site`（省启动时间，也不碰磁盘与宿主信号）。
    let mut settings = Settings::default();
    settings.install_signal_handlers = false;
    settings.write_bytecode = false;
    settings.import_site = false;
    settings.user_site_directory = false;
    let builder =
        Interpreter::builder(settings).add_frozen_modules(rustpython_pylib::FROZEN_STDLIB);
    let stdlib = rustpython_stdlib::stdlib_module_defs(&builder.ctx);
    let host = host::module_def(&builder.ctx);
    let native = native::module_def(&builder.ctx);
    let interpreter = builder
        .add_native_modules(&stdlib)
        .add_native_module(host)
        .add_native_module(native)
        .build();
    interpreter.enter(|vm| {
        let scope = vm.new_scope_with_builtins();
        host::set_site_base(api);
        // 插件以 `from base.spider import Spider` 起手；先装好这个导入面。
        let compat = crate::compat::install(vm);
        let base = compat.as_ref().ok().cloned();
        let loaded = compat
            .and_then(|_| crate::shims::install(vm))
            .and_then(|()| vm.run_string(scope.clone(), PRELUDE, "<pholix-prelude>"))
            .and_then(|_| vm.run_string(scope.clone(), source, "<pholix-spider>"))
            .and_then(|_| attach_spider(vm, &scope, base.as_ref(), site_key))
            .and_then(|()| prepare_dependencies(vm, &scope))
            .map(|_| ())
            .map_err(|error| error_text(vm, error));
        // `init(extend)` 收到站点 `ext` 原文（JS/Python 插件契约一致），
        // 因此要当成单个字符串参数传，而不是把 JSON 展开成位置参数。
        let started = loaded.and_then(|()| match &init {
            Some(init) => invoke(vm, &scope, "init", &serde_json::json!([init]).to_string()),
            None => Ok(String::new()),
        });
        match started {
            Ok(_) => {
                let _ = ready.send(Ok(()));
            }
            Err(message) => {
                let _ = ready.send(Err(message));
                return;
            }
        }
        for job in jobs {
            match job {
                Job::Call { name, args, reply } => {
                    let result = invoke(vm, &scope, &name, &args);
                    let _ = reply.send(result);
                }
                Job::Logs(reply) => {
                    let _ = reply.send(host::take_logs());
                }
                Job::Stop => break,
            }
        }
    });
}

/// 插件入口是模块导出的 `Spider` 子类实例（`runtime/loader.py::spider`）。
/// 找到就实例化并放进 `_pholix_spider`，`_pholix_call` 据此回退到实例方法。
fn attach_spider(
    vm: &VirtualMachine,
    scope: &Scope,
    base: Option<&PyTypeRef>,
    site_key: &str,
) -> PyResult<()> {
    let Some(base) = base else {
        return Ok(());
    };
    let Some(value) = scope.globals.get_item_opt("Spider", vm)? else {
        return Ok(());
    };
    let Some(class) = value.downcast_ref::<PyType>() else {
        return Err(vm.new_type_error("Python 源码导出的 Spider 必须是类".to_owned()));
    };
    if !class.fast_issubclass(base) {
        return Err(vm.new_type_error("Python 源码必须导出 base.spider.Spider 的子类".to_owned()));
    }
    let instance = value.call((), vm)?;
    if let Some(bind) = scope.globals.get_item_opt("_pholix_bind", vm)? {
        bind.call((instance.clone(), vm.ctx.new_str(site_key)), vm)?;
    }
    scope.globals.set_item("_pholix_spider", instance, vm)?;
    Ok(())
}

/// 按 `getDependence()` 声明的相对路径预取并注册依赖模块，插件 `import` 即可命中。
fn prepare_dependencies(vm: &VirtualMachine, scope: &Scope) -> PyResult<()> {
    let Some(spider) = scope.globals.get_item_opt("_pholix_spider", vm)? else {
        return Ok(());
    };
    let callable = scope
        .globals
        .get_item_opt("_pholix_dependence", vm)?
        .ok_or_else(|| vm.new_runtime_error("Python 预置函数缺失".to_owned()))?;
    let listed = callable.call((spider,), vm)?;
    let text = listed
        .downcast_ref::<PyStr>()
        .and_then(|text| text.to_str())
        .ok_or_else(|| vm.new_runtime_error("依赖列表不是字符串".to_owned()))?;
    let references: Vec<String> = serde_json::from_str(text)
        .map_err(|error| vm.new_runtime_error(format!("依赖列表解析失败：{error}")))?;
    for reference in references {
        let name = host::module_name(&reference);
        if crate::shims::loaded_module(vm, &name)?.is_some() {
            continue;
        }
        let source = host::dependency_source(&reference)
            .map_err(|error| vm.new_import_error(error, vm.ctx.new_str(name.clone())))?;
        crate::shims::register_module(vm, &name, &source)?;
    }
    Ok(())
}

fn invoke(vm: &VirtualMachine, scope: &Scope, name: &str, args: &str) -> Result<String, String> {
    let callable = scope
        .globals
        .get_item_opt("_pholix_call", vm)
        .map_err(|error| error_text(vm, error))?
        .ok_or_else(|| "Python 预置函数缺失".to_owned())?;
    let name_object: PyObjectRef = vm.ctx.new_str(name).into();
    let args_object: PyObjectRef = vm.ctx.new_str(args).into();
    let result = callable
        .call((name_object, args_object), vm)
        .map_err(|error| error_text(vm, error))?;
    result
        .downcast_ref::<PyStr>()
        .and_then(|text| text.to_str())
        .map(str::to_owned)
        .ok_or_else(|| "Python 插件返回值不是字符串".to_owned())
}

fn error_text(vm: &VirtualMachine, error: rustpython_vm::builtins::PyBaseExceptionRef) -> String {
    let mut text = String::new();
    let _ = vm.write_exception(&mut text, &error);
    let text = text.trim_end();
    if text.is_empty() {
        "Python 插件执行失败".to_owned()
    } else {
        text.to_owned()
    }
}

impl Spider for PySpider {
    fn home_content(&mut self, filter: bool) -> Result<String, SpiderError> {
        self.invoke("homeContent", &serde_json::json!([filter]).to_string())
    }

    fn home_video_content(&mut self) -> Result<String, SpiderError> {
        self.invoke("homeVideoContent", "[]")
    }

    fn category_content(
        &mut self,
        tid: &str,
        page: &str,
        filter: bool,
        extend: &std::collections::BTreeMap<String, String>,
    ) -> Result<String, SpiderError> {
        self.invoke(
            "categoryContent",
            &serde_json::json!([tid, page, filter, extend]).to_string(),
        )
    }

    fn detail_content(&mut self, ids: &[String]) -> Result<String, SpiderError> {
        self.invoke("detailContent", &serde_json::json!([ids]).to_string())
    }

    fn search_content(
        &mut self,
        key: &str,
        quick: bool,
        page: &str,
    ) -> Result<String, SpiderError> {
        self.invoke(
            "searchContent",
            &serde_json::json!([key, quick, page]).to_string(),
        )
    }

    fn player_content(
        &mut self,
        flag: &str,
        id: &str,
        vip_flags: &[String],
    ) -> Result<String, SpiderError> {
        self.invoke(
            "playerContent",
            &serde_json::json!([flag, id, vip_flags]).to_string(),
        )
    }

    fn live_content(&mut self, url: &str) -> Result<String, SpiderError> {
        self.invoke("liveContent", &serde_json::json!([url]).to_string())
    }

    fn action(&mut self, action: &str) -> Result<String, SpiderError> {
        self.invoke("action", &serde_json::json!([action]).to_string())
    }

    fn proxy(
        &mut self,
        params: &std::collections::BTreeMap<String, String>,
    ) -> Result<String, SpiderError> {
        self.invoke("proxy", &serde_json::json!([params]).to_string())
    }

    fn manual_video_check(&mut self) -> Result<bool, SpiderError> {
        let text = self.invoke("manualVideoCheck", "[]")?;
        Ok(serde_json::from_str::<bool>(&text).unwrap_or(false))
    }

    fn is_video_format(&mut self, url: &str) -> Result<bool, SpiderError> {
        let text = self.invoke("isVideoFormat", &serde_json::json!([url]).to_string())?;
        Ok(serde_json::from_str::<bool>(&text).unwrap_or(false))
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, reason = "测试断言用 unwrap 失败即失败")]

    use super::*;

    fn spider(source: &str) -> PySpider {
        PySpider::spawn(source, PySpiderOptions::default()).unwrap()
    }

    #[test]
    fn calls_module_functions_with_json_arguments() {
        let mut spider = spider(
            r#"
def homeContent(filter):
    return {"class": [{"type_id": "1", "type_name": "电影"}], "filter": filter}


def searchContent(key, quick, page):
    return {"list": [{"vod_id": key, "vod_name": page, "quick": quick}]}
"#,
        );
        let home = spider.home_content(true).unwrap();
        let home: serde_json::Value = serde_json::from_str(&home).unwrap();
        assert_eq!(home["filter"], true);
        assert_eq!(home["class"][0]["type_name"], "电影");
        let search = spider.search_content("阿凡达", false, "2").unwrap();
        let search: serde_json::Value = serde_json::from_str(&search).unwrap();
        assert_eq!(search["list"][0]["vod_id"], "阿凡达");
        assert_eq!(search["list"][0]["quick"], false);
        assert_eq!(search["list"][0]["vod_name"], "2");
    }

    #[test]
    fn tv_style_spider_subclass_is_instantiated_and_called() {
        let mut spider = spider(
            r#"
from base.spider import Spider as BaseSpider


class Spider(BaseSpider):
    def init(self, extend):
        self.extend = extend

    def homeContent(self, filter):
        return {"class": [{"type_id": "1", "type_name": "电影"}], "filter": filter}

    def searchContent(self, key, quick, page="1"):
        return {"list": [{"vod_id": key, "vod_name": page}]}
"#,
        );
        let home = spider.home_content(true).unwrap();
        let home: serde_json::Value = serde_json::from_str(&home).unwrap();
        assert_eq!(home["filter"], true);
        assert_eq!(home["class"][0]["type_name"], "电影");
        let search = spider.search_content("阿凡达", false, "2").unwrap();
        let search: serde_json::Value = serde_json::from_str(&search).unwrap();
        assert_eq!(search["list"][0]["vod_id"], "阿凡达");
    }

    #[test]
    fn spider_export_must_subclass_the_base() {
        let error = PySpider::spawn("class Spider:\n    pass\n", PySpiderOptions::default())
            .expect_err("普通类必须被拒绝");
        assert!(error.to_string().contains("子类"), "{error}");
    }

    #[test]
    fn reports_missing_function_and_syntax_errors() {
        let mut spider = spider("def other():\n    return 1\n");
        let error = spider.detail_content(&["1".to_owned()]).unwrap_err();
        assert!(error.to_string().contains("detailContent"), "{error}");
        let broken = PySpider::spawn("def broken(:\n", PySpiderOptions::default());
        assert!(broken.is_err());
    }

    #[test]
    fn init_receives_extend_json_and_host_logs_are_collected() {
        let spider = PySpider::spawn(
            r#"
import json

import pholix_host


def init(extend):
    pholix_host.log("init:" + json.loads(extend)["site"])
    return None


def homeContent(filter):
    pholix_host.log("home")
    return {"class": []}
"#,
            PySpiderOptions {
                api: "csp_Demo.py".to_owned(),
                site_key: String::new(),
                init: Some(r#"{"site":"demo"}"#.to_owned()),
            },
        )
        .unwrap();
        assert_eq!(spider.logs().unwrap(), vec!["init:demo".to_owned()]);
        let mut spider = spider;
        spider.home_content(false).unwrap();
        assert_eq!(spider.logs().unwrap(), vec!["home".to_owned()]);
    }

    #[test]
    fn host_base64_round_trips_and_http_requires_json_headers() {
        let mut spider = spider(
            r#"
import pholix_host


def action(text):
    return pholix_host.b64_decode(pholix_host.b64_encode(text))


def proxy(params):
    return pholix_host.http_get("https://example.invalid", "not json")
"#,
        );
        let text = spider.action("pholix").unwrap();
        assert_eq!(text, "\"pholix\"");
        let error = spider
            .proxy(&std::collections::BTreeMap::new())
            .unwrap_err();
        assert!(error.to_string().contains("headers"), "{error}");
    }

    #[test]
    fn python_random_shim_works_without_os() {
        let mut spider = spider(
            r#"
import random


def homeContent(filter):
    a = random.Random(7).random()
    b = random.Random(7).random()
    items = [1, 2, 3, 4]
    random.shuffle(items)
    return {"class": [{"type_id": str(random.randint(1, 6)),
                      "type_name": str(len(random.choice(["x", "y"]))) }],
            "same": a == b,
            "sample": len(random.sample([1, 2, 3], 2)),
            "uniform": random.uniform(0.0, 1.0),
            "shuffled": sorted(items) == [1, 2, 3, 4]}
"#,
        );
        let home: serde_json::Value =
            serde_json::from_str(&spider.home_content(true).unwrap()).unwrap();
        let roll = home["class"][0]["type_id"]
            .as_str()
            .unwrap()
            .parse::<i64>()
            .unwrap();
        assert!((1..=6).contains(&roll), "randint out of range: {roll}");
        assert_eq!(home["class"][0]["type_name"], "1");
        assert_eq!(home["same"], true);
        assert_eq!(home["sample"], 2);
        assert_eq!(home["shuffled"], true);
        let uniform = home["uniform"].as_f64().unwrap();
        assert!(
            (0.0..1.0).contains(&uniform),
            "uniform out of range: {uniform}"
        );
    }

    #[test]
    fn python_os_arc4_and_adapter_shims_satisfy_plugin_imports() {
        let mut spider = spider(
            r#"
import os
import os.path
from Crypto.Cipher import ARC4
from requests.adapters import HTTPAdapter


def homeContent(filter):
    joined = os.path.join("a", "b")
    ciphertext = ARC4.new(b"secret").encrypt(b"hello")
    plain = ARC4.new(b"secret").decrypt(ciphertext)
    adapter = HTTPAdapter(max_retries=2)
    return {"class": [{"type_id": joined, "type_name": str(len(os.urandom(4))) }],
            "plain": plain.decode(),
            "retries": adapter.max_retries}
"#,
        );
        let home: serde_json::Value =
            serde_json::from_str(&spider.home_content(true).unwrap()).unwrap();
        assert_eq!(home["class"][0]["type_id"], "a/b");
        assert_eq!(home["class"][0]["type_name"], "4");
        assert_eq!(home["plain"], "hello");
        assert_eq!(home["retries"], 2);
    }

    #[test]
    fn python_ecosystem_shims_cover_requests_bs4_pyquery_and_crypto() {
        use std::io::{Read as _, Write as _};

        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let address = listener.local_addr().unwrap();
        std::thread::spawn(move || {
            let Ok((mut socket, _)) = listener.accept() else {
                return;
            };
            let mut buffer = [0_u8; 4096];
            let _ = socket.read(&mut buffer);
            let _ = socket.write_all(
                b"HTTP/1.1 200 OK\r\nContent-Type: text/plain; charset=utf-8\r\nContent-Length: 7\r\nConnection: close\r\n\r\npholix!",
            );
        });

        let mut spider = spider(&format!(
            r#"
from bs4 import BeautifulSoup
from pyquery import PyQuery as pq
from Crypto.Cipher import AES
from Crypto.Hash import MD5, SHA256
from Crypto.Random import get_random_bytes
from Crypto.Util.Padding import pad, unpad
from cryptography.hazmat.primitives import padding
from cryptography.hazmat.primitives.ciphers import Cipher, algorithms, modes
import requests

HTML = '<ul><li class="item"><a href="/a">A</a></li><li class="item"><a href="/b">B</a></li></ul>'


def homeContent(filter):
    soup = BeautifulSoup(HTML, "html.parser")
    links = soup.find_all("a")
    doc = pq(HTML)
    key = b"0123456789abcdef"
    iv = b"abcdef0123456789"
    encrypted = AES.new(key, AES.MODE_CBC, iv).encrypt(pad(b"hello pholix", 16))
    decrypted = unpad(AES.new(key, AES.MODE_CBC, iv).decrypt(encrypted), 16)
    cipher = Cipher(algorithms.AES(key), modes.CBC(iv))
    encryptor = cipher.encryptor()
    ciphertext = encryptor.update(pad(b"hello", 16)) + encryptor.finalize()
    decryptor = cipher.decryptor()
    unpadder = padding.PKCS7(128).unpadder()
    plaintext = unpadder.update(decryptor.update(ciphertext) + decryptor.finalize()) + unpadder.finalize()
    return {{
        "texts": [link.text for link in links],
        "pq_href": doc("li.item").eq(1).find("a").attr("href"),
        "aes": decrypted.decode(),
        "crypto": plaintext.decode(),
        "md5": MD5.new(b"abc").hexdigest(),
        "sha256": SHA256.new(b"abc").hexdigest(),
        "random": len(get_random_bytes(8)),
    }}


def searchContent(key, quick, page):
    response = requests.get("http://{address}/test", headers={{"X-Test": "1"}}, timeout=5)
    return {{"text": response.text, "status": response.status_code, "ctype": response.headers.get("Content-Type")}}
"#
        ));
        let home: serde_json::Value =
            serde_json::from_str(&spider.home_content(true).unwrap()).unwrap();
        assert_eq!(home["texts"], serde_json::json!(["A", "B"]));
        assert_eq!(home["pq_href"], "/b");
        assert_eq!(home["aes"], "hello pholix");
        assert_eq!(home["crypto"], "hello");
        assert_eq!(home["md5"], "900150983cd24fb0d6963f7d28e17f72");
        assert_eq!(
            home["sha256"],
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );
        assert_eq!(home["random"], 8);
        let search: serde_json::Value =
            serde_json::from_str(&spider.search_content("k", false, "1").unwrap()).unwrap();
        assert_eq!(search["text"], "pholix!");
        assert_eq!(search["status"], 200);
        assert_eq!(search["ctype"], "text/plain; charset=utf-8");
    }

    #[test]
    fn host_http_post_sends_the_body_to_the_local_server() {
        use std::io::{Read as _, Write as _};

        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let address = listener.local_addr().unwrap();
        std::thread::spawn(move || {
            let Ok((mut socket, _)) = listener.accept() else {
                return;
            };
            let mut buffer = [0_u8; 4096];
            let _ = socket.read(&mut buffer);
            let _ = socket.write_all(
                b"HTTP/1.1 200 OK\r\nContent-Type: text/plain\r\nContent-Length: 5\r\nConnection: close\r\n\r\necho!",
            );
        });

        let mut spider = spider(&format!(
            r#"
import pholix_host


def action(text):
    return pholix_host.http_post("http://{address}/p", text)
"#
        ));
        assert_eq!(spider.action("ping").unwrap(), "\"echo!\"");
    }

    #[test]
    fn deep_recursion_raises_recursion_error_instead_of_overflowing_the_stack() {
        let mut spider = spider(
            r#"
def homeContent(filter):
    return homeContent(filter)
"#,
        );
        let error = spider.home_content(true).unwrap_err();
        assert!(error.to_string().contains("RecursionError"), "{error}");
    }
    /// 回环服务端：按请求数依次响应，并记录收到的原始请求。
    fn serve(
        times: usize,
        handler: impl Fn(&str) -> Vec<u8> + Send + 'static,
    ) -> (
        std::net::SocketAddr,
        std::sync::Arc<std::sync::Mutex<Vec<String>>>,
    ) {
        use std::io::{Read as _, Write as _};

        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let address = listener.local_addr().unwrap();
        let seen = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
        let log = std::sync::Arc::clone(&seen);
        std::thread::spawn(move || {
            for _ in 0..times {
                let Ok((mut socket, _)) = listener.accept() else {
                    return;
                };
                let mut buffer = [0_u8; 16384];
                let read = socket.read(&mut buffer).unwrap_or(0);
                let request = String::from_utf8_lossy(&buffer[..read]).to_string();
                if let Ok(mut entries) = log.lock() {
                    entries.push(request.clone());
                }
                let _ = socket.write_all(&handler(&request));
            }
        });
        (address, seen)
    }

    fn reply(status: &str, content_type: &str, body: &[u8]) -> Vec<u8> {
        let mut response = format!(
            "HTTP/1.1 {status}\r\nContent-Type: {content_type}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
            body.len()
        )
        .into_bytes();
        response.extend_from_slice(body);
        response
    }

    fn request_target(request: &str) -> String {
        request
            .lines()
            .next()
            .and_then(|line| line.split_whitespace().nth(1))
            .unwrap_or_default()
            .to_owned()
    }

    #[test]
    fn base_spider_helpers_bind_adapters_and_format_links() {
        let mut spider = PySpider::spawn(
            r#"
from base.spider import Spider as BaseSpider

class Spider(BaseSpider):
    def homeContent(self, filter):
        self.log({"site": "demo"})
        self.local.set("visited", [1, 2])
        return {
            "link": self.link("播放", {"url": "http://x/1", "flag": "a"}),
            "page": self.page(["a", "b", "c"], 2, 2),
            "site_key": self.siteKey,
            "local": self.local.get("visited"),
            "dialog": self.dialog.__class__.__name__,
            "default_proxy": BaseSpider.proxy(self, {}),
        }
"#,
            PySpiderOptions {
                api: String::new(),
                site_key: "demo-site".to_owned(),
                init: None,
            },
        )
        .unwrap();
        let home: serde_json::Value =
            serde_json::from_str(&spider.home_content(true).unwrap()).unwrap();
        assert_eq!(
            home["link"],
            r#"[a=cr:{"url":"http://x/1","flag":"a"}/]播放[/a]"#
        );
        assert_eq!(
            home["page"],
            serde_json::json!({
                "list": ["c"],
                "page": 2,
                "pagecount": 2,
                "limit": 2,
                "total": 3,
            })
        );
        assert_eq!(home["site_key"], "demo-site");
        assert_eq!(home["local"], serde_json::json!([1, 2]));
        assert_eq!(home["dialog"], "DialogAdapter");
        assert_eq!(
            home["default_proxy"],
            serde_json::json!([404, "text/plain", ""])
        );
        assert_eq!(
            spider.logs().unwrap(),
            vec![r#"{"site": "demo"}"#.to_owned()]
        );
    }

    #[test]
    fn runtime_net_adapter_handles_requests_cache_cookies_and_errors() {
        let (address, seen) = serve(7, |request| {
            let target = request_target(request);
            if target.starts_with("/json") {
                reply("200 OK", "application/json", br#"{"ok":true}"#)
            } else if target.starts_with("/bin") {
                reply("200 OK", "application/octet-stream", &[0, 1, 255])
            } else if target.starts_with("/form") {
                reply("200 OK", "text/plain", b"pong")
            } else if target.starts_with("/missing") {
                reply("404 Not Found", "text/plain", b"nope")
            } else {
                reply("500 Internal Server Error", "text/plain", b"?")
            }
        });
        let mut spider = PySpider::spawn(
            &format!(
                r#"
import json
from base.spider import Spider as BaseSpider

class Spider(BaseSpider):
    def homeContent(self, filter):
        text = self.net.req("http://{address}/json", {{"params": {{"q": "1", "tag": ["a", "b"]}}, "headers": {{"X-Test": "1"}}}})
        binary = self.net.req("http://{address}/bin", {{"buffer": 3}})
        form = self.net.req("http://{address}/form", {{"method": "POST", "postType": "form", "data": {{"a": 1, "b": "hello world"}}}})
        missing = self.net.req("http://{address}/missing")
        try:
            self.net.json("http://{address}/missing")
            missing_json = "none"
        except RuntimeError as error:
            missing_json = str(error)
        calls = []
        def loader():
            calls.append(1)
            return {{"n": len(calls)}}
        first = self.net.cached("k", {{"ttl": 60000}}, loader)
        second = self.net.cached("k", {{"ttl": 60000}}, loader)
        peek = self.net.peek("k")
        self.net.clearCache("k")
        self.net.setCookie("http://{address}/", "sid=abc")
        self.local.set("k", {{"v": 1}})
        batch = self.net.batch([{{"url": "http://{address}/json"}}, {{"url": "http://{address}/json"}}])
        return {{
            "json": json.loads(text["content"]),
            "code": text["code"],
            "binary": list(binary["content"]),
            "form": form["content"],
            "missing": missing,
            "missing_json": missing_json,
            "cached": [first["n"], second["n"], len(calls), peek["n"], self.net.peek("k")],
            "cookie": self.net.getCookie("http://{address}/"),
            "local": self.local.get("k"),
            "batch": [item["code"] for item in batch],
            "mapped": self.net.map(["a", "b"], lambda item, index: item + str(index)),
            "ua": len(self.net.getUserAgent()) > 0,
        }}
"#
            ),
            PySpiderOptions {
                api: String::new(),
                site_key: String::new(),
                init: None,
            },
        )
        .unwrap();
        let home: serde_json::Value =
            serde_json::from_str(&spider.home_content(true).unwrap()).unwrap();
        assert_eq!(home["json"], serde_json::json!({"ok": true}));
        assert_eq!(home["code"], 200);
        assert_eq!(home["binary"], serde_json::json!([0, 1, 255]));
        assert_eq!(home["form"], "pong");
        assert_eq!(home["missing"]["code"], 404);
        assert_eq!(home["missing"]["content"], "nope");
        assert!(home["missing"].get("error").is_none());
        assert_eq!(home["missing_json"], "HTTP 404");
        assert_eq!(home["cached"], serde_json::json!([1, 1, 1, 1, null]));
        assert_eq!(home["cookie"], "sid=abc");
        assert_eq!(home["local"], serde_json::json!({"v": 1}));
        assert_eq!(home["batch"], serde_json::json!([200, 200]));
        assert_eq!(home["mapped"], serde_json::json!(["a0", "b1"]));
        assert_eq!(home["ua"], true);

        let requests = seen.lock().unwrap();
        assert!(
            requests[0].starts_with("GET /json?q=1&tag=a&tag=b "),
            "{}",
            requests[0]
        );
        assert!(
            requests[0].to_ascii_lowercase().contains("\r\nx-test: 1"),
            "{}",
            requests[0]
        );
        assert!(requests[2].starts_with("POST /form "), "{}", requests[2]);
        assert!(requests[2].contains("a=1&b=hello+world"), "{}", requests[2]);
        assert!(
            requests[2]
                .to_ascii_lowercase()
                .contains("content-type: application/x-www-form-urlencoded"),
            "{}",
            requests[2]
        );
    }

    #[test]
    fn runtime_dialog_format_and_script_bridge_fail_loudly() {
        let mut spider = spider(
            r#"
from runtime.dialog import DialogAdapter
from runtime.format import format_source
from runtime.net import JsAdapter

def homeContent(filter):
    try:
        DialogAdapter()({"title": "x"})
        dialog = "none"
    except RuntimeError as error:
        dialog = str(error)
    try:
        JsAdapter().eval("1")
        script = "none"
    except RuntimeError as error:
        script = str(error)
    try:
        format_source("def broken(:")
        invalid = "none"
    except SyntaxError:
        invalid = "SyntaxError"
    return {
        "dialog": dialog,
        "script": script,
        "formatted": format_source("x = 1\n"),
        "invalid": invalid,
    }
"#,
        );
        let home: serde_json::Value =
            serde_json::from_str(&spider.home_content(true).unwrap()).unwrap();
        assert_eq!(
            home["dialog"],
            "dialog is not available in the pholix Python runtime"
        );
        assert_eq!(home["script"], "Script bridge is unavailable");
        assert_eq!(home["formatted"], "x = 1\n");
        assert_eq!(home["invalid"], "SyntaxError");
    }

    #[test]
    fn dependencies_load_from_get_dependence_and_on_demand_imports() {
        let (address, _seen) = serve(5, |request| {
            match request_target(request).as_str() {
                "/plugin/tools.py" => reply("404 Not Found", "text/plain", b"missing"),
                "/plugin/tools/__init__.py" => {
                    reply("200 OK", "text/x-python", b"NAME = 'tools'\n")
                }
                "/plugin/tools/helper.py" => reply(
                    "200 OK",
                    "text/x-python",
                    b"VALUE = 42\ndef greet(name):\n    return 'hi ' + name\n",
                ),
                "/plugin/ondemand.py" => reply("200 OK", "text/x-python", b"ON = True\n"),
                "/plugin/sub/spider.py" => reply(
                    "200 OK",
                    "text/x-python",
                    b"from base.spider import Spider as BaseSpider\n\nclass Spider(BaseSpider):\n    def action(self, action):\n        return {'sub': action, 'net': hasattr(self, 'net')}\n",
                ),
                _ => reply("404 Not Found", "text/plain", b"missing"),
            }
        });
        let mut spider = PySpider::spawn(
            r#"
import tools.helper
from base.spider import Spider as BaseSpider

class Spider(BaseSpider):
    def getDependence(self):
        return ["./sub/spider.py"]

    def homeContent(self, filter):
        import ondemand
        module = self.loadModule("tools/helper.py")
        child = self.loadSpider("sub/spider.py")
        return {
            "value": tools.helper.VALUE,
            "greet": module.greet("pholix"),
            "package": tools.NAME,
            "ondemand": ondemand.ON,
            "child": child.action("ping"),
            "site_key": self.siteKey,
        }
"#,
            PySpiderOptions {
                api: format!("http://{address}/plugin/spider.py"),
                site_key: "demo".to_owned(),
                init: None,
            },
        )
        .unwrap();
        let home: serde_json::Value =
            serde_json::from_str(&spider.home_content(true).unwrap()).unwrap();
        assert_eq!(home["value"], 42);
        assert_eq!(home["greet"], "hi pholix");
        assert_eq!(home["package"], "tools");
        assert_eq!(home["ondemand"], true);
        assert_eq!(
            home["child"],
            serde_json::json!({"sub": "ping", "net": true})
        );
        assert_eq!(home["site_key"], "demo");
    }

    #[test]
    fn dependencies_can_be_read_from_a_local_plugin_directory() {
        let root = std::env::temp_dir().join(format!("pholix-py-deps-{}", std::process::id()));
        let lib = root.join("lib");
        std::fs::create_dir_all(&lib).unwrap();
        std::fs::write(lib.join("util.py"), "TEXT = 'local'\n").unwrap();
        std::fs::write(root.join("spider.py"), "# placeholder\n").unwrap();
        let mut spider = PySpider::spawn(
            r#"
from base.spider import Spider as BaseSpider

class Spider(BaseSpider):
    def getDependence(self):
        return ["lib/util.py"]

    def homeContent(self, filter):
        import lib.util
        return {"text": lib.util.TEXT, "module": self.loadModule("lib/util.py").TEXT}
"#,
            PySpiderOptions {
                api: root.join("spider.py").display().to_string(),
                site_key: String::new(),
                init: None,
            },
        )
        .unwrap();
        let home: serde_json::Value =
            serde_json::from_str(&spider.home_content(true).unwrap()).unwrap();
        assert_eq!(home["text"], "local");
        assert_eq!(home["module"], "local");
        let _ = std::fs::remove_dir_all(&root);
    }
}

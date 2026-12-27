//! ES 模块加载：内嵌的 `js/lib` 资产、`catvod:host` 虚拟模块与 http(s) 插件。
//!
//! 解析规则对齐 ``：`catvod` 固定映射到
//! `assets://js/lib/catvod.js`，其它名字按 URI 相对解析。

use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet};
use std::rc::Rc;
use std::sync::LazyLock;
use std::time::Duration;

use regex::Regex;
use rquickjs::loader::{ImportAttributes, Loader, Resolver as ResolverTrait};
use rquickjs::{Ctx, Error, Module, Result};

use crate::url;

/// 资产的原文；与 `assets://` 路径一一对应。
const ASSETS: &[(&str, &str)] = &[
    (
        "assets://js/lib/catvod.js",
        include_str!("../assets/js/lib/catvod.js"),
    ),
    (
        "assets://js/lib/net.js",
        include_str!("../assets/js/lib/net.js"),
    ),
    (
        "assets://js/lib/dialog.js",
        include_str!("../assets/js/lib/dialog.js"),
    ),
    (
        "assets://js/lib/spider.js",
        include_str!("../assets/js/lib/spider.js"),
    ),
];

/// 内嵌的资产：去掉 `assets://` 的路径（如 `js/lib/catvod.js`）与源码。
///
/// 本地 HTTP 服务的静态资源路由用它响应 `assets://` 改写后的请求。
pub fn embedded_assets() -> impl Iterator<Item = (&'static str, &'static str)> {
    ASSETS
        .iter()
        .map(|(path, source)| (path.strip_prefix("assets://").unwrap_or(path), *source))
}

const HOST_SOURCE: &str = "export default globalThis.__pholix_host;\n";

/// 模块源码表；`spider` 预先登记插件源码，避免模板再次下载插件。
#[derive(Clone, Default)]
pub struct ModuleRegistry {
    sources: Rc<RefCell<BTreeMap<String, String>>>,
}

impl ModuleRegistry {
    /// 登记一个模块名对应的源码。
    pub fn register(&self, name: &str, source: &str) {
        if let Ok(mut sources) = self.sources.try_borrow_mut() {
            sources.insert(name.to_owned(), source.to_owned());
        }
    }

    fn get(&self, name: &str) -> Option<String> {
        self.sources
            .try_borrow()
            .ok()
            .and_then(|sources| sources.get(name).cloned())
    }

    fn contains(&self, name: &str) -> bool {
        self.sources
            .try_borrow()
            .ok()
            .is_some_and(|sources| sources.contains_key(name))
    }
}

/// 预取 ES 模块依赖图：并发拉取相对 http(s) 依赖，抵消顺序加载的冷启动延迟。
///
/// 只做优化；失败的模块留给顺序加载器按原错误路径报告。
pub fn prefetch(registry: &ModuleRegistry, entry: &str, source: &str) {
    const MAX_DEPTH: usize = 6;
    const MAX_MODULES: usize = 48;
    let Some(pattern) = import_pattern() else {
        return;
    };
    let mut seen = BTreeSet::new();
    let mut frontier: Vec<(String, String)> = imports(source, entry, pattern);
    let mut fetched = 0_usize;
    for _ in 0..MAX_DEPTH {
        frontier.retain(|(name, _)| {
            is_remote(name) && !registry.contains(name) && seen.insert(name.clone())
        });
        if frontier.is_empty() || fetched >= MAX_MODULES {
            break;
        }
        frontier.truncate(MAX_MODULES - fetched);
        let count = frontier.len();
        fetched += count;
        let results = std::thread::scope(|scope| {
            let handles: Vec<_> = frontier
                .drain(..)
                .map(|(name, _)| {
                    scope.spawn(move || {
                        let result = fetch_module(&name);
                        (name, result)
                    })
                })
                .collect();
            handles
                .into_iter()
                .filter_map(|handle| handle.join().ok())
                .collect::<Vec<_>>()
        });
        frontier.clear();
        for (name, result) in results {
            let Ok(source) = result else {
                continue;
            };
            frontier.extend(imports(&source, &name, pattern));
            registry.register(&name, &source);
        }
    }
}

fn import_pattern() -> Option<&'static Regex> {
    static PATTERN: LazyLock<Option<Regex>> = LazyLock::new(|| {
        Regex::new(
            r#"(?:import|export)\s+(?:(?:[^;"']*?\s+from\s+)|(?:\*\s+from\s+))?["']([^"']+)["']"#,
        )
        .ok()
    });
    PATTERN.as_ref()
}

fn imports(source: &str, base: &str, pattern: &Regex) -> Vec<(String, String)> {
    pattern
        .captures_iter(source)
        .filter_map(|capture| capture.get(1))
        .map(|specifier| {
            let name = ModuleResolver::normalize(base, specifier.as_str());
            (name, base.to_owned())
        })
        .collect()
}

fn is_remote(name: &str) -> bool {
    name.starts_with("http://") || name.starts_with("https://")
}

/// 并发预取用 HTTP 拉取；超时短于顺序加载的 30s，失败后由加载器重试并报错。
fn fetch_module(name: &str) -> std::result::Result<String, String> {
    let client = pholix_net::http::HttpClient::new(&pholix_net::http::ClientConfig {
        read_timeout: Duration::from_secs(20),
        ..pholix_net::http::ClientConfig::default()
    })
    .map_err(|error| error.to_string())?;
    let mut request = pholix_net::http::Request::new(name);
    request.options.timeout_ms = 20_000;
    client
        .execute(&request)
        .map(|response| response.text())
        .map_err(|error| error.to_string())
}

/// 模块名解析器。
pub struct ModuleResolver;

impl ModuleResolver {
    fn normalize(base: &str, name: &str) -> String {
        if name == "catvod" {
            return "assets://js/lib/catvod.js".to_owned();
        }
        // Node 内置模块固定由 `pholix-node` 提供，不参与相对解析。
        if name.starts_with("node:") {
            return name.to_owned();
        }
        if name == "catvod:host" || name.contains("://") {
            return name.to_owned();
        }
        url::resolve(Some(base), Some(name))
    }
}

impl ResolverTrait for ModuleResolver {
    fn resolve<'js>(
        &mut self,
        _ctx: &Ctx<'js>,
        base: &str,
        name: &str,
        _attributes: Option<ImportAttributes<'js>>,
    ) -> Result<String> {
        Ok(Self::normalize(base, name))
    }
}

/// 模块加载器：内存表 → `catvod:host` → 内嵌资产 → http(s)。
pub struct ModuleLoader {
    registry: ModuleRegistry,
}

impl ModuleLoader {
    /// 使用给定的源码表。
    #[must_use]
    pub fn new(registry: ModuleRegistry) -> Self {
        Self { registry }
    }

    fn load_source(&self, name: &str) -> Result<String> {
        if let Some(source) = self.registry.get(name) {
            return Ok(source);
        }
        if name == "catvod:host" {
            return Ok(HOST_SOURCE.to_owned());
        }
        if name.starts_with("node:") {
            return pholix_node::module(name).ok_or_else(|| {
                Error::new_from_js_message(
                    "module",
                    "name",
                    format!(
                        "不支持的 Node 内置模块：{name}（可用：path/querystring/events/fs/zlib/buffer/crypto/http/https/url/os/process/timers/stream/assert/util/axios）"
                    ),
                )
            });
        }
        if let Some((_, source)) = ASSETS.iter().find(|(path, _)| *path == name) {
            return Ok((*source).to_owned());
        }
        if name.starts_with("http://") || name.starts_with("https://") {
            let client = pholix_net::http::HttpClient::new(&pholix_net::http::ClientConfig {
                read_timeout: std::time::Duration::from_secs(30),
                ..pholix_net::http::ClientConfig::default()
            })
            .map_err(|error| {
                Error::new_from_js_message("module", "http", format!("客户端初始化失败：{error}"))
            })?;
            let mut request = pholix_net::http::Request::new(name);
            request.options.timeout_ms = 30_000;
            let source = client
                .execute(&request)
                .map(|response| response.text())
                .map_err(|error| {
                    Error::new_from_js_message("module", "http", format!("{name}: {error}"))
                })?;
            self.registry.register(name, &source);
            return Ok(source);
        }
        Err(Error::new_from_js_message(
            "module",
            "name",
            format!("不支持的模块地址：{name}"),
        ))
    }
}

impl Loader for ModuleLoader {
    fn load<'js>(
        &mut self,
        ctx: &Ctx<'js>,
        name: &str,
        _attributes: Option<ImportAttributes<'js>>,
    ) -> Result<Module<'js, rquickjs::module::Declared>> {
        let source = self.load_source(name)?;
        Module::declare(ctx.clone(), name, source)
    }
}

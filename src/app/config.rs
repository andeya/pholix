//! 配置读取：候选路径、远程拉取、落盘缓存与 Web 地址栏入口。
//!
//! 从 `app.rs` 拆出；对 `app` 内其它子模块经 `app.rs` 再导出可见。

use super::*;

/// 配置候选：`PHOLIX_CONFIG` 优先，其次工作目录、共享存储与临时目录。
pub(crate) fn config_candidates() -> Vec<std::path::PathBuf> {
    let mut paths = Vec::new();
    if let Ok(path) = std::env::var("PHOLIX_CONFIG")
        && !path.trim().is_empty()
    {
        paths.push(path.into());
    }
    paths.push(std::path::PathBuf::from("config.json"));
    // iOS 沙盒：Home 目录在应用容器内，可写且随应用保留。
    if let Ok(home) = std::env::var("HOME") {
        let home = std::path::PathBuf::from(home);
        paths.push(home.join("Documents/config.json"));
        paths.push(home.join("Library/Application Support/config.json"));
    }
    // Android 模拟器/真机冒烟：包内 cwd 不可写，允许从共享存储或临时目录读取。
    paths.push(std::path::PathBuf::from(
        "/data/user/0/dev.pholix.app/files/config.json",
    ));
    paths.push(std::path::PathBuf::from(
        "/sdcard/Android/data/dev.pholix.app/files/config.json",
    ));
    paths.push(std::path::PathBuf::from("/sdcard/config.json"));
    paths.push(std::path::PathBuf::from(
        "/data/local/tmp/pholix-config.json",
    ));
    paths
}

/// node 配置地址：路径（忽略查询串/片段，先做 URL 解码）以 `/index.js.md5`
/// 或 `index.js.md5` 结尾。
#[cfg(not(target_arch = "wasm32"))]
pub(crate) fn is_node_config_url(url: &str) -> bool {
    let path = url.split(['?', '#']).next().unwrap_or_default();
    let decoded = catalog::percent_decode(path).to_ascii_lowercase();
    decoded.ends_with("/index.js.md5") || decoded == "index.js.md5"
}

/// node 配置契约加载：下载 `index.js`（配置地址去掉 `.md5`）与同目录 `index.config.js`，
/// 启动 bundle 后 `GET /config`，再映射为普通站点列表；映射出的站点
/// 都记下同一个 bundle 地址（`Site.bundle`），供 `catalog::node_bundle_url` 复用。
#[cfg(not(target_arch = "wasm32"))]
pub(crate) fn fetch_node_config(url: &str) -> Result<ConfigDocument, String> {
    let bundle = catalog::strip_md5_suffix(url);
    let source = catalog::fetch_text(&bundle)
        .ok_or_else(|| pholix_ui::tf!("config.download_failed", ("url", &bundle)))?;
    let options = pholix_js::spider::JsSpiderOptions {
        url: bundle.clone(),
        local_dir: catalog::data_dir(),
        timeout: pholix_js::spider::DEFAULT_TIMEOUT,
        ..pholix_js::spider::JsSpiderOptions::default()
    };
    let spider = pholix_js::spider::NodeSpider::spawn(&source, options)
        .map_err(|error| format!("Node 配置启动失败：{error}"))?;
    let raw = spider.config().map_err(|error| error.to_string())?;
    let mut config = pholix_core::config::transform_node_config(&raw)?;
    for site in &mut config.sites {
        if site.bundle.is_empty() {
            site.bundle.clone_from(&bundle);
        }
    }
    Ok(ConfigDocument::Vod(Box::new(config)))
}

/// 下载/读取子配置并解析；支持 http(s) 与本地路径。
pub(crate) fn fetch_config(url: &str) -> Result<ConfigDocument, String> {
    let text = if url.starts_with("http://") || url.starts_with("https://") {
        #[cfg(not(target_arch = "wasm32"))]
        if is_node_config_url(url) {
            return fetch_node_config(url);
        }
        let (url, text) = catalog::fetch_config_text(url)
            .ok_or_else(|| pholix_ui::tf!("config.download_failed", ("url", &url)))?;
        return pholix_core::config::parse_json_with_base(&text, &url)
            .map_err(|error| error.to_string());
    } else {
        #[cfg(not(target_arch = "wasm32"))]
        {
            let path = url.strip_prefix("file://").unwrap_or(url);
            std::fs::read_to_string(path)
                .map_err(|error| pholix_ui::tf!("config.read_failed", ("error", &error)))?
        }
        #[cfg(target_arch = "wasm32")]
        {
            return Err(pholix_ui::t!("config.web_local_unsupported").to_owned());
        }
    };
    pholix_core::config::parse_json_with_base(&text, url).map_err(|error| error.to_string())
}

/// 从 `Config` 表挑出与当前地址匹配的最新记录；地址为空或不是 http(s) 时不复用。
#[cfg(not(target_arch = "wasm32"))]
pub(crate) fn cached_config(
    records: &[pholix_store::model::ConfigRecord],
    url: &str,
) -> Option<VodConfig> {
    let url = url.trim();
    if !(url.starts_with("http://") || url.starts_with("https://")) {
        return None;
    }
    records
        .iter()
        .filter(|record| record.url.as_deref() == Some(url))
        .max_by_key(|record| record.time)
        .and_then(|record| record.json.as_deref())
        .and_then(|json| serde_json::from_str::<VodConfig>(json).ok())
}

/// `PHOLIX_CONFIG` 直接给 http(s) 地址时，当成只有一个候选的 Depot，交给选择页下载。
pub(crate) fn remote_depot(value: &str) -> Option<Depot> {
    let url = value.trim();
    if !(url.starts_with("http://") || url.starts_with("https://")) {
        return None;
    }
    Some(Depot {
        name: pholix_ui::t!("config.remote_name").to_owned(),
        url: url.to_owned(),
    })
}

/// 读本地配置；HTTP(S) 已在 `remote_depot` 处理。
pub(crate) fn read_config_file(value: &str) -> Option<String> {
    let path = value.strip_prefix("file://").unwrap_or(value);
    #[cfg(not(target_arch = "wasm32"))]
    {
        std::fs::read_to_string(path).ok()
    }
    #[cfg(target_arch = "wasm32")]
    {
        let _ = path;
        None
    }
}

/// 启动加载配置，同时保留最近一次读取/解析失败的原因（供首页空态展示）。
pub(crate) fn load_config_with_error() -> (ConfigDocument, Option<String>) {
    let prefs = load_settings();
    load_config_with_prefs(&prefs)
}

/// 先按偏好切换界面语言再读配置：自动生成的 Depot 名称与错误文案都要用当前语言，
/// 不能等到首屏 `with_home` 切语言后才翻译。
pub(crate) fn load_config_with_prefs(prefs: &Settings) -> (ConfigDocument, Option<String>) {
    pholix_ui::i18n::apply_language(&prefs.language);
    if !prefs.user_agent.trim().is_empty() {
        apply_user_agent(&prefs.user_agent);
    }
    load_config_preferring_with_error(&prefs.config_url)
}

/// 自动生成的配置项名称（「远程配置」/「URL 配置」）对应的词典 key；
/// 配置里用户自定义的名称返回 `None`。
pub(crate) fn generated_depot_key(name: &str) -> Option<pholix_ui::i18n::Key> {
    use pholix_ui::i18n;
    let locales = i18n::I18N.locales().len();
    [
        i18n::key("config.remote_name"),
        i18n::key("config.url_name"),
    ]
    .into_iter()
    .find(|key| (0..locales).any(|locale| i18n::I18N.text_in(locale, *key) == name))
}

/// 按给定地址优先加载配置；`PHOLIX_CONFIG` 仍然最优先。
#[cfg(test)]
pub(crate) fn load_config_preferring(config_url: &str) -> ConfigDocument {
    load_config_preferring_with_error(config_url).0
}

/// 按给定地址优先加载配置，并返回读取/解析失败原因；远程地址交给 Depot 选择页。
pub(crate) fn load_config_preferring_with_error(
    config_url: &str,
) -> (ConfigDocument, Option<String>) {
    #[cfg(target_arch = "wasm32")]
    if let Some(url) = web_config_url() {
        return match fetch_config(&url) {
            Ok(document) => (document, None),
            Err(error) => (
                ConfigDocument::Depot(vec![Depot {
                    name: pholix_ui::t!("config.url_name").to_owned(),
                    url,
                }]),
                Some(error),
            ),
        };
    }
    if let Ok(value) = std::env::var("PHOLIX_CONFIG")
        && let Some(depot) = remote_depot(&value)
    {
        return (ConfigDocument::Depot(vec![depot]), None);
    }
    let mut report_error = None;
    let url = config_url.trim();
    if !url.is_empty() {
        if let Some(depot) = remote_depot(url) {
            return (ConfigDocument::Depot(vec![depot]), None);
        }
        match read_config_file(url) {
            Some(text) => match parse_json(&text) {
                Ok(document) => return (document, None),
                Err(error) => {
                    return (ConfigDocument::Vod(Box::default()), Some(error.to_string()));
                }
            },
            None => {
                report_error = Some(pholix_ui::tf!(
                    "config.read_failed",
                    (
                        "error",
                        &pholix_ui::tf!("config.file_missing", ("url", &url))
                    )
                ));
            }
        }
    }
    let Some(text) = config_candidates()
        .into_iter()
        .find_map(|path| std::fs::read_to_string(path).ok())
    else {
        return (ConfigDocument::Vod(Box::default()), report_error);
    };
    match parse_json(&text) {
        Ok(document) => (document, None),
        Err(error) => (ConfigDocument::Vod(Box::default()), Some(error.to_string())),
    }
}

/// 内置推荐源地址列表：首次启动且没有用户配置时按序尝试，成功后缓存到数据目录。
///
/// 这是数据不是代码：换源只改这里。社区源随时可能失效，因此失败只进可重试空态。
/// debug 构建内置社区名气靠前、且采集规则在当前平台都能执行的源（见
/// `docs/sources-validation-plan.md`「内置源选取」）；release 不内置任何源，首页直接进
/// 空态引导，由用户自己填地址（中文域名由 HTTP 层按 IDNA 转 punycode）。
///
/// - Android 有系统 Java 运行时，可跑加固 JAR：饭太硬（社区公认最稳）在前。
/// - 其它平台的 JAR 站点只有未加固的可执行，因此以纯规则站点为主的荐片在前。
#[cfg(target_os = "android")]
pub(crate) const DEFAULT_CONFIG_URLS: &[&str] = if cfg!(debug_assertions) {
    &[
        "http://www.饭太硬.net/tv",
        "https://tv.203511.xyz/0821.json",
    ]
} else {
    &[]
};

#[cfg(not(target_os = "android"))]
pub(crate) const DEFAULT_CONFIG_URLS: &[&str] = if cfg!(debug_assertions) {
    &[
        "https://tv.203511.xyz/0821.json",
        "http://www.饭太硬.net/tv",
    ]
} else {
    &[]
};

/// 内置源缓存文件名（数据目录下）。
const DEFAULT_CONFIG_CACHE: &str = "default-config.json";
/// 内置源来源地址缓存：相对插件路径按它补全。
const DEFAULT_CONFIG_CACHE_URL: &str = "default-config.url";

/// 内置源地址列表；测试/冒烟可用 `PHOLIX_DEFAULT_CONFIG` 覆盖（空白分隔多个地址）。
pub(crate) fn default_config_urls() -> Vec<String> {
    if let Ok(value) = std::env::var("PHOLIX_DEFAULT_CONFIG") {
        let urls: Vec<String> = value
            .split_whitespace()
            .filter(|url| !url.is_empty())
            .map(str::to_owned)
            .collect();
        if !urls.is_empty() {
            return urls;
        }
    }
    DEFAULT_CONFIG_URLS
        .iter()
        .map(|url| (*url).to_owned())
        .collect()
}

/// 用户没有给出任何配置来源：没有 `PHOLIX_CONFIG`、没有设置里的地址、没有本地配置文件。
pub(crate) fn config_source_absent() -> bool {
    if std::env::var("PHOLIX_CONFIG").is_ok_and(|value| !value.trim().is_empty()) {
        return false;
    }
    if !load_settings().config_url.trim().is_empty() {
        return false;
    }
    // 用「读得到」而不是「文件存在」：存在但无权限（如 Android 共享目录）的配置
    // 既不会被载入，也不能挡住内置推荐源。
    !config_candidates()
        .into_iter()
        .any(|path| std::fs::read_to_string(path).is_ok())
}

/// 内置源拉取成功的产物：配置、原文与来源地址（相对路径按来源地址补全）。
#[derive(Debug)]
pub(crate) struct DefaultSource {
    pub(crate) config: VodConfig,
    pub(crate) text: String,
    pub(crate) url: String,
}

/// 按序尝试内置源地址：首个解析出站点的配置胜出，连同原文与地址一起返回。
pub(crate) fn default_config_from_urls(
    urls: &[String],
    fetch: impl Fn(&str) -> Option<String>,
) -> Result<DefaultSource, String> {
    let mut last_error = None;
    for url in urls {
        let Some(text) = fetch(url) else {
            last_error = Some(pholix_ui::t!("home.default_source_failed").to_owned());
            continue;
        };
        match pholix_core::config::parse_json_with_base(&text, url) {
            Ok(ConfigDocument::Vod(config)) if !config.sites.is_empty() => {
                return Ok(DefaultSource {
                    config: *config,
                    text,
                    url: url.clone(),
                });
            }
            Ok(ConfigDocument::Vod(_) | ConfigDocument::Depot(_)) => {
                last_error = Some(pholix_ui::t!("home.default_source_empty").to_owned());
            }
            Err(_) => {
                last_error = Some(pholix_ui::t!("home.default_source_failed").to_owned());
            }
        }
    }
    Err(last_error.unwrap_or_else(|| pholix_ui::t!("home.default_source_failed").to_owned()))
}

/// 读取上次成功下载的内置源配置（含来源地址）。
#[cfg(not(target_arch = "wasm32"))]
pub(crate) fn read_cached_default_config() -> Option<DefaultSource> {
    let dir = catalog::data_dir()?;
    read_cached_default_config_in(&dir)
}

/// 从指定目录读内置源缓存；空/坏/无站点/缺来源地址的缓存视为没有。
#[cfg(not(target_arch = "wasm32"))]
pub(crate) fn read_cached_default_config_in(dir: &std::path::Path) -> Option<DefaultSource> {
    let text = std::fs::read_to_string(dir.join(DEFAULT_CONFIG_CACHE)).ok()?;
    let url = std::fs::read_to_string(dir.join(DEFAULT_CONFIG_CACHE_URL))
        .ok()?
        .trim()
        .to_owned();
    if url.is_empty() {
        return None;
    }
    match pholix_core::config::parse_json_with_base(&text, &url).ok()? {
        ConfigDocument::Vod(config) if !config.sites.is_empty() => Some(DefaultSource {
            config: *config,
            text,
            url,
        }),
        _ => None,
    }
}

/// 读取内置源缓存（Web 无本地数据目录）。
#[cfg(target_arch = "wasm32")]
pub(crate) fn read_cached_default_config() -> Option<DefaultSource> {
    None
}

/// 写入内置源缓存（原文 + 来源地址）；失败不影响本次使用。
#[cfg(not(target_arch = "wasm32"))]
pub(crate) fn write_cached_default_config(source: &DefaultSource) {
    if let Some(dir) = catalog::data_dir() {
        write_cached_default_config_in(&dir, source);
    }
}

/// 把内置源原文与来源地址原子写入指定目录：先写 `.part` 再改名。
#[cfg(not(target_arch = "wasm32"))]
pub(crate) fn write_cached_default_config_in(dir: &std::path::Path, source: &DefaultSource) {
    use std::io::Write;
    let _ = std::fs::create_dir_all(dir);
    for (name, body) in [
        (DEFAULT_CONFIG_CACHE, source.text.as_str()),
        (DEFAULT_CONFIG_CACHE_URL, source.url.as_str()),
    ] {
        let path = dir.join(name);
        let part = dir.join(format!("{name}.part"));
        let written =
            std::fs::File::create(&part).and_then(|mut file| file.write_all(body.as_bytes()));
        if written.is_ok() {
            let _ = std::fs::rename(part, path);
        }
    }
}

/// 写入内置源缓存（Web 无本地数据目录，空操作）。
#[cfg(target_arch = "wasm32")]
pub(crate) fn write_cached_default_config(_source: &DefaultSource) {}

/// 后台拉取内置推荐源：首个成功解析的配置写缓存并交回 UI。
#[cfg(not(target_arch = "wasm32"))]
pub(crate) fn fetch_default_config(
    wake: Option<Waker>,
) -> Option<Receiver<Result<DefaultSource, String>>> {
    fetch_default_config_from(&default_config_urls(), wake)
}

/// 没有内置地址（release）时不起线程：调用方直接留在空态，不显示拉取失败。
#[cfg(not(target_arch = "wasm32"))]
pub(crate) fn fetch_default_config_from(
    urls: &[String],
    wake: Option<Waker>,
) -> Option<Receiver<Result<DefaultSource, String>>> {
    if urls.is_empty() {
        return None;
    }
    let urls = urls.to_vec();
    let (tx, rx) = mpsc::channel();
    std::thread::Builder::new()
        .name("pholix-default-source".to_owned())
        .spawn(move || {
            let result = default_config_from_urls(&urls, |url| {
                catalog::fetch_config_text(url).map(|(_, text)| text)
            });
            if let Ok(source) = &result {
                write_cached_default_config(source);
            }
            let _ = tx.send(result);
            if let Some(wake) = wake {
                wake();
            }
        })
        .ok()?;
    Some(rx)
}

/// Web 宿主没有后台线程与网络配置拉取：不自动载入内置源。
#[cfg(target_arch = "wasm32")]
pub(crate) fn fetch_default_config(
    _wake: Option<Waker>,
) -> Option<Receiver<Result<DefaultSource, String>>> {
    None
}

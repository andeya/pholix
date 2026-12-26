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

/// 下载/读取子配置并解析；支持 http(s) 与本地路径。
pub(crate) fn fetch_config(url: &str) -> Result<ConfigDocument, String> {
    let text = if url.starts_with("http://") || url.starts_with("https://") {
        catalog::fetch_text(url)
            .ok_or_else(|| pholix_ui::tf!("config.download_failed", ("url", &url)))?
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
    parse_json(&text).map_err(|error| error.to_string())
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
    if !prefs.user_agent.trim().is_empty() {
        apply_user_agent(&prefs.user_agent);
    }
    load_config_preferring_with_error(&prefs.config_url)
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

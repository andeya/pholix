//! 应用内更新：仓库/资产名、ABI 与下载目录。
//!
//! 从 `app.rs` 拆出；对 `app` 内其它子模块经 `app.rs` 再导出可见。

use super::*;

/// 默认更新仓库（GitHub `owner/name`）；可用 `PHOLIX_UPDATE_REPO` 覆盖。
pub(crate) const DEFAULT_UPDATE_REPO: &str = "andeya/pholix";

/// 当前更新仓库。
pub(crate) fn update_repo() -> String {
    std::env::var("PHOLIX_UPDATE_REPO")
        .ok()
        .filter(|value| !value.trim().is_empty())
        .unwrap_or_else(|| DEFAULT_UPDATE_REPO.to_owned())
}

/// 当前平台对应的更新资产名；可用 `PHOLIX_UPDATE_ASSET` 覆盖。
pub(crate) fn update_asset() -> String {
    if let Ok(asset) = std::env::var("PHOLIX_UPDATE_ASSET") {
        let asset = asset.trim();
        if !asset.is_empty() {
            return asset.to_owned();
        }
    }
    #[cfg(target_os = "android")]
    {
        return pholix_platform::update::apk_asset_name(android_abi());
    }
    #[cfg(target_os = "ios")]
    {
        return "Pholix-ios.zip".to_owned();
    }
    #[cfg(target_os = "macos")]
    {
        return "Pholix-macos.zip".to_owned();
    }
    #[cfg(target_os = "windows")]
    {
        return "Pholix-windows.zip".to_owned();
    }
    #[cfg(target_os = "linux")]
    {
        return "Pholix-linux.tar.gz".to_owned();
    }
    #[allow(unreachable_code)]
    "Pholix-web.zip".to_owned()
}

/// Android ABI 名（与 `rune-pkg` 产物一致）。
#[cfg(target_os = "android")]
pub(crate) fn android_abi() -> &'static str {
    match std::env::consts::ARCH {
        "aarch64" => "arm64-v8a",
        "arm" => "armeabi-v7a",
        "x86_64" => "x86_64",
        "x86" => "x86",
        _ => "arm64-v8a",
    }
}

/// 更新包缓存目录。
#[cfg(not(target_arch = "wasm32"))]
pub(crate) fn update_dir() -> std::path::PathBuf {
    catalog::data_dir()
        .unwrap_or_else(std::env::temp_dir)
        .join("updates")
}

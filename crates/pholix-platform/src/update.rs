//! 更新器平台层：拉取发布列表、流式下载并校验更新包、系统通知与安装动作。
//!
//! 纯逻辑（选择版本、说明分段、校验和）在 `pholix-core::update`；这里负责网络、磁盘与
//! 平台交互，并把「打开下载好的包」还是「打开发布页」交给宿主 `Tx` 执行。

use crate::PlatformError;

use pholix_core::update::{UpdatePackage, release_notes, select_release};
use pholix_net::http::HttpClient;
use pholix_net::http::Request;
use pholix_net::options::RequestOptions;
use serde_json::Value;

/// 检查到的可用更新。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReleaseInfo {
    pub package: UpdatePackage,
    pub notes: String,
    pub page_url: String,
}

/// GitHub releases API 地址；`repo` 形如 `owner/name`。
///
/// # Errors
/// 仓库为空或含空白/控制字符。
pub fn releases_url(repo: &str) -> Result<String, PlatformError> {
    let repo = repo.trim();
    if repo.is_empty() || repo.chars().any(|ch| ch.is_whitespace() || ch.is_control()) {
        return Err(PlatformError::new("更新仓库地址非法"));
    }
    Ok(format!(
        "https://api.github.com/repos/{repo}/releases?per_page=100"
    ))
}

/// Android 更新包资产名：`pholix-app-<abi>.apk`（与 `rune-dist` 产物同名，如 `pholix-app-arm64-v8a.apk`）。
#[must_use]
pub fn apk_asset_name(abi: &str) -> String {
    format!("pholix-app-{abi}.apk")
}

/// 解析 GitHub releases 响应，选出比 `current_version` 新的正式版并带出说明与发布页。
///
/// # Errors
/// JSON 非法、当前版本号非法或选中资产字段非法。
pub fn parse_release(
    releases_json: &str,
    current_version: &str,
    asset_name: &str,
    leanback: bool,
) -> Result<Option<ReleaseInfo>, PlatformError> {
    let value: Value = serde_json::from_str(releases_json)
        .map_err(|error| format!("解析更新列表失败：{error}"))?;
    let Some(package) = select_release(&value, current_version, asset_name)
        .map_err(|error| PlatformError::new(error.to_string()))?
    else {
        return Ok(None);
    };
    let release = value.as_array().and_then(|list| {
        list.iter().find(|release| {
            release
                .get("tag_name")
                .and_then(Value::as_str)
                .is_some_and(|tag| tag.trim_start_matches('v') == package.version)
        })
    });
    let notes = release
        .and_then(|release| release.get("body"))
        .and_then(Value::as_str)
        .map_or_else(String::new, |body| release_notes(body, leanback));
    let page_url = release
        .and_then(|release| release.get("html_url"))
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_owned();
    Ok(Some(ReleaseInfo {
        package,
        notes,
        page_url,
    }))
}

/// 拉取 releases JSON。
///
/// # Errors
/// 仓库非法、网络错误或非 2xx 响应。
pub fn fetch_releases(client: &HttpClient, repo: &str) -> Result<String, PlatformError> {
    let url = releases_url(repo)?;
    let mut options = RequestOptions::default();
    options.headers.insert(
        "Accept".to_owned(),
        "application/vnd.github+json".to_owned(),
    );
    let response = client
        .execute(&Request { url, options })
        .map_err(|error| format!("检查更新失败：{error}"))?;
    if !response.is_success() {
        return Err(PlatformError::new(format!(
            "检查更新失败：HTTP {}",
            response.status
        )));
    }
    Ok(response.text())
}

/// 检查更新：拉取发布列表并选出新版本；没有更新返回 `Ok(None)`。
///
/// # Errors
/// 网络、解析或资产字段错误。
pub fn check_releases(
    client: &HttpClient,
    repo: &str,
    current_version: &str,
    asset_name: &str,
    leanback: bool,
) -> Result<Option<ReleaseInfo>, PlatformError> {
    let text = fetch_releases(client, repo)?;
    parse_release(&text, current_version, asset_name, leanback)
}

/// 已缓存且校验通过的更新包路径；校验失败的文件会被删除。
#[cfg(not(target_arch = "wasm32"))]
#[must_use]
pub fn cached_package(
    package: &UpdatePackage,
    dir: &std::path::Path,
) -> Option<std::path::PathBuf> {
    let path = dir.join(package.file_name());
    if !path.is_file() {
        return None;
    }
    match package.verify_file(&path) {
        Ok(()) => Some(path),
        Err(_) => {
            let _ = std::fs::remove_file(&path);
            None
        }
    }
}

/// 流式下载更新包到 `dir`，支持 `.part` 续传、进度回调与取消；完成后校验大小/哈希。
///
/// # Errors
/// 目录/文件、网络、取消、大小或哈希错误。
#[cfg(not(target_arch = "wasm32"))]
pub fn download_package(
    client: &HttpClient,
    package: &UpdatePackage,
    dir: &std::path::Path,
    mut progress: impl FnMut(u64, u64),
    cancel: &std::sync::atomic::AtomicBool,
) -> Result<std::path::PathBuf, PlatformError> {
    use std::io::Write as _;
    use std::sync::atomic::Ordering;

    if cancel.load(Ordering::Relaxed) {
        return Err(PlatformError::new("已取消更新下载"));
    }
    std::fs::create_dir_all(dir).map_err(|error| format!("创建更新目录失败：{error}"))?;
    let target = dir.join(package.file_name());
    if package.verify_file(&target).is_ok() {
        progress(package.size, package.size);
        return Ok(target);
    }
    let _ = std::fs::remove_file(&target);
    let part = pholix_net::download::part_path(&target);
    let mut offset = std::fs::metadata(&part).map_or(0, |meta| meta.len());
    if offset > package.size {
        let _ = std::fs::remove_file(&part);
        offset = 0;
    }
    if offset == package.size {
        std::fs::rename(&part, &target).map_err(|error| format!("保存更新包失败：{error}"))?;
        if let Err(error) = package.verify_file(&target) {
            let _ = std::fs::remove_file(&target);
            return Err(PlatformError::new(error.to_string()));
        }
        progress(package.size, package.size);
        return Ok(target);
    }
    let mut options = RequestOptions {
        timeout_ms: 60_000,
        ..RequestOptions::default()
    };
    if offset > 0 {
        options
            .headers
            .insert("Range".to_owned(), format!("bytes={offset}-"));
    }
    let mut stream = client
        .open_stream(&Request {
            url: package.url.clone(),
            options,
        })
        .map_err(|error| format!("下载更新失败：{error}"))?;
    if !(200..300).contains(&stream.status) {
        return Err(PlatformError::new(format!(
            "下载更新失败：HTTP {}",
            stream.status
        )));
    }
    let append = offset > 0 && stream.status == 206;
    let mut file = if append {
        std::fs::OpenOptions::new().append(true).open(&part)
    } else {
        offset = 0;
        std::fs::OpenOptions::new()
            .create(true)
            .truncate(true)
            .write(true)
            .open(&part)
    }
    .map_err(|error| format!("保存更新包失败：{error}"))?;
    let mut buffer = vec![0_u8; 64 * 1024];
    let mut written = offset;
    loop {
        if cancel.load(Ordering::Relaxed) {
            let _ = file.flush();
            return Err(PlatformError::new("已取消更新下载"));
        }
        let read = stream
            .read(&mut buffer)
            .map_err(|error| format!("下载更新失败：{error}"))?;
        if read == 0 {
            break;
        }
        written = written.saturating_add(read as u64);
        if written > package.size {
            drop(file);
            let _ = std::fs::remove_file(&part);
            return Err(PlatformError::new("更新包大小不匹配"));
        }
        file.write_all(&buffer[..read])
            .map_err(|error| format!("保存更新包失败：{error}"))?;
        progress(written, package.size);
    }
    file.flush()
        .map_err(|error| format!("保存更新包失败：{error}"))?;
    drop(file);
    if written != package.size {
        return Err(PlatformError::new("更新包下载不完整"));
    }
    std::fs::rename(&part, &target).map_err(|error| format!("保存更新包失败：{error}"))?;
    if let Err(error) = package.verify_file(&target) {
        let _ = std::fs::remove_file(&target);
        return Err(PlatformError::new(error.to_string()));
    }
    progress(package.size, package.size);
    Ok(target)
}

/// 安装更新时交给宿主 `Tx` 的动作。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum InstallAction {
    /// 用系统默认应用打开已下载的更新包（桌面）。
    OpenPath(std::path::PathBuf),
    /// 交给 `PackageInstaller` 安装已下载的 APK（Android）。
    InstallApk(std::path::PathBuf),
    /// 打开发布页/下载页（Web 等没有安装接口时）。
    OpenUrl(String),
}

/// 选择安装动作：桌面打开已下载的包，Android 走系统安装器，其余平台打开发布页。
#[must_use]
pub fn install_action(package_path: Option<&std::path::Path>, page_url: &str) -> InstallAction {
    #[cfg(any(target_os = "macos", target_os = "windows", target_os = "linux"))]
    if let Some(path) = package_path {
        return InstallAction::OpenPath(path.to_owned());
    }
    #[cfg(target_os = "android")]
    if let Some(path) = package_path {
        return InstallAction::InstallApk(path.to_owned());
    }
    let _ = package_path;
    InstallAction::OpenUrl(page_url.to_owned())
}

/// 系统通知是否可用。
#[must_use]
pub fn notifications_available() -> bool {
    crate::notify::available()
}

/// 发送更新通知；系统不允许时返回 `false`。
pub fn notify_update(title: &str, body: &str) -> bool {
    crate::notify::post("pholix-update", title, body)
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, reason = "测试断言用 unwrap 失败即失败")]

    use super::*;

    const RELEASES: &str = r##"[
        {"tag_name":"v1.0.0","draft":false,"prerelease":false,"html_url":"https://example.com/old",
         "body":"old","assets":[{"name":"pholix-app-arm64-v8a.apk","state":"uploaded","size":10,"browser_download_url":"https://example.com/old.apk"}]},
        {"tag_name":"v1.2.0","draft":false,"prerelease":false,"html_url":"https://example.com/new",
         "body":"# 電視版 1.2.0\n* 修复播放\n# 手機版 1.2.0\n* 手机修复","assets":[{"name":"pholix-app-arm64-v8a.apk","state":"uploaded","size":20,"browser_download_url":"https://example.com/new.apk","digest":"sha256:aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa"}]}
    ]"##;

    #[test]
    fn parse_release_picks_newer_build_with_notes_and_page() {
        let info = parse_release(RELEASES, "1.0.0", "pholix-app-arm64-v8a.apk", true)
            .unwrap()
            .unwrap();
        assert_eq!(info.package.version, "1.2.0");
        assert_eq!(info.package.url, "https://example.com/new.apk");
        assert_eq!(info.package.size, 20);
        assert_eq!(info.notes, "• 修复播放");
        assert_eq!(info.page_url, "https://example.com/new");
        assert!(
            parse_release(RELEASES, "1.2.0", "pholix-app-arm64-v8a.apk", true)
                .unwrap()
                .is_none()
        );
        assert!(parse_release("not json", "1.0.0", "pholix-app-arm64-v8a.apk", true).is_err());
    }

    #[test]
    fn releases_url_and_asset_name_validate_inputs() {
        assert_eq!(
            releases_url("owner/name").unwrap(),
            "https://api.github.com/repos/owner/name/releases?per_page=100"
        );
        assert!(releases_url(" ").is_err());
        assert!(releases_url("owner/name extra").is_err());
        assert_eq!(apk_asset_name("arm64-v8a"), "pholix-app-arm64-v8a.apk");
        assert_eq!(apk_asset_name("armeabi-v7a"), "pholix-app-armeabi-v7a.apk");
    }

    #[test]
    fn cached_package_removes_invalid_files() {
        let dir =
            std::env::temp_dir().join(format!("pholix-platform-cache-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let package = UpdatePackage::new("1.2.0", "https://example.com/a.apk", 4, "").unwrap();
        let path = dir.join(package.file_name());
        std::fs::write(&path, b"bad").unwrap();
        assert_eq!(cached_package(&package, &dir), None);
        assert!(!path.exists());
        std::fs::write(&path, b"abcd").unwrap();
        assert_eq!(cached_package(&package, &dir), Some(path.clone()));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn install_action_opens_path_on_desktop_and_url_elsewhere() {
        let path = std::path::Path::new("/tmp/update.apk");
        let action = install_action(Some(path), "https://example.com/release");
        #[cfg(any(target_os = "macos", target_os = "windows", target_os = "linux"))]
        assert_eq!(action, InstallAction::OpenPath(path.to_owned()));
        #[cfg(not(any(target_os = "macos", target_os = "windows", target_os = "linux")))]
        assert_eq!(
            action,
            InstallAction::OpenUrl("https://example.com/release".to_owned())
        );
        assert_eq!(
            install_action(None, "https://example.com/release"),
            InstallAction::OpenUrl("https://example.com/release".to_owned())
        );
    }

    #[cfg(not(target_arch = "wasm32"))]
    #[test]
    fn download_package_resumes_verifies_and_reports_progress() {
        use std::io::{Read as _, Write as _};
        use std::net::TcpListener;
        use std::sync::atomic::AtomicBool;
        use std::sync::{Arc, Mutex};

        let body = b"hello update".to_vec();
        let listener = TcpListener::bind(("127.0.0.1", 0)).unwrap();
        let addr = listener.local_addr().unwrap();
        let seen_range = Arc::new(Mutex::new(None::<String>));
        let seen = Arc::clone(&seen_range);
        let full = body.clone();
        let server = std::thread::spawn(move || {
            let (mut stream, _) = listener.accept().unwrap();
            let mut request = [0_u8; 2048];
            let read = stream.read(&mut request).unwrap();
            let text = String::from_utf8_lossy(&request[..read]).into_owned();
            let range = text.lines().find_map(|line| {
                let (name, value) = line.split_once(':')?;
                name.eq_ignore_ascii_case("range")
                    .then(|| value.trim().to_owned())
            });
            *seen.lock().unwrap() = range.clone();
            let start = range
                .and_then(|value| {
                    value
                        .strip_prefix("bytes=")?
                        .strip_suffix('-')?
                        .parse::<usize>()
                        .ok()
                })
                .unwrap_or(0);
            let part = &full[start..];
            let status = if start > 0 {
                "206 Partial Content"
            } else {
                "200 OK"
            };
            let head = format!(
                "HTTP/1.1 {status}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                part.len()
            );
            stream.write_all(head.as_bytes()).unwrap();
            stream.write_all(part).unwrap();
        });
        let dir =
            std::env::temp_dir().join(format!("pholix-platform-download-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let package = UpdatePackage::new(
            "1.2.0",
            format!("http://{addr}/update.apk"),
            body.len() as u64,
            "",
        )
        .unwrap();
        let part = pholix_net::download::part_path(&dir.join(package.file_name()));
        std::fs::write(&part, &body[..5]).unwrap();
        let client = HttpClient::new(&pholix_net::http::ClientConfig::default()).unwrap();
        let cancel = AtomicBool::new(false);
        let mut progress = Vec::new();
        let path = download_package(
            &client,
            &package,
            &dir,
            |done, total| progress.push((done, total)),
            &cancel,
        )
        .unwrap();
        server.join().unwrap();
        assert_eq!(std::fs::read(&path).unwrap(), body);
        assert_eq!(*seen_range.lock().unwrap(), Some("bytes=5-".to_owned()));
        assert_eq!(
            progress.last().copied(),
            Some((body.len() as u64, body.len() as u64))
        );
        assert!(!part.exists());

        let cancel = AtomicBool::new(true);
        let _ = std::fs::remove_file(&path);
        let error = download_package(&client, &package, &dir, |_, _| {}, &cancel);
        assert_eq!(error, Err(PlatformError::new("已取消更新下载")));
        let _ = std::fs::remove_dir_all(&dir);
    }
}

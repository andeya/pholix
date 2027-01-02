//! Windows 安装形态的用户可见入口：窗口/任务栏图标与桌面快捷方式。
//!
//! - **图标**：rune-dist 在链接期把 `packaging/windows/pholix.ico` 以 `RT_GROUP_ICON` 名称 1
//!   内嵌进 exe；Rune 不会自动读取 exe 的图标（见 `set_app_icon_choice` 文档），因此显式
//!   `set_app_icon_resource` 来接管标题栏、任务栏与 Alt+Tab。
//! - **桌面快捷方式**：rune 安装器只在显式 `--desktop-shortcut` 时建桌面 `.lnk`，双击
//!   `setup.exe` 走默认参数不会建。安装版首次启动补齐并写标记；标记存在后不再复原，
//!   用户自己删掉快捷方式就保持删除。卸载时 rune 按同一文件名一并清理。

use std::path::{Path, PathBuf};

/// 图标组序号：与 rune-dist `win_res` 生成 `.res` 时的 `RT_GROUP_ICON` 名称一致（固定为 1）。
#[cfg(windows)]
const ICON_GROUP_ID: u16 = 1;

/// 处理过桌面快捷方式后留在安装根的标记文件名。
pub(crate) const SHORTCUT_MARKER: &str = "desktop-shortcut";

/// 一次桌面快捷方式修复要碰的路径与动作。
pub(crate) struct ShortcutPlan {
    /// 桌面 `.lnk` 路径。
    pub link: PathBuf,
    /// 安装根的完成标记。
    pub marker: PathBuf,
    /// 链接缺失、需要创建。
    pub create: bool,
}

/// 决策：仅当「安装器注册过的副本」且「从未处理过」时返回计划。
///
/// - 未安装（`cargo run` 或便携目录，`installed == false`）→ 不碰桌面。
/// - 标记已写 → 不碰（用户删掉快捷方式就保持删除）。
/// - `.lnk` 已存在 → 只写标记（安装器自己已建，不重复覆盖）。
pub(crate) fn shortcut_plan(
    desktop: &Path,
    file_name: &str,
    root: &Path,
    installed: bool,
    marker_exists: bool,
    link_exists: bool,
) -> Option<ShortcutPlan> {
    if !installed || marker_exists {
        return None;
    }
    Some(ShortcutPlan {
        link: desktop.join(file_name),
        marker: root.join(SHORTCUT_MARKER),
        create: !link_exists,
    })
}

/// Windows 启动前：接管 exe 内嵌图标，并补齐安装版缺失的桌面快捷方式。
#[cfg(windows)]
pub(crate) fn startup() {
    rune::set_app_icon_resource(ICON_GROUP_ID);
    heal_desktop_shortcut();
}

#[cfg(windows)]
fn heal_desktop_shortcut() {
    use rune_update::win_install::receipt;
    // 不 canonicalize：Windows 会得到 `\\?\` 前缀，和注册表里的 InstallLocation 对不上。
    let Ok(exe) = std::env::current_exe() else {
        return;
    };
    let Some(root) = exe.parent() else {
        return;
    };
    let spec = product_spec(&exe, root);
    let installed = receipt::installed_by_setup(&spec, root);
    let Some(desktop) = rune_update::win_install::folders::desktop() else {
        return;
    };
    let Ok(file_name) = spec.shortcut_file_name() else {
        return;
    };
    let Some(plan) = shortcut_plan(
        &desktop,
        &file_name,
        root,
        installed,
        root.join(SHORTCUT_MARKER).is_file(),
        desktop.join(&file_name).is_file(),
    ) else {
        return;
    };
    if plan.create {
        let workdir =
            rune_update::win_install::folders::profile().unwrap_or_else(|| root.to_path_buf());
        let created = rune_update::win_install::shortcut::create(
            &plan.link,
            &exe,
            &spec.app_id,
            Some(spec.toast_activator().as_str()),
            &spec.name,
            &workdir,
        );
        if let Err(err) = created {
            // 失败不写标记，下次启动重试。
            eprintln!("desktop shortcut {}: {err}", plan.link.display());
            return;
        }
        rune_update::win_install::folders::associations_changed();
    }
    if let Err(err) = std::fs::write(&plan.marker, []) {
        eprintln!("desktop shortcut marker {}: {err}", plan.marker.display());
    }
}

/// 运行副本的安装标识：名字/包 ID 与 `rune.toml [bundle]` 一致，快捷方式名以 install.json 为准。
#[cfg(windows)]
fn product_spec(exe: &Path, root: &Path) -> rune_update::win_install::ProductSpec {
    let exe_name = exe.file_name().map_or_else(
        || "pholix.exe".to_owned(),
        |name| name.to_string_lossy().into_owned(),
    );
    let mut spec = rune_update::win_install::ProductSpec::new(
        super::APP_NAME,
        super::APP_ID,
        exe_name,
        env!("CARGO_PKG_VERSION"),
    );
    if let Some(basename) = rune_update::win_install::receipt::read_receipt_associations(root)
        .and_then(|associations| associations.shortcut_basename)
    {
        spec = spec.with_shortcut_basename(basename);
    }
    spec
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, reason = "测试断言用 unwrap 失败即失败")]

    use super::*;

    /// Windows 安装器按 `rune.toml [bundle]` 的 name/id 命名快捷方式、写卸载项；
    /// 运行时 `ProductSpec` 用 [`APP_NAME`]/[`APP_ID`]，不一致会生成第二个快捷方式或对不上注册表。
    #[cfg(any(target_os = "windows", target_os = "linux", target_os = "macos"))]
    #[test]
    fn packaging_name_and_id_match_bundle_config() {
        let text = include_str!("../../rune.toml");
        assert_eq!(
            bundle_field(text, "name").as_deref(),
            Some(crate::app::APP_NAME)
        );
        assert_eq!(
            bundle_field(text, "id").as_deref(),
            Some(crate::app::APP_ID)
        );
    }

    /// 读 `[bundle]` 节里的 `key = "value"`（值可带行尾注释）；其它节忽略。
    #[cfg(any(target_os = "windows", target_os = "linux", target_os = "macos"))]
    fn bundle_field(text: &str, key: &str) -> Option<String> {
        let mut in_bundle = false;
        for line in text.lines() {
            let line = line.trim();
            if line.starts_with('[') {
                in_bundle = line == "[bundle]";
                continue;
            }
            if !in_bundle {
                continue;
            }
            let Some((name, value)) = line.split_once('=') else {
                continue;
            };
            if name.trim() == key {
                let value = value.split('#').next().unwrap_or_default().trim();
                return Some(value.trim_matches('"').to_owned());
            }
        }
        None
    }

    fn plan_in(installed: bool, marker: bool, link: bool) -> Option<(bool, PathBuf)> {
        shortcut_plan(
            Path::new("/home/u/Desktop"),
            "Pholix.lnk",
            Path::new("/installs/Pholix"),
            installed,
            marker,
            link,
        )
        .map(|plan| (plan.create, plan.marker))
    }

    #[test]
    fn creates_only_for_installed_copies() {
        assert_eq!(
            plan_in(true, false, false),
            Some((true, PathBuf::from("/installs/Pholix/desktop-shortcut")))
        );
        assert_eq!(
            plan_in(false, false, false),
            None,
            "便携目录/cargo run 不碰桌面"
        );
    }

    #[test]
    fn keeps_user_deleted_shortcuts_deleted() {
        assert_eq!(plan_in(true, true, false), None, "标记已写就不再复原");
    }

    #[test]
    fn existing_link_is_only_marked() {
        let (create, marker) = plan_in(true, false, true).unwrap();
        assert!(!create);
        assert_eq!(
            marker,
            PathBuf::from(format!("/installs/Pholix/{SHORTCUT_MARKER}"))
        );
    }

    #[test]
    fn link_and_marker_paths_join_expected_names() {
        let plan = shortcut_plan(
            Path::new("/d"),
            "Pholix.lnk",
            Path::new("/r"),
            true,
            false,
            false,
        )
        .unwrap();
        assert_eq!(plan.link, PathBuf::from("/d/Pholix.lnk"));
        assert_eq!(plan.marker, PathBuf::from("/r/desktop-shortcut"));
    }
}

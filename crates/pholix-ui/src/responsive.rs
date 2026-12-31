//! 设备类断点：同一套界面在手机 / 平板·/ 桌面·Web 自适应。
//!
//! 阈值集中在此文件，是唯一来源；页面只读 [`DeviceClass`] 与 [`columns`]，
//! 不各自硬编码宽度判断。

/// 视口宽度归入的设备类。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DeviceClass {
    /// 手机竖屏：单列 + 底部导航。
    Compact,
    /// 平板 / 电视：侧栏 + 多列海报。
    Medium,
    /// 桌面 / 宽屏 Web：侧栏 + 更宽内容区。
    Expanded,
}

impl DeviceClass {
    /// 顶部/底部导航是否占用主内容区（Compact 用底部，其余用左侧栏）。
    #[must_use]
    pub fn uses_bottom_nav(self) -> bool {
        matches!(self, Self::Compact)
    }

    /// 左侧导航栏宽度（Compact 无侧栏，返回 0）。
    #[must_use]
    pub fn sidebar_width(self) -> f32 {
        match self {
            Self::Compact => 0.0,
            Self::Medium => 200.0,
            Self::Expanded => 220.0,
        }
    }

    /// 内容区最大宽度（Expanded 居中留白，避免宽屏拉成长条）。
    #[must_use]
    pub fn content_max_width(self) -> f32 {
        match self {
            Self::Compact => f32::INFINITY,
            Self::Medium => 1000.0,
            Self::Expanded => 1200.0,
        }
    }
}

/// 按视口宽度（逻辑点）归入设备类。
///
/// 只看宽度：横屏手机（宽 ≥ 600）同样容得下侧栏，高度不参与判断。
#[must_use]
pub fn classify(width: f32) -> DeviceClass {
    if width < 600.0 {
        DeviceClass::Compact
    } else if width < 1024.0 {
        DeviceClass::Medium
    } else {
        DeviceClass::Expanded
    }
}

/// 海报墙列数：与设备类绑定，避免各页面重复计算。
#[must_use]
pub fn columns(class: DeviceClass) -> usize {
    match class {
        DeviceClass::Compact => 2,
        DeviceClass::Medium => 4,
        DeviceClass::Expanded => 6,
    }
}

/// 当前 view 的设备类：读窗口实际尺寸（Rune 会在尺寸变化时重建 view），
/// view 之外（单测、无窗口）回落到 `Medium`。
#[must_use]
pub fn current() -> DeviceClass {
    match rune::memo::window_size() {
        Some((w, _)) => classify(w),
        None => DeviceClass::Medium,
    }
}

/// 当前 view 的海报墙列数。
#[must_use]
pub fn current_columns() -> usize {
    columns(current())
}

/// 桌面类平台（实体键盘 + 指针）才显示快捷键图例；
/// 手机触屏与电视遥控器上这些按键提示是噪音。
#[must_use]
pub fn show_shortcuts() -> bool {
    !current().uses_bottom_nav() && has_physical_keyboard() && !uses_leanback_nav()
}

/// 是否是有悬停指针的设备：桌面三系统与 Web（手机触屏没有 hover）。
///
/// 卡片上的悬停播放键只在有 hover 的设备启用点击：触屏上它不可见，
/// 不能让它截走卡片中央的点击（那会误触发播放而不是打开详情）。
#[must_use]
pub fn has_hover_pointer() -> bool {
    cfg!(any(
        target_os = "macos",
        target_os = "windows",
        target_os = "linux",
        target_arch = "wasm32"
    ))
}

/// 当前目标平台是否有实体键盘：桌面三系统与 Web。
fn has_physical_keyboard() -> bool {
    cfg!(any(
        target_os = "macos",
        target_os = "windows",
        target_os = "linux",
        target_arch = "wasm32"
    ))
}

/// 是否需要在页面内自绘 TV 软键盘。
///
/// - 桌面/Web：实体键盘，直接键入。
/// - 手机竖屏（Compact）：系统输入法（Rune 集成 IME）。
/// - Android 电视/大屏：没有系统输入法，必须用自绘软键盘。
///
/// 桌面/无头取证可用 `PHOLIX_TV_KEYBOARD=1` 强制走自绘软键盘（配合 `PHOLIX_LEANBACK=1`）。
#[must_use]
pub fn needs_soft_keyboard() -> bool {
    if std::env::var("PHOLIX_TV_KEYBOARD").is_ok_and(|value| {
        let value = value.trim();
        !value.is_empty() && value != "0"
    }) {
        return true;
    }
    !current().uses_bottom_nav() && cfg!(target_os = "android")
}

/// Android 大屏端（电视、横屏平板）没有可点击的侧栏与实体键盘，
/// 首页需要一排方向键可达的顶层入口，顶层页需要可返回的返回键。
///
/// 桌面/无头取证可用 `PHOLIX_LEANBACK=1` 强制走电视布局，验证遥控交互。
#[must_use]
pub fn uses_leanback_nav() -> bool {
    if std::env::var("PHOLIX_LEANBACK").is_ok_and(|value| {
        let value = value.trim();
        !value.is_empty() && value != "0"
    }) {
        return true;
    }
    leanback_nav(current(), cfg!(target_os = "android"))
}

fn leanback_nav(class: DeviceClass, android: bool) -> bool {
    android && !class.uses_bottom_nav()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn classifies_the_three_device_classes() {
        assert_eq!(classify(390.0), DeviceClass::Compact);
        assert_eq!(classify(960.0), DeviceClass::Medium);
        assert_eq!(classify(1920.0), DeviceClass::Expanded);
        // 宽 ≥ 600 的横屏手机同样容得下侧栏：高度不参与判断。
        assert_eq!(classify(844.0), DeviceClass::Medium);
        assert_eq!(classify(599.0), DeviceClass::Compact);
    }

    #[test]
    fn columns_follow_the_device_class() {
        assert_eq!(columns(DeviceClass::Compact), 2);
        assert_eq!(columns(DeviceClass::Medium), 4);
        assert_eq!(columns(DeviceClass::Expanded), 6);
    }

    #[test]
    fn compact_uses_bottom_nav_and_has_no_sidebar() {
        let compact = DeviceClass::Compact;
        assert!(compact.uses_bottom_nav());
        assert_eq!(compact.sidebar_width(), 0.0);
        assert!(!DeviceClass::Expanded.uses_bottom_nav());
        assert_eq!(DeviceClass::Expanded.sidebar_width(), 220.0);
        assert_eq!(DeviceClass::Medium.sidebar_width(), 200.0);
    }

    #[test]
    fn leanback_nav_is_only_for_android_big_screens() {
        assert!(
            !leanback_nav(DeviceClass::Compact, true),
            "手机竖屏有底部导航"
        );
        assert!(
            !leanback_nav(DeviceClass::Medium, false),
            "桌面与 iPad 有侧栏"
        );
        assert!(
            leanback_nav(DeviceClass::Medium, true),
            "Android 大屏/电视需要页内导航"
        );
        assert!(leanback_nav(DeviceClass::Expanded, true));
    }

    #[test]
    fn keyboard_follows_the_platform() {
        if cfg!(any(
            target_os = "macos",
            target_os = "windows",
            target_os = "linux",
            target_arch = "wasm32"
        )) {
            // 桌面/Web 永远有实体键盘，不需要自绘 TV 软键盘。
            assert!(!needs_soft_keyboard());
        }
        if cfg!(target_os = "android") {
            // Android 只有非 Compact 的大屏（电视/平板）才自绘软键盘。
            assert_eq!(needs_soft_keyboard(), !current().uses_bottom_nav());
        }
    }
}

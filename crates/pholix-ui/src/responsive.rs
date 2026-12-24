//! 设备类断点：同一套界面在手机 / 平板·TV / 桌面·Web 自适应。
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
            Self::Medium => 180.0,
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
    }
}

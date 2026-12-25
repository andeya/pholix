//! 设计系统 token 入口：把 `rune-kit` 的 [`Kit`] 暴露给各页面。
//!
//! 只取 `rune-kit-core` 的 `Kit::neutral(dark)`（与既有 `rune::tok::theme` 同源 token），
//! 让页面拿到颜色/字号/圆角/阴影角色；不引入 `studio` 等重型特性，避免 wasm 包体膨胀。

use rune_kit::Kit;

/// 当前主题的 token 束：深色/浅色由系统外观或设置页决定。
///
/// 只供 [`crate::Theme::new`] 构造视图上下文；页面一律从 `Theme::kit()` 取 token，
/// 不要另行传入布尔值构造，否则外观改动会漏掉这些调用点。
pub(crate) fn kit(dark: bool) -> Kit {
    Kit::neutral(dark)
}

/// 页面背景色：只画背景的根节点（如应用外壳）用；取 TV `splash_background` 对应的调色板底色。
#[must_use]
pub fn page_background(dark: bool) -> rune::Color {
    crate::tv::Palette::new(dark).screen
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn kit_follows_the_appearance() {
        assert!(kit(true).dark);
        assert!(!kit(false).dark);
    }
}

//! 主题入口：颜色一律取 [`crate::tv::Palette`]，页面与外壳共用同一套明暗调色板。
//!
//! 早期这里还转出过 `rune-kit` 的 token 束，与 `tv::Palette` 形成两套并行配色；
//! 现已统一收敛到 `tv::Palette` 一套语义角色，本模块只保留页面底色这类壳层快捷入口。

/// 页面背景色：只画背景的根节点（如应用外壳）用；取对应的调色板底色。
#[must_use]
pub fn page_background(dark: bool) -> rune::Color {
    crate::tv::Palette::new(dark).screen
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn page_background_follows_the_appearance() {
        assert_ne!(page_background(true), page_background(false));
        assert_eq!(page_background(true), crate::tv::Palette::new(true).screen);
    }
}

//! 设计系统、主题、焦点与通用组件；唯一允许依赖 rune-kit 的领域 UI 层。

use rune::tok::{self, type_};
use rune::{Cx, El, col, text};

/// 列表光标：越界移动被夹住，空列表保持 0。
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct ListCursor {
    index: usize,
    len: usize,
}

impl ListCursor {
    #[must_use]
    pub fn new(len: usize) -> Self {
        Self { index: 0, len }
    }

    #[must_use]
    pub fn index(&self) -> usize {
        self.index
    }

    #[must_use]
    pub fn len(&self) -> usize {
        self.len
    }

    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.len == 0
    }

    /// 重建列表：保留旧下标，超出新长度时夹到末尾。
    pub fn reset(&mut self, len: usize) {
        self.len = len;
        self.index = self.index.min(len.saturating_sub(1));
    }

    /// 下一个；已到末尾返回 `false`。
    pub fn move_next(&mut self) -> bool {
        if self.index + 1 >= self.len {
            return false;
        }
        self.index += 1;
        true
    }

    /// 上一个；已在开头返回 `false`。
    pub fn move_prev(&mut self) -> bool {
        if self.index == 0 {
            return false;
        }
        self.index -= 1;
        true
    }

    /// 当前选中项在列表中的位置；空列表为 `None`。
    #[must_use]
    pub fn selected(&self) -> Option<usize> {
        (self.index < self.len).then_some(self.index)
    }
}

/// 页面骨架：标题 + 内容，统一背景/间距。
#[must_use]
pub fn page(title: &str, cx: &mut Cx<()>, body: El) -> El {
    let t = tok::theme(cx.system_dark());
    col()
        .w_full()
        .h_full()
        .fill(t.bg)
        .gap(16.0)
        .px(24.0)
        .py(24.0)
        .child(
            text(title.to_owned())
                .key("page-title")
                .font(type_::TITLE)
                .color(t.text),
        )
        .child(body)
}

/// 菜单行：选中项用强调色背景，普通项透明。
#[must_use]
pub fn menu_row(label: &str, selected: bool, key: String, cx: &mut Cx<()>) -> El {
    let t = tok::theme(cx.system_dark());
    let fill = if selected { t.indicator } else { t.bg };
    let color = if selected { t.bg } else { t.text };
    col()
        .key(key)
        .w_full()
        .h(40.0)
        .radius(6.0)
        .fill(fill)
        .center()
        .child(text(label.to_owned()).font(type_::BODY).color(color))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cursor_clamps_and_reports_moves() {
        let mut cursor = ListCursor::new(3);
        assert_eq!(cursor.selected(), Some(0));
        assert!(!cursor.move_prev());
        assert!(cursor.move_next());
        assert_eq!(cursor.index(), 1);
        cursor.reset(1);
        assert_eq!(cursor.index(), 0);
        cursor.reset(0);
        assert_eq!(cursor.selected(), None);
        assert!(!cursor.move_next());
        assert!(!cursor.move_prev());
    }
}

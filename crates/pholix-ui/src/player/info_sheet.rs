//! 播放信息浮层：底部滑入的标题栏 + 标签/值行列表 + 关闭按钮。
//!
//! 行内容由宿主组装（片名、来源、分辨率、音轨、比例、倍速、地址等）；组件只统一
//! 浮层容器、行布局与 key，关闭时发 [`PlayerAction::Back`] 由宿主收起最上层浮层。

use rune::{Color, El, row, text};

use super::{PlayerAction, PlayerHost, glass_icon_button};
use crate::tv::{self, Palette};
use crate::{Theme, sheet, sheet_body, sheet_header};

/// 播放信息的一行。
pub struct PlayerInfoRow<'a> {
    /// 行标识，拼进行 key `player-info-row-{id}` 与无障碍标签。
    pub id: &'a str,
    /// 左侧标签。
    pub label: &'a str,
    /// 右侧内容（最多 3 行，超长换行）。
    pub value: &'a str,
}

/// 播放信息浮层输入。
pub struct PlayerInfoSheet<'a> {
    /// 浮层标题（key `player-info-title`）。
    pub title: &'a str,
    /// 关闭按钮的无障碍文案（如「关闭」）。
    pub close: &'a str,
    /// 按显示顺序排列的信息行。
    pub rows: &'a [PlayerInfoRow<'a>],
}

/// 渲染播放信息浮层（整层 key `player-info-sheet`）。
///
/// 头部 key `player-info-header`，标题 key `player-info-title`，关闭按钮 key
/// `player-info-close`（发 [`PlayerAction::Back`]），行容器 key `player-info-rows`，
/// 每行 key `player-info-row-{id}`。
pub fn info_sheet<S: PlayerHost>(props: &PlayerInfoSheet<'_>, theme: &Theme) -> El {
    let pal = theme.tv();
    let mut body = sheet_body("player-info-rows", 10.0);
    for item in props.rows {
        body = body.child(info_row(item.id, item.label, item.value, pal));
    }
    let header = sheet_header(
        "player-info-header",
        "player-info-title",
        props.title,
        glass_icon_button::<S>(
            props.close,
            crate::icons::close(18.0, Color::WHITE),
            "player-info-close",
            PlayerAction::Back,
        ),
        None,
        pal,
    );
    sheet("player-info-sheet", header, body, theme)
}

/// 播放信息的一行：左侧固定宽灰标签、右侧多行内容。
fn info_row(id: &str, label: &str, value: &str, pal: Palette) -> El {
    row()
        .key(format!("player-info-row-{id}"))
        .w_full()
        .items_start()
        .gap(16.0)
        .child(
            text(label.to_owned())
                .w(120.0)
                .font(tv::badge_style())
                .color(pal.ink_muted),
        )
        .child(
            text(value.to_owned())
                .grow(1.0)
                .min_w(0.0)
                .max_lines(3)
                .font(tv::label_style())
                .color(pal.ink),
        )
}

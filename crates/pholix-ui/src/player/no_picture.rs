//! 无画面提示：设备无法显示视频画面时的居中占位与可选缓冲进度。
//!
//! 典型场景是纯音频流或当前平台不支持视频画面：标题 + 说明居中显示；正在缓冲时
//! 追加进度圈与缓冲文案。整层铺满宿主给的舞台，由宿主决定是否挂载。

use rune::{Align, Color, El, col, el, row, text};

use crate::Theme;
use crate::tv;

/// 无画面提示的文案。
pub struct PlayerNoPictureLabels<'a> {
    pub title: &'a str,
    pub body: &'a str,
    /// 缓冲时进度圈右侧的文案。
    pub buffering: &'a str,
}

/// 无画面提示一帧输入。
pub struct PlayerNoPicture<'a> {
    /// 是否在提示下方显示进度圈与缓冲文案。
    pub buffering: bool,
    pub labels: &'a PlayerNoPictureLabels<'a>,
}

/// 渲染铺满舞台的居中无画面提示（整层 key `player-no-picture`）。
///
/// 标题 key `player-no-picture-title`、说明 key `player-no-picture-body`；
/// 缓冲文案 key `player-buffering-text`，进度圈 key `loading-spinner`。
pub fn no_picture(props: &PlayerNoPicture<'_>, theme: &Theme) -> El {
    let mut column = col()
        .items_center()
        .gap(10.0)
        .px(24.0)
        .max_w(560.0)
        .child(
            text(props.labels.title.to_owned())
                .key("player-no-picture-title")
                .font(tv::section_style())
                .color(Color::WHITE)
                .align(Align::Center)
                .wrap(),
        )
        .child(
            text(props.labels.body.to_owned())
                .key("player-no-picture-body")
                .font(tv::label_style())
                .color(Color::WHITE.alpha(0.64))
                .align(Align::Center)
                .wrap(),
        );
    if props.buffering {
        column = column.child(
            row()
                .gap(8.0)
                .items_center()
                .child(crate::loading_indicator(theme))
                .child(
                    text(props.labels.buffering.to_owned())
                        .key("player-buffering-text")
                        .font(tv::label_style())
                        .color(Color::WHITE.alpha(0.86)),
                ),
        );
    }
    el().key("player-no-picture")
        .w_full()
        .h_full()
        .center()
        .child(column)
}

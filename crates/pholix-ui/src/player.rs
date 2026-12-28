//! 标准播放器控制条：Rune 生态通用组件。
//!
//! 只画底部 chrome（进度条 + 控制行），不持有播放器与业务状态：宿主传入
//! [`PlayerChrome`] 数据并实现 [`PlayerHost`] 接住 [`PlayerAction`]，任何 Rune 应用
//! 都可以用同一套布局与交互做播放页。

use rune::{Color, Drag, El, TextStyle, Tx, col, el, row, text};

use crate::Theme;
use crate::tv::{self, PAGE_PAD, PAGE_PAD_COMPACT};

/// 控制条发出的用户动作；宿主把它映射成自己的事件或直接改状态。
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum PlayerAction {
    /// 播放 / 暂停。
    Toggle,
    Prev,
    Next,
    /// 相对当前进度快退/快进（秒，负数后退）。
    SeekBy(i32),
    /// 无障碍或点击轨道直接跳转（秒）。
    SeekTo(f64),
    /// 无障碍步进：一次总时长的 1/20。
    Step(i32),
    ToggleMute,
    ToggleRate,
    ToggleSubtitle,
    ToggleDanmaku,
    OpenEpisodes,
    OpenLines,
    ToggleMore,
    /// 鼠标进入/离开音量区：桌面端原地展开或收起音量滑块。
    VolumeHover(bool),
    /// 进入（`true`）或退出（`false`）全屏。
    SetFullscreen(bool),
}

/// 宿主状态实现的动作接收器；组件不依赖宿主的具体状态类型。
pub trait PlayerHost: 'static {
    fn player_action(&mut self, action: PlayerAction, tx: &mut Tx);
    /// 进度条拖动：横向位置换算进度由宿主完成。
    fn player_scrub_drag(&mut self, drag: &mut Drag, tx: &mut Tx);
    /// 音量滑块拖动：横向位置换算音量由宿主完成。
    fn player_volume_drag(&mut self, drag: &mut Drag, tx: &mut Tx);
}

/// 控制条文案；由宿主按当前语言传入，组件本身不读 i18n 目录。
pub struct PlayerLabels<'a> {
    pub play: &'a str,
    pub pause: &'a str,
    pub resume: &'a str,
    pub prev: &'a str,
    pub next: &'a str,
    pub rewind: &'a str,
    pub forward: &'a str,
    pub mute: &'a str,
    pub unmute: &'a str,
    pub scrub: &'a str,
    pub volume: &'a str,
    pub subtitle: &'a str,
    pub danmaku: &'a str,
    pub episodes: &'a str,
    pub lines: &'a str,
    pub more: &'a str,
    pub less: &'a str,
    pub fullscreen: &'a str,
    pub exit_fullscreen: &'a str,
}

/// 控制条一帧的输入数据。
pub struct PlayerChrome<'a> {
    /// 当前显示位置（秒）；拖动预览时宿主传预览位置。
    pub position: f64,
    /// 总时长（秒）；直播或未知为 `None`。
    pub duration: Option<f64>,
    /// 拖动预览位置；`Some` 时进度条加粗并放大圆点。
    pub scrub_preview: Option<f64>,
    /// 无障碍进度描述（如「00:12 / 01:23」）。
    pub scrub_line: &'a str,
    pub playing: bool,
    pub live: bool,
    pub muted: bool,
    /// 当前音量（0..1）；静音时宿主传 0。
    pub volume: f32,
    /// 桌面端音量滑块是否展开（悬停音量区时展开）。
    pub volume_open: bool,
    pub rate: f32,
    pub rate_label: &'a str,
    pub subtitle_on: bool,
    pub danmaku_on: bool,
    pub has_episodes: bool,
    pub has_lines: bool,
    /// 是否有上一集（或上一台）；没有时上一集按钮置灰不可点。
    pub has_prev: bool,
    /// 是否有下一集（或下一台）；没有时下一集按钮置灰不可点。
    pub has_next: bool,
    /// 当前是否全屏，决定全屏按钮文案与动作方向。
    pub fullscreen: bool,
    pub more_open: bool,
    pub compact: bool,
    pub labels: &'a PlayerLabels<'a>,
}

fn clock(seconds: f64) -> String {
    let seconds = if seconds.is_finite() && seconds > 0.0 {
        seconds as i64
    } else {
        0
    };
    format!("{:02}:{:02}", seconds / 60, seconds % 60)
}

fn press<S: PlayerHost>(action: PlayerAction) -> impl Fn(&mut S, &mut Tx) + 'static {
    move |state: &mut S, tx: &mut Tx| state.player_action(action, tx)
}

/// 图标按钮：无常态底色，悬停出现半透明圆底（对齐主流播放器）。
///
/// `enabled=false` 时箭头变灰且不挂点击处理（无上一集/下一集）。
fn icon_button<S: PlayerHost>(
    label: &str,
    glyph: &str,
    key: &str,
    action: PlayerAction,
    enabled: bool,
) -> El {
    let mut button = el()
        .key(key.to_owned())
        .w(40.0)
        .h(40.0)
        .radius(crate::tv::RADIUS_PILL)
        .fill(Color::TRANSPARENT)
        .center()
        .role("button")
        .label(label.to_owned())
        .child(
            text(glyph.to_owned())
                .font(TextStyle::new(14.0, 700.0))
                .color(Color::WHITE.alpha(if enabled { 0.92 } else { 0.28 })),
        );
    if enabled {
        button = button
            .hover(Color::WHITE.alpha(0.16))
            .on_press(press::<S>(action));
    }
    button
}

/// 主播放键：底栏唯一实心圆，桌面 56pt、手机 48pt。
fn primary_button<S: PlayerHost>(
    label: &str,
    glyph: &str,
    key: &str,
    action: PlayerAction,
    compact: bool,
    theme: &Theme,
) -> El {
    let pal = theme.tv();
    let size = if compact { 48.0 } else { 56.0 };
    el().key(key.to_owned())
        .w(size)
        .h(size)
        .radius(size / 2.0)
        .fill(pal.primary)
        .hover(pal.primary)
        .center()
        .role("button")
        .label(label.to_owned())
        .child(
            text(glyph.to_owned())
                .font(TextStyle::new(if compact { 20.0 } else { 22.0 }, 700.0))
                .color(pal.on_primary),
        )
        .on_press(press::<S>(action))
}

/// 快退/快进：箭头 + 10 秒数字，无常态底色。
fn skip_button<S: PlayerHost>(label: &str, glyph: &str, key: &str, action: PlayerAction) -> El {
    el().key(key.to_owned())
        .w(40.0)
        .h(40.0)
        .radius(crate::tv::RADIUS_PILL)
        .fill(Color::TRANSPARENT)
        .hover(Color::WHITE.alpha(0.16))
        .center()
        .role("button")
        .label(label.to_owned())
        .child(
            row()
                .gap(1.0)
                .items_center()
                .child(
                    text(glyph.to_owned())
                        .font(TextStyle::new(15.0, 700.0))
                        .color(Color::WHITE.alpha(0.92)),
                )
                .child(
                    text("10")
                        .font(TextStyle::new(10.0, 700.0))
                        .color(Color::WHITE.alpha(0.92)),
                ),
        )
        .on_press(press::<S>(action))
}

/// 文字按钮：开启态用半透明底 + 主色加粗，其余透明底，不再整排实心胶囊。
fn text_button<S: PlayerHost>(
    label: &str,
    key: &str,
    action: PlayerAction,
    active: bool,
    compact: bool,
    theme: &Theme,
) -> El {
    let pal = theme.tv();
    el().key(key.to_owned())
        .h(40.0)
        .px(if compact { 10.0 } else { 12.0 })
        .radius(crate::tv::RADIUS_PILL)
        .fill(if active {
            Color::WHITE.alpha(0.16)
        } else {
            Color::TRANSPARENT
        })
        .hover(Color::WHITE.alpha(0.16))
        .center()
        .role("button")
        .label(label.to_owned())
        .child(
            text(label.to_owned())
                .font(TextStyle::new(
                    if compact { 13.0 } else { 14.0 },
                    if active { 700.0 } else { 500.0 },
                ))
                .color(if active {
                    pal.primary
                } else {
                    Color::WHITE.alpha(0.86)
                })
                .max_lines(1),
        )
        .on_press(press::<S>(action))
}

fn scrub<S: PlayerHost>(props: &PlayerChrome<'_>, theme: &Theme) -> El {
    let pal = theme.tv();
    let position = props.position;
    let duration = props.duration;
    let progress = duration
        .filter(|duration| *duration > 0.0)
        .map_or(0.0, |duration| (position / duration).clamp(0.0, 1.0)) as f32;
    let active = props.scrub_preview.is_some();
    let track_h = if active { 5.0 } else { 3.0 };
    let knob = if active { 14.0 } else { 10.0 };
    let track = row()
        .key("player-scrub-track")
        .w_full()
        .h(track_h)
        .radius(track_h / 2.0)
        .fill(Color::WHITE.alpha(0.24))
        .items_center()
        .child(
            row()
                .key("player-scrub-fill")
                .h_full()
                .w_frac(progress)
                .min_w(knob)
                .radius(track_h / 2.0)
                .fill(pal.primary)
                .justify_end()
                .items_center()
                .child(
                    el().key("player-scrub-knob")
                        .w(knob)
                        .h(knob)
                        .radius(knob / 2.0)
                        .fill(Color::WHITE),
                ),
        );
    col()
        .key("player-scrub")
        .w_full()
        .role("slider")
        .label(props.labels.scrub.to_owned())
        .range_value(position, 0.0, duration.unwrap_or(0.0).max(1e-6))
        .range_step(duration.map_or(1.0, |duration| (duration / 20.0).clamp(0.1, 5.0)))
        .a11y_value(props.scrub_line.to_owned())
        .on_step(|state: &mut S, steps: i32, tx: &mut Tx| {
            state.player_action(PlayerAction::Step(steps), tx);
        })
        .on_set_value(|state: &mut S, value: f64, tx: &mut Tx| {
            state.player_action(PlayerAction::SeekTo(value), tx);
        })
        .on_drag(|state: &mut S, drag: &mut Drag, tx: &mut Tx| {
            state.player_scrub_drag(drag, tx);
        })
        // 视觉轨道很细，但整条可拖热区放大到 28pt，桌面鼠标与手机触摸都够好点。
        .child(
            el().key("player-scrub-hit")
                .w_full()
                .h(28.0)
                .center_y()
                .child(track),
        )
}

/// 音量滑块：只在桌面端悬停音量区时原地展开，不常驻底栏。
fn volume_slider<S: PlayerHost>(props: &PlayerChrome<'_>) -> El {
    let volume = props.volume.clamp(0.0, 1.0);
    el().key("player-volume")
        .w(72.0)
        .h(24.0)
        .center_y()
        .role("slider")
        .label(props.labels.volume.to_owned())
        .range_value(f64::from(volume), 0.0, 1.0)
        .range_step(0.05)
        .on_drag(|state: &mut S, drag: &mut Drag, tx: &mut Tx| {
            state.player_volume_drag(drag, tx);
        })
        .child(
            row()
                .key("player-volume-track")
                .w_full()
                .h(4.0)
                .radius(2.0)
                .fill(Color::WHITE.alpha(0.28))
                .items_center()
                .child(
                    row()
                        .key("player-volume-fill")
                        .h_full()
                        .w_frac(volume)
                        .min_w(8.0)
                        .radius(2.0)
                        .fill(Color::WHITE)
                        .justify_end()
                        .items_center()
                        .child(
                            el().key("player-volume-knob")
                                .w(12.0)
                                .h(12.0)
                                .radius(6.0)
                                .fill(Color::WHITE),
                        ),
                ),
        )
}

fn time_row(props: &PlayerChrome<'_>) -> El {
    let time = row()
        .key("player-time-row")
        .items_center()
        .gap(4.0)
        .center_y();
    if props.live {
        return time.child(
            text(format!("LIVE  {}", clock(props.position)))
                .key("player-scrub-text")
                .font(tv::label_style())
                .color(Color::WHITE.alpha(0.72)),
        );
    }
    let total = props.duration.map_or_else(|| "--:--".to_owned(), clock);
    time.child(
        text(clock(props.position))
            .key("player-scrub-text")
            .font(TextStyle::new(12.0, 600.0))
            .color(Color::WHITE.alpha(0.92)),
    )
    .child(
        text("/")
            .font(TextStyle::new(12.0, 500.0))
            .color(Color::WHITE.alpha(0.45)),
    )
    .child(
        text(total)
            .key("player-time-total")
            .font(tv::label_style())
            .color(Color::WHITE.alpha(0.62)),
    )
}

/// 渲染播放器底部控制条：全宽渐变工具条，与舞台同背景相连。
///
/// 桌面一行：进度条 → 主控（上一集/快退/播放/快进/下一集）+ 时间 → 右侧快捷开关；
/// 手机：时间单独一行左对齐，快捷开关只留字幕/弹幕/选集/设置。
pub fn chrome<S: PlayerHost>(props: &PlayerChrome<'_>, theme: &Theme) -> El {
    let compact = props.compact;
    let pad = if compact { PAGE_PAD_COMPACT } else { PAGE_PAD };
    let toggle_label = if props.playing {
        props.labels.pause
    } else if props.position <= 0.0 {
        props.labels.play
    } else {
        props.labels.resume
    };
    let toggle_glyph = if props.playing { "Ⅱ" } else { "▶" };
    let mut controls = row()
        .key("player-controls")
        .gap(if compact { 2.0 } else { 4.0 })
        .items_center()
        .child(icon_button::<S>(
            props.labels.prev,
            "◀◀",
            "player-prev",
            PlayerAction::Prev,
            props.has_prev,
        ));
    if !compact {
        controls = controls.child(skip_button::<S>(
            props.labels.rewind,
            "↺",
            "player-rewind",
            PlayerAction::SeekBy(-10),
        ));
    }
    controls = controls.child(primary_button::<S>(
        toggle_label,
        toggle_glyph,
        "player-toggle",
        PlayerAction::Toggle,
        compact,
        theme,
    ));
    if !compact {
        controls = controls.child(skip_button::<S>(
            props.labels.forward,
            "↻",
            "player-forward",
            PlayerAction::SeekBy(10),
        ));
    }
    controls = controls.child(icon_button::<S>(
        props.labels.next,
        "▶▶",
        "player-next",
        PlayerAction::Next,
        props.has_next,
    ));

    let mut actions = row()
        .key("player-dock-actions")
        .items_center()
        .gap(if compact { 2.0 } else { 4.0 });
    if !compact {
        // 桌面音量区：喇叭按钮 + 悬停原地展开的滑块（不悬停时不占位，底栏只有一条进度条）。
        let mut sound = row()
            .key("player-sound")
            .items_center()
            .gap(4.0)
            .child(text_button::<S>(
                if props.muted {
                    props.labels.unmute
                } else {
                    props.labels.mute
                },
                "player-mute",
                PlayerAction::ToggleMute,
                props.muted,
                compact,
                theme,
            ));
        if props.volume_open {
            sound = sound.child(volume_slider::<S>(props));
        }
        sound = sound.on_hover_change(|state: &mut S, hovered: bool, tx: &mut Tx| {
            state.player_action(PlayerAction::VolumeHover(hovered), tx);
        });
        actions = actions.child(sound);
    }
    if !props.live {
        if !compact {
            actions = actions.child(text_button::<S>(
                props.rate_label,
                "player-speed",
                PlayerAction::ToggleRate,
                (props.rate - 1.0).abs() > 0.01,
                compact,
                theme,
            ));
        }
        actions = actions
            .child(text_button::<S>(
                props.labels.subtitle,
                "player-subtitle-toggle",
                PlayerAction::ToggleSubtitle,
                props.subtitle_on,
                compact,
                theme,
            ))
            .child(text_button::<S>(
                props.labels.danmaku,
                "player-danmaku-toggle",
                PlayerAction::ToggleDanmaku,
                props.danmaku_on,
                compact,
                theme,
            ));
        if props.has_episodes {
            actions = actions.child(text_button::<S>(
                props.labels.episodes,
                "player-episodes",
                PlayerAction::OpenEpisodes,
                false,
                compact,
                theme,
            ));
            if !compact {
                actions = actions.child(text_button::<S>(
                    props.labels.lines,
                    "player-lines",
                    PlayerAction::OpenLines,
                    false,
                    compact,
                    theme,
                ));
            }
        }
        actions = actions.child(text_button::<S>(
            if props.more_open {
                props.labels.less
            } else {
                props.labels.more
            },
            "player-more",
            PlayerAction::ToggleMore,
            props.more_open,
            compact,
            theme,
        ));
    } else if compact {
        actions = actions.child(text_button::<S>(
            if props.muted {
                props.labels.unmute
            } else {
                props.labels.mute
            },
            "player-mute",
            PlayerAction::ToggleMute,
            props.muted,
            compact,
            theme,
        ));
    }
    if !compact {
        actions = actions.child(text_button::<S>(
            if props.fullscreen {
                props.labels.exit_fullscreen
            } else {
                props.labels.fullscreen
            },
            "player-fullscreen",
            PlayerAction::SetFullscreen(!props.fullscreen),
            props.fullscreen,
            compact,
            theme,
        ));
    }

    let mut dock = col()
        .key("player-dock")
        .w_full()
        .gap(if compact { 2.0 } else { 4.0 })
        .px(pad)
        .pt(10.0)
        .pb(10.0)
        .gradient(Color::TRANSPARENT, Color::BLACK)
        .child(scrub::<S>(props, theme));
    // 手机窄屏放不下主控旁的时间，单独一行左对齐；桌面与主流播放器一致紧跟主控。
    if compact {
        dock = dock.child(
            row()
                .key("player-time-line")
                .w_full()
                .child(time_row(props)),
        );
    }
    let mut controls_row = row()
        .key("player-controls-row")
        .w_full()
        .items_center()
        .gap(if compact { 4.0 } else { 8.0 })
        .child(controls);
    if !compact {
        controls_row = controls_row.child(time_row(props));
    }
    dock.child(controls_row.child(el().grow(1.0)).child(actions))
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, reason = "测试断言用 unwrap 失败即失败")]

    use std::cell::RefCell;
    use std::rc::Rc;

    use super::*;
    use crate::Taps;

    #[derive(Default)]
    struct Host {
        actions: Rc<RefCell<Vec<PlayerAction>>>,
    }

    impl PlayerHost for Host {
        fn player_action(&mut self, action: PlayerAction, _tx: &mut Tx) {
            self.actions.borrow_mut().push(action);
        }
        fn player_scrub_drag(&mut self, _drag: &mut Drag, _tx: &mut Tx) {}
        fn player_volume_drag(&mut self, _drag: &mut Drag, _tx: &mut Tx) {}
    }

    fn labels() -> PlayerLabels<'static> {
        PlayerLabels {
            play: "播放",
            pause: "暂停",
            resume: "继续",
            prev: "上一集",
            next: "下一集",
            rewind: "快退",
            forward: "快进",
            mute: "静音",
            unmute: "取消静音",
            scrub: "进度",
            volume: "音量",
            subtitle: "字幕",
            danmaku: "弹幕",
            episodes: "选集",
            lines: "线路",
            more: "设置",
            less: "收起",
            fullscreen: "全屏",
            exit_fullscreen: "退出全屏",
        }
    }

    fn chrome_of(compact: bool) -> El {
        let labels = labels();
        let props = PlayerChrome {
            position: 30.0,
            duration: Some(120.0),
            scrub_preview: None,
            scrub_line: "00:30 / 02:00",
            playing: true,
            live: false,
            muted: false,
            volume: 0.8,
            volume_open: false,
            rate: 1.0,
            rate_label: "1x",
            subtitle_on: true,
            danmaku_on: false,
            has_episodes: true,
            has_lines: true,
            has_prev: true,
            has_next: true,
            fullscreen: false,
            more_open: false,
            compact,
            labels: &labels,
        };
        let theme = Theme::new(true, &Taps::new());
        chrome::<Host>(&props, &theme)
    }

    #[test]
    fn chrome_emits_actions_for_every_control() {
        fn view(_host: &Host, _cx: &mut rune::Cx<Host>) -> El {
            chrome_of(false)
        }
        let host = Host::default();
        let actions = host.actions.clone();
        let mut rt = rune::Runtime::new(host, view, (960.0, 600.0), rune::Env::new(true, 2.0));
        rt.frame(0.0);
        for key in [
            "player-dock",
            "player-scrub",
            "player-scrub-track",
            "player-controls-row",
            "player-controls",
            "player-prev",
            "player-rewind",
            "player-toggle",
            "player-forward",
            "player-next",
            "player-dock-actions",
            "player-mute",
            "player-speed",
            "player-subtitle-toggle",
            "player-danmaku-toggle",
            "player-episodes",
            "player-lines",
            "player-more",
            "player-fullscreen",
            "player-scrub-text",
            "player-time-total",
        ] {
            assert!(rt.find(key).is_some(), "{key} 必须可定位");
        }
        for (key, expected) in [
            ("player-toggle", PlayerAction::Toggle),
            ("player-prev", PlayerAction::Prev),
            ("player-next", PlayerAction::Next),
            ("player-rewind", PlayerAction::SeekBy(-10)),
            ("player-forward", PlayerAction::SeekBy(10)),
            ("player-mute", PlayerAction::ToggleMute),
            ("player-speed", PlayerAction::ToggleRate),
            ("player-subtitle-toggle", PlayerAction::ToggleSubtitle),
            ("player-danmaku-toggle", PlayerAction::ToggleDanmaku),
            ("player-episodes", PlayerAction::OpenEpisodes),
            ("player-lines", PlayerAction::OpenLines),
            ("player-more", PlayerAction::ToggleMore),
            ("player-fullscreen", PlayerAction::SetFullscreen(true)),
        ] {
            rt.click(key);
            rt.frame(0.1);
            assert_eq!(actions.borrow().last().copied(), Some(expected), "{key}");
        }
    }

    #[test]
    fn desktop_volume_slider_expands_only_when_open() {
        fn closed(_host: &Host, _cx: &mut rune::Cx<Host>) -> El {
            chrome_of(false)
        }
        let mut rt = rune::Runtime::new(
            Host::default(),
            closed,
            (960.0, 600.0),
            rune::Env::new(true, 2.0),
        );
        rt.frame(0.0);
        assert!(
            rt.find("player-volume").is_none(),
            "不悬停时底栏不显示音量滑块"
        );
        assert!(rt.find("player-sound").is_some());

        fn open(_host: &Host, _cx: &mut rune::Cx<Host>) -> El {
            let labels = labels();
            let props = PlayerChrome {
                position: 30.0,
                duration: Some(120.0),
                scrub_preview: None,
                scrub_line: "00:30 / 02:00",
                playing: true,
                live: false,
                muted: false,
                volume: 0.8,
                volume_open: true,
                rate: 1.0,
                rate_label: "1x",
                subtitle_on: true,
                danmaku_on: false,
                has_episodes: true,
                has_lines: true,
                has_prev: true,
                has_next: true,
                fullscreen: false,
                more_open: false,
                compact: false,
                labels: &labels,
            };
            chrome::<Host>(&props, &Theme::new(true, &Taps::new()))
        }
        let mut rt = rune::Runtime::new(
            Host::default(),
            open,
            (960.0, 600.0),
            rune::Env::new(true, 2.0),
        );
        rt.frame(0.0);
        for key in ["player-volume", "player-volume-track", "player-volume-knob"] {
            assert!(rt.find(key).is_some(), "展开后 {key} 可定位");
        }
    }

    #[test]
    fn compact_chrome_keeps_time_and_hides_desktop_only_controls() {
        fn view(_host: &Host, _cx: &mut rune::Cx<Host>) -> El {
            chrome_of(true)
        }
        let host = Host::default();
        let mut rt = rune::Runtime::new(host, view, (390.0, 844.0), rune::Env::new(true, 2.0));
        rt.frame(0.0);
        for key in [
            "player-prev",
            "player-toggle",
            "player-next",
            "player-time-line",
            "player-subtitle-toggle",
            "player-danmaku-toggle",
            "player-episodes",
            "player-more",
        ] {
            let (x, y) = rt.find(key).unwrap_or_else(|| panic!("{key} 必须可定位"));
            assert!(x < 390.0 && y < 844.0, "{key} 在手机首屏内");
        }
        assert!(rt.find("player-mute").is_none(), "手机静音收进设置面板");
        assert!(rt.find("player-speed").is_none(), "手机不显示倍速按钮");
        assert!(rt.find("player-rewind").is_none(), "手机不显示快退快进");
        assert!(rt.find("player-lines").is_none(), "手机线路进选集浮层");
        assert!(
            rt.find("player-fullscreen").is_none(),
            "手机底栏不挤全屏按钮"
        );
    }

    #[test]
    fn disabled_prev_and_next_ignore_clicks() {
        fn view(_host: &Host, _cx: &mut rune::Cx<Host>) -> El {
            let labels = labels();
            let props = PlayerChrome {
                position: 0.0,
                duration: Some(120.0),
                scrub_preview: None,
                scrub_line: "00:00 / 02:00",
                playing: false,
                live: false,
                muted: false,
                volume: 0.8,
                volume_open: false,
                rate: 1.0,
                rate_label: "1x",
                subtitle_on: false,
                danmaku_on: false,
                has_episodes: true,
                has_lines: true,
                has_prev: false,
                has_next: false,
                fullscreen: true,
                more_open: false,
                compact: false,
                labels: &labels,
            };
            chrome::<Host>(&props, &Theme::new(true, &Taps::new()))
        }
        let host = Host::default();
        let actions = host.actions.clone();
        let mut rt = rune::Runtime::new(host, view, (960.0, 600.0), rune::Env::new(true, 2.0));
        rt.frame(0.0);
        assert!(rt.find("player-prev").is_some(), "禁用时按钮仍占位");
        assert!(rt.find("player-next").is_some(), "禁用时按钮仍占位");
        rt.click("player-prev");
        rt.click("player-next");
        rt.frame(0.1);
        assert!(
            actions.borrow().is_empty(),
            "没有上一集/下一集时点击不发动作"
        );
        rt.click("player-fullscreen");
        rt.frame(0.2);
        assert_eq!(
            actions.borrow().last().copied(),
            Some(PlayerAction::SetFullscreen(false)),
            "全屏时全屏按钮发出退出全屏"
        );
    }
}

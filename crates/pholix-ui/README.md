# pholix-ui

Pholix 的设计系统与 Rune 通用播放器组件。播放器组件**只画界面、不持有播放器与业务状态**——
宿主传入一帧数据、实现一个小 trait，就能得到桌面与手机两套自适应布局的完整播放页外壳。

## 组件一览

| 组件 | 入口 | 作用 |
|---|---|---|
| 底部控制坞 | `player::chrome` | 进度条、时间、主控、快捷开关与全屏/旋转 |
| 顶栏 | `player::topbar` | 顶部渐变遮罩、返回、标题/副标题、投屏/信息/收藏/旋转/锁屏；锁定时只留解锁按钮 |
| 手势 HUD | `player::hud` | 中央提示卡：轻提示、快进/快退目标、长按倍速、亮度/音量等级条 |
| 舞台浮层 | `player::center_play` / `player::buffering` | 暂停时中央播放键、缓冲 spinner + 文案 |
| 片头片尾标记 | `PlayerChrome::skip_marks` | 进度条左右两端的小旗标按钮：点按记片头/片尾，长按开自定义时长浮层 |
| 弹幕层 | `player::danmaku` | 顶部/底部固定弹幕居中、滚动弹幕按预计算轨道横穿画面；字号/不透明度/边线可调 |
| 字幕层 | `player::subtitle` | 贴舞台下缘居中的字幕文字：字号/颜色/底条/描边阴影可调 |
| 错误面板 | `player::error_panel` | 错误/自动换源说明 + 重试 / 切换线路 / 返回按钮；换源中只留进度圈与返回 |
| 无画面提示 | `player::no_picture` | 无法显示视频画面时的居中标题/说明与可选缓冲进度 |
| 播放信息浮层 | `player::info_sheet` | 底部滑入的标题栏 + 标签/值行列表 + 关闭按钮 |

宿主动作统一从 `PlayerHost::player_action(action, tx)` 回来，组件不依赖宿主的状态类型。
`PlayerHost` 还有 `player_scrub_drag` / `player_volume_drag` 两个拖动回调（见控制坞一节）。

## 底部控制坞 `player::chrome`

| 项 | 作用 |
|---|---|
| [`PlayerChrome`](src/player/mod.rs) | 一帧输入：进度、时长、拖动预览、静音、音量、倍速、开关态、`compact`、`labels` |
| [`PlayerLabels`](src/player/mod.rs) | 全部按钮/无障碍文案，由宿主按当前语言传入（组件不读 i18n 目录） |
| [`PlayerHost`](src/player/mod.rs) | 宿主动作接收器：`player_action`、`player_scrub_drag`、`player_volume_drag` |
| `player::chrome::<S>(&props, &theme) -> El` | 产出控制坞的 `El` 树 |

### 最小接入

```rust,no_run
use pholix_ui::player::{
    self, PlayerAction, PlayerCenterPlay, PlayerChrome, PlayerDanmaku, PlayerDanmakuItem,
    PlayerDanmakuStyle, PlayerError, PlayerErrorLabels, PlayerHost, PlayerHud, PlayerHudKind,
    PlayerInfoRow, PlayerInfoSheet, PlayerLabels, PlayerNoPicture, PlayerNoPictureLabels,
    PlayerSkipMarkLabels, PlayerSkipMarks, PlayerSubtitle, PlayerTopBar, PlayerTopBarLabels,
};
use pholix_ui::{Taps, Theme};
use rune::{Cx, Drag, El, Tx, col};

struct Host;

impl PlayerHost for Host {
    fn player_action(&mut self, action: PlayerAction, _tx: &mut Tx) {
        // 把动作映射到自己的状态机或事件队列。
        let _ = action;
    }
    fn player_scrub_drag(&mut self, _drag: &mut Drag, _tx: &mut Tx) {}
    fn player_volume_drag(&mut self, _drag: &mut Drag, _tx: &mut Tx) {}
}

fn view(host: &Host, _cx: &mut Cx<Host>) -> El {
    let _ = host;
    let taps = Taps::new();
    let theme = Theme::new(true, &taps);
    let labels = PlayerLabels {
        play: "播放", pause: "暂停", resume: "继续",
        prev: "上一集", next: "下一集", rewind: "快退 10 秒", forward: "快进 10 秒",
        mute: "静音", unmute: "取消静音", scrub: "进度", volume: "音量",
        subtitle: "字幕", danmaku: "弹幕", episodes: "选集", lines: "线路",
        more: "设置", less: "收起", fullscreen: "全屏", exit_fullscreen: "退出全屏",
        rotate: "旋转",
    };
    let mark_labels = PlayerSkipMarkLabels { opening: "设为片头", ending: "设为片尾" };
    let marks = PlayerSkipMarks {
        opening_active: false, ending_active: false,
        labels: &mark_labels,
    };
    let props = PlayerChrome {
        position: 12.0, duration: Some(120.0), buffered: Some(72.0), scrub_preview: None,
        scrub_hint: None, skip_marks: Some(&marks),
        scrub_line: "00:12 / 02:00", playing: true, live: false, muted: false,
        volume: 0.8, volume_open: false, rate: 1.0, rate_label: "1x",
        subtitle_on: false, danmaku_on: false, has_episodes: true, has_lines: false,
        has_prev: false, has_next: true, fullscreen: false, more_open: false,
        compact: true, labels: &labels,
    };
    let top_labels = PlayerTopBarLabels {
        back: "返回", cast: "投屏", info: "播放信息",
        favorite_on: "已收藏", favorite_off: "收藏",
        rotate: "旋转", lock: "锁定", unlock: "解锁",
    };
    let top = PlayerTopBar {
        title: "示例影片", meta: "第 1 集 · 示例站点",
        compact: true, live: false, favorite: Some(false), locked: false,
        labels: &top_labels,
    };
    let hud = PlayerHud {
        kind: PlayerHudKind::Seek,
        text: "快进 15 秒 · 01:30 / 02:00",
        level: None,
    };
    let items = [PlayerDanmakuItem {
        time: 0.0, mode: 1, size: 24.0, color: 0xff_ffff, text: "前排",
    }];
    let lanes = player::danmaku::lane_plan(&items, 8.0);
    let danmaku_style = PlayerDanmakuStyle {
        scale: 100, alpha: 100, seconds: 8.0,
        show_scroll: true, show_top: true, show_bottom: true,
        edge: 1, bold: false, family: None,
    };
    let danmaku = PlayerDanmaku {
        items: &items, lanes: &lanes, now: 2.0, stage_height: 600.0,
        style: &danmaku_style,
    };
    let subtitle = PlayerSubtitle {
        text: "示例字幕", size: 100, family: None,
        color: 0, background: false, edge: 1, bottom: 44.0,
    };
    let error_labels = PlayerErrorLabels {
        retry: "重试", switch_source: "切换线路", back: "返回",
    };
    let error = PlayerError {
        message: "播放失败", switching: false, can_switch_source: true,
        labels: &error_labels,
    };
    let notice_labels = PlayerNoPictureLabels {
        title: "无法显示画面", body: "当前仅支持音频播放", buffering: "缓冲中",
    };
    let notice = PlayerNoPicture { buffering: false, labels: &notice_labels };
    let info_rows = [PlayerInfoRow { id: "title", label: "片名", value: "示例影片" }];
    let info = PlayerInfoSheet { title: "播放信息", close: "← 关闭", rows: &info_rows };
    col()
        .key("player")
        .child(player::info_sheet::<Host>(&info, &theme))
        .child(player::no_picture(&notice, &theme))
        .child(player::error_panel::<Host>(&error, &theme))
        .child(player::subtitle(&subtitle))
        .child(player::danmaku(&danmaku))
        .child(player::topbar::<Host>(&top, &theme))
        .child(player::hud(&hud))
        .child(player::center_play::<Host>(&PlayerCenterPlay { label: "播放" }))
        .child(player::chrome::<Host>(&props, &theme))
}
```

`compact` 一般取 `pholix_ui::responsive::current().uses_bottom_nav() || window_w < 880.0`：
手机竖屏与窄横屏（如 796pt 宽的横屏手机）走紧凑两行，其余走桌面单行。

### 两种布局

| 区域 | `compact = false`（桌面/电视/宽屏） | `compact = true`（手机） |
|---|---|---|
| 进度条 | 独占一行，细轨道 + 白圆点，拖动时加粗放大 | 同左 |
| 时间 | 主控右侧 `00:12 / 02:00` | 单独一行左对齐，右侧是旋转 + 全屏两个图标按钮 |
| 主控 | 上一集 / 快退 10s / 播放暂停（56pt 主色圆）/ 快进 10s / 下一集 | 快退 10s / 播放暂停（48pt 主色圆）/ 快进 10s；直播改为上一台 / 播放暂停 / 下一台 |
| 快捷开关 | 静音（悬停展开音量滑块）、倍速、字幕、弹幕、选集、线路、设置、全屏 | 字幕、弹幕、选集、设置（直播为静音）；倍速/线路/静音收进设置面板 |

- 直播（`live = true`）：不显示快退/快进与倍速，时间显示 `LIVE  00:00`；无总时长（`duration = None`），进度条不可跳转。
- 无上一集/下一集（`has_prev` / `has_next = false`）：按钮保留占位但压暗、不挂点击。
- 桌面音量滑块只在 `volume_open = true` 时展开；鼠标进出音量区由组件发
  `PlayerAction::VolumeHover(bool)`，宿主据此改 `volume_open`。

## 顶栏 `player::topbar`

| 项 | 作用 |
|---|---|
| [`PlayerTopBar`](src/player/topbar.rs) | 一帧输入：`title`、`meta`（空串不占位）、`compact`、`live`、`favorite: Option<bool>`、`locked`、`labels` |
| [`PlayerTopBarLabels`](src/player/topbar.rs) | 返回 / 投屏 / 信息 / 收藏（已收藏、未收藏）/ 旋转 / 锁定 / 解锁 |
| `player::topbar::<S>(&props, &theme) -> El` | 返回绝对定位的顶部渐变层 + 顶栏（共 72pt 高）；`locked = true` 时只返回右上角解锁条 |

- `compact = false`（桌面/电视/宽屏）：返回 + 标题/副标题 + 投屏、信息、收藏（有可收藏对象时）、旋转、锁定。
- `compact = true`（手机竖屏）：给片名留空间，只留投屏、收藏与锁定；信息按钮仅直播（`live = true`）保留，旋转与全屏在底栏时间行。
- 收藏星标 `favorite: None` 时不占位；`Some(true)` 实心主色星，`Some(false)` 白色空心星。
- 锁定时不画返回/标题/其它动作，只剩右上角 `player-lock` 解锁按钮；宿主在 `locked || controls_visible` 时调用即可。

## 手势 HUD 与舞台浮层 `player::{hud, center_play, buffering}`

| 项 | 作用 |
|---|---|
| [`PlayerHud`](src/player/hud.rs) / [`PlayerHudKind`](src/player/hud.rs) | `Notice` / `Seek` / `Speed` / `Brightness` / `Volume` + 已格式化文案 `text` + 可选 `level: Option<f32>` |
| `player::hud(&props) -> El` | 绝对定位居中提示卡；整层 key `player-hud`，卡片带类别 key |
| [`PlayerCenterPlay`](src/player/hud.rs) + `player::center_play::<S>(&props) -> El` | 暂停时中央 72pt 白色圆形播放键，点按发 `PlayerAction::Toggle` |
| [`PlayerBuffering`](src/player/hud.rs) + `player::buffering(&props, &theme) -> El` | 居中缓冲层：主题主色点阵 spinner + 文案 |

- 文案由宿主格式化（语言与业务在宿主），例如 `快进 15 秒 · 01:30 / 02:00`、`2x 倍速中`、`亮度 40%`。
- `level: Some(v)` 时在文案下方画 0..1 的 180×4pt 等级条（亮度/音量）；纯提示与时长为 `None`。

## 片头片尾标记 `PlayerChrome::skip_marks`

| 项 | 作用 |
|---|---|
| [`PlayerSkipMarks`](src/player/marks.rs) | 一帧输入：`opening_active` / `ending_active`（主色高亮态）、`labels` |
| [`PlayerSkipMarkLabels`](src/player/marks.rs) | 片头 / 片尾两个按钮的无障碍文案 |

- 位置：`PlayerChrome::skip_marks` 传入 `Some` 时，在控制坞的 `player-scrub-row` 里把
  两个 28pt 透明圆按钮贴在进度条左右两端（左侧 `player-mark-opening`、右侧 `player-mark-ending`）；
  不占舞台画面，随控制坞一起显隐。直播、更多设置展开或锁定时宿主播 `None`。
- 点按分别发 `PlayerAction::MarkOpening` / `PlayerAction::MarkEnding`；长按任一个发 `PlayerAction::OpenSkipSheet`（自定义时长浮层）。
- 未设定：透明底、`WHITE.alpha(0.72)` 小旗，悬停才浮出 `WHITE.alpha(0.14)` 圆底；已手动设定：
  `primary.alpha(0.16)` 圆底 + 40% 主色描边 + 主色小旗。图标为 `icons::mark_opening` / `icons::mark_ending`
  （旗杆 + 燕尾小旗，左右镜像）。

## 弹幕层与字幕层 `player::{danmaku, subtitle}`

| 项 | 作用 |
|---|---|
| [`PlayerDanmaku`](src/player/danmaku.rs) | 一帧输入：`items`（按时间升序）、`lanes`（与条目一一对应）、`now`、`stage_height`、`style` |
| [`PlayerDanmakuItem`](src/player/danmaku.rs) | 中性弹幕条目：`time` / `mode`（1 滚动、4 底部、5 顶部、6 反向）/ `size` / `color` / `text` |
| [`PlayerDanmakuStyle`](src/player/danmaku.rs) | 样式档位：`scale`、`alpha`、`seconds`、`show_scroll` / `show_top` / `show_bottom`、`edge`、`bold`、`family` |
| `player::danmaku(&props) -> El` | 绝对铺满舞台的弹幕层（key `player-danmaku-layer`） |
| `player::danmaku::lane_plan(&items, seconds)` | 按出现顺序预计算滚动轨道（宿主在加载弹幕或改样式时算一次） |
| [`PlayerSubtitle`](src/player/subtitle.rs) | 一帧输入：`text`、`size`、`family`、`color`、`background`、`edge`、`bottom` |
| `player::subtitle(&props) -> El` | 贴舞台下缘居中的字幕层（key `player-subtitle-layer`） |

- 弹幕条目由宿主自己的弹幕结构映射进 `PlayerDanmakuItem`；轨道用 `lane_plan` 预计算后随每帧传入，保证同一条弹幕逐帧轨道稳定。
- 滚动弹幕从右向左（模式 1），反向滚动从左向右（模式 6）；顶部/底部固定弹幕（5/4）各自居中叠放，不占滚动轨道。`show_*` 可按类别隐藏。
- 样式：字号档位 50..=200%、不透明度 20..=100%、`seconds` 是一条滚动弹幕的完整行程；`edge` 0 无 / 1 描边 / 2 阴影 / 3 描边+阴影；`bold` 字重 800、否则 600；`family` 为已注册的外部字体族名。
- 字幕字号档位 50..=200%（基准 `tv::caption_style()`）；颜色档位 0 白、1 黄、2 绿、3 蓝；`background` 加 `BLACK.alpha(0.62)` 圆角底条（key `player-subtitle-bg`）；`bottom` 夹到 0..=120pt。
- 两个组件都是纯展示层：弹幕开关、字幕轨切换、音轨译文覆盖由宿主决定（关闭弹幕时宿主可保留同名空占位）。

## 错误面板与无画面提示 `player::{error_panel, no_picture}`

| 项 | 作用 |
|---|---|
| [`PlayerError`](src/player/error.rs) | 一帧输入：`message`、`switching`、`can_switch_source`、`labels` |
| [`PlayerErrorLabels`](src/player/error.rs) | 重试 / 切换线路 / 返回按钮文案 |
| `player::error_panel::<S>(&props, &theme) -> El` | 居中错误卡（key `player-error-panel`）；换源中只画进度圈与返回 |
| [`PlayerNoPicture`](src/player/no_picture.rs) | 一帧输入：`buffering`、`labels`（标题 / 说明 / 缓冲文案） |
| [`PlayerNoPictureLabels`](src/player/no_picture.rs) | 标题 / 说明 / 缓冲文案 |
| `player::no_picture(&props, &theme) -> El` | 铺满舞台的居中无画面提示（key `player-no-picture`） |

- 错误面板：`switching = true` 时隐藏重试/切换线路，只留进度圈与返回；`can_switch_source = false` 时隐藏切换线路。按钮依次发 `Retry` / `SwitchSource` / `Back`。
- 无画面提示：`buffering = true` 时在提示下方追加主题主色 spinner 与缓冲文案；宿主决定何时挂载它。两者都只画内容，不带外层定位（错误层由宿主居中或叠在舞台上）。

## 播放信息浮层 `player::info_sheet`

| 项 | 作用 |
|---|---|
| [`PlayerInfoSheet`](src/player/info_sheet.rs) | 一帧输入：`title`、`close`（关闭按钮文案）、`rows` |
| [`PlayerInfoRow`](src/player/info_sheet.rs) | 一行信息：`id`（拼进行 key `player-info-row-{id}`）、`label`、`value`（最多 3 行） |
| `player::info_sheet::<S>(&props, &theme) -> El` | 底部滑入的整屏浮层（key `player-info-sheet`）；关闭按钮发 `Back` |

行内容由宿主组装（片名、来源、分辨率、音轨、比例、倍速、地址等）；组件只统一浮层容器、
头部（key `player-info-header` / `player-info-title`）、行容器 `player-info-rows` 与关闭按钮
`player-info-close` 的视觉和交互。

## 动作 `PlayerAction`

| 动作 | 触发 |
|---|---|
| `Toggle` / `Prev` / `Next` | 主控、中央播放键、上一集/下一集（直播为上一台/下一台） |
| `SeekBy(i32)` | 快退/快进 10 秒（`-10` / `+10`） |
| `Step(i32)` / `SeekTo(f64)` | 进度条无障碍步进 / 无障碍直接设值 |
| `ToggleMute` / `ToggleRate` | 静音 / 倍速 |
| `ToggleSubtitle` / `ToggleDanmaku` | 字幕 / 弹幕开关 |
| `OpenEpisodes` / `OpenLines` | 选集 / 线路浮层 |
| `ToggleMore` | 「更多设置」面板展开/收起 |
| `VolumeHover(bool)` | 桌面音量区悬停进出 |
| `SetFullscreen(bool)` | 全屏 / 退出全屏 |
| `Rotate` | 旋转画面/屏幕方向（桌面顶栏 / 手机底栏时间行） |
| `Back` | 顶栏返回：离开播放页或先收起最上层浮层，由宿主的返回栈决定 |
| `Cast` / `Info` | 打开投屏面板 / 播放信息浮层 |
| `Favorite` | 切换收藏（顶栏星标） |
| `Lock` | 锁定 / 解锁播放页控件 |
| `MarkOpening` / `MarkEnding` | 片头 / 片尾标记：点按把当前进度设为片头/片尾 |
| `OpenSkipSheet` | 长按片头/片尾标记按钮，打开自定义时长浮层 |
| `Retry` / `SwitchSource` | 错误面板重试当前地址 / 切换线路或搜索其他源 |

进度条（`player-scrub`）与音量滑块（`player-volume`）的拖动不换算数值：组件把
`&mut Drag` 交给 `player_scrub_drag` / `player_volume_drag`，横向位置换算进度由宿主做。

## 控件 key（定位、自动化与像素验收）

| 区域 | key |
|---|---|
| 底栏容器 | `player-dock`、`player-scrub-row`、`player-controls-row`、`player-controls`、`player-dock-actions`、`player-time-line` |
| 进度条 | `player-scrub`（slider）、`player-scrub-hit`（28pt 热区）、`player-scrub-track`、`player-scrub-buffered`（灰段，有缓冲数据时出现）、`player-scrub-fill`、`player-scrub-knob` |
| 时间 | `player-time-row`、`player-scrub-text`、`player-time-total` |
| 主控 | `player-prev`、`player-rewind`、`player-toggle`、`player-forward`、`player-next` |
| 快捷开关 | `player-sound`、`player-mute`、`player-speed`、`player-subtitle-toggle`、`player-danmaku-toggle`、`player-episodes`、`player-lines`、`player-more`、`player-fullscreen`、`player-rotate`（桌面顶栏 / 手机底栏时间行） |
| 音量滑块 | `player-volume`（slider）、`player-volume-track`、`player-volume-fill`、`player-volume-knob` |
| 顶栏 | `player-top-scrim`（72pt 渐变层）、`player-topbar`、`player-heading`、`player-title`、`player-meta`、`player-top-actions`、`back`、`player-cast`、`player-info`、`player-favorite`、`player-lock`、`player-lock-bar`（锁定条） |
| HUD | `player-hud`（整层）、`player-hud-{notice,seek,speed,brightness,volume}`、`player-hud-*-text`、`player-hud-bar`、`player-hud-fill` |
| 舞台浮层 | `player-center-play`、`player-buffering`、`player-buffering-text`、`loading-spinner` |
| 片头片尾标记 | `player-mark-opening`（进度条左端）、`player-mark-ending`（进度条右端） |
| 弹幕层 | `player-danmaku-layer` |
| 字幕层 | `player-subtitle-layer`、`player-subtitle`、`player-subtitle-bg`（开启深色底条时） |
| 错误面板 | `player-error-panel`、`player-error-text`、`player-error-actions`、`player-retry`、`player-switch-source`、`player-error-back` |
| 无画面提示 | `player-no-picture`、`player-no-picture-title`、`player-no-picture-body`、`player-buffering-text`（缓冲时）、`loading-spinner`（缓冲时） |
| 播放信息浮层 | `player-info-sheet`、`player-info-header`、`player-info-title`、`player-info-close`、`player-info-rows`、`player-info-row-{id}` |

## 视觉约定

- **主操作**：全底栏唯一实心主色圆（桌面 56pt / 手机 48pt），图标取 `palette.on_primary`；
  播放为圆角实心三角、暂停为两条圆角竖条，均由 `player/mod.rs` 内 `play_pause_icon` 矢量绘制。
- **次控**：40pt 圆形热区、无常态底色；悬停 `WHITE.alpha(0.16)`、按下 `WHITE.alpha(0.26)`。
  图标为 24pt 网格矢量（`ICON_BOX = 24`），可用色 `WHITE.alpha(0.94)`、禁用 `0.28`。
  快退/快进是顶部开口的环形箭头 + 中央「10」，与片头/片尾的 `|<<` `>>|` 一眼可分。
- **文字按钮**：40pt 胶囊；开启态 `WHITE.alpha(0.16)` 底 + 主色加粗字，其余透明底；悬停
  `WHITE.alpha(0.16)`、按下 `WHITE.alpha(0.24)`。手机 13pt、桌面 14pt。
- **进度条**：3pt 轨道（拖动 5pt）、`WHITE.alpha(0.20)` 底 + 灰色缓冲段（`WHITE.alpha(0.40)`，宽度按 `buffered / duration`）
  + 主色填充、白圆点 10pt
  （拖动 14pt）；整条 28pt 热区。时间读数 `mm:ss`，满 1 小时显示 `h:mm:ss`。
- 横滑快进/快退（宿主侧手势）期间把预览位置传进 `position` 与 `scrub_preview`，
  进度条与时间读数就会跟着预览走，与拖进度条一致。
- **底栏**：左右边距桌面 24pt / 手机 16pt，上透明下黑的渐变遮罩，与舞台自然衔接。
- **顶栏**：72pt 顶部渐变遮罩 `BLACK.alpha(0.68) → TRANSPARENT`；40pt 玻璃圆按钮
  `BLACK.alpha(0.42)` 底 + `WHITE.alpha(0.18)` 描边，悬停/按下有反馈；标题 `section_style`
  白色，副标题 `badge_style` 72% 白。
- **HUD**：半透明深色圆角卡（`tv::RADIUS_SHEET`、`BLACK.alpha(0.72)`、16% 白描边）+ 白字
  `section_style`；等级条 180×4pt、`WHITE.alpha(0.24)` 轨道 + 白色填充。
- **中央播放键 / 缓冲**：72pt 白色圆（92% 不透明，悬停 100%、按下 82%）+ 黑色播放三角；
  缓冲层是主题主色点阵 spinner + 86% 白文案。
- **片头/片尾标记**：进度条两端 28pt 透明圆按钮（热区补到 44pt），常态无底色、悬停
  `WHITE.alpha(0.14)`、按下 `WHITE.alpha(0.24)`；设定后 `primary.alpha(0.16)` 圆底 + 40% 主色
  描边 + 主色小旗；图标为 `icons::mark_opening` / `icons::mark_ending`（旗杆 + 燕尾小旗，左右镜像）。
- **弹幕**：源字号夹到 16..=32 再乘档位；默认字重 600、加粗 800；默认描边
  `(字号 × 0.12).clamp(1, 4)` 黑色 90%，阴影 1×1 模糊 2 黑色 85%；颜色取条目 RGB × 不透明度。
  滚动轨道 7 行、行高 30pt、顶距 12pt；顶部/底部固定弹幕按出现顺序叠行（最多 7 行），
  底部从舞台下缘 36pt 起往上叠。
- **字幕**：基准 `tv::caption_style()`（13pt / 400），字号按档位缩放；默认描边 2pt 黑色 90%、
  阴影 1.5×1.5 模糊 3 黑色 85%；贴舞台下缘居中，底留白 `bottom`（默认 44pt，最多 120pt）。
- **错误面板**：深色圆角卡（`RADIUS_SHEET`、`BLACK.alpha(0.72)`、18% 白描边、最多 520pt 宽、
  内边距 24×20pt），说明 16pt/600 白字居中；重试为主色实心 44pt 圆胶囊（悬停/按下 88% 主色），
  切换线路/返回为玻璃胶囊（`BLACK.alpha(0.58)` + 36% 白描边）；换源中只留 spinner 与返回。
- **无画面提示**：标题 `section_style` 白、说明 `label_style` 64% 白，均居中、最多 560pt 宽；
  缓冲行 8pt 间距，主题主色 32pt spinner + 86% 白文案。
- **播放信息浮层**：复用 `sheet` 容器（底部滑入、`pal.screen` 底、24pt 左右边距）；行间距 10pt，
  左标签 `badge_style` 120pt 宽、右内容 `label_style` 最多 3 行；关闭按钮与浮层关闭胶囊同款。
- 颜色全部取 `Theme::tv()` 的 `Palette` 语义角色（`primary` / `on_primary` / `screen` …），
  不硬编码主题色；深色/浅色共用同一组 token。

## 图标 `icons`

`pholix_ui::icons` 提供 24pt 网格、圆头 1.9pt 描边的线性矢量图标：
`play`、`back`、`cast`、`info`、`star(filled, color)`、`rotate`、`lock(locked, color)`、
`fullscreen(exit, color)`、`mark_opening`、`mark_ending`。播放页顶栏（返回/投屏/信息/收藏/
旋转/锁）与片头片尾标记共用这套图标，不再用字体箭头拼图标。

## 测试

播放器组件自带 26 项测试（`cargo test -p pholix-ui`）：控制坞 5 项（每个控件的 key 与动作
映射、桌面音量滑块只在展开时出现、手机布局不出现桌面专属控件且旋转/全屏可点、直播手机
布局保留换台、禁用上一集/下一集不发动作）与 `clock` 格式，顶栏 3 项（桌面动作映射、手机
隐藏桌面专属按钮且直播保留信息/无收藏对象不画星、锁定只剩解锁），HUD 五类 key 与等级条，
中央播放键发 Toggle 与缓冲层 key，片头片尾标记（点按发 MarkOpening/MarkEnding、长按发
OpenSkipSheet、贴在进度条左右两端），弹幕 7 项（字号/不透明度、滚动与反向坐标、固定弹幕叠放、
轨道分配与复用、整层铺满渲染），字幕 3 项（字号样式、颜色档位、底条与底缘居中渲染），
错误面板 2 项（重试/切换线路/返回动作、换源中只留进度圈与返回），无画面提示 1 项（仅缓冲时画进度圈），
播放信息浮层 1 项（行 key 渲染与关闭发 Back）。测试直接用 `rune::Runtime::new(host, view, (w, h), Env)` + `rt.find(key)` / `rt.click(key)`
驱动，无需真实窗口。

## 依赖与拆出为独立 crate

`src/player/`（`mod.rs` 控制坞与公共接口、`topbar.rs` 顶栏、`hud.rs` HUD 与浮层、
`marks.rs` 片头片尾标记、`danmaku.rs` 弹幕层、`subtitle.rs` 字幕层、`error.rs` 错误面板、
`no_picture.rs` 无画面提示、`info_sheet.rs` 播放信息浮层）、
`icons.rs`、`tv.rs`（调色板与 token）只依赖 `rune`，不依赖根包或任何 `pholix-*` 领域
crate。要拆成独立开源 crate，取这三部分，把 `PlayerChrome` / `PlayerTopBar` / `PlayerHud` / `PlayerDanmaku` / `PlayerSubtitle` /
`PlayerError` / `PlayerNoPicture` / `PlayerInfoSheet` 等当作公开 API、`chrome` / `topbar` /
`hud` / `center_play` / `buffering` / `danmaku` / `subtitle` / `error_panel` /
`no_picture` / `info_sheet` 当作入口即可；
`lib.rs` 里其余（列表、弹窗、页面外壳、导航）是 Pholix 应用的设计系统，可按需另拆。

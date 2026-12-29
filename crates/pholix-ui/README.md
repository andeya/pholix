# pholix-ui

Pholix 的设计系统与 Rune 通用组件。核心是 [播放器控制坞](#播放器控制坞-playerchrome)：
**只画底部控制坞，不持有播放器与业务状态**——宿主传入一帧播放数据、实现一个小 trait，
就能得到桌面与手机两套自适应布局。

## 播放器控制坞 `player::chrome`

| 项 | 作用 |
|---|---|
| [`PlayerChrome`](src/player.rs) | 一帧输入：进度、时长、拖动预览、静音、音量、倍速、开关态、`compact`、`labels` |
| [`PlayerLabels`](src/player.rs) | 全部按钮/无障碍文案，由宿主按当前语言传入（组件不读 i18n 目录） |
| [`PlayerHost`](src/player.rs) | 宿主动作接收器：`player_action`、`player_scrub_drag`、`player_volume_drag` |
| `player::chrome::<S>(&props, &theme) -> El` | 产出控制坞的 `El` 树 |

### 最小接入

```rust,no_run
use pholix_ui::player::{self, PlayerAction, PlayerChrome, PlayerHost, PlayerLabels};
use pholix_ui::{Taps, Theme};
use rune::{Cx, Drag, El, Tx};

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
    let props = PlayerChrome {
        position: 12.0, duration: Some(120.0), scrub_preview: None,
        scrub_line: "00:12 / 02:00", playing: true, live: false, muted: false,
        volume: 0.8, volume_open: false, rate: 1.0, rate_label: "1x",
        subtitle_on: false, danmaku_on: false, has_episodes: true, has_lines: false,
        has_prev: false, has_next: true, fullscreen: false, more_open: false,
        compact: true, labels: &labels,
    };
    player::chrome::<Host>(&props, &theme)
}
```

`compact` 一般取 `pholix_ui::responsive::current().uses_bottom_nav() || window_w < 880.0`：
手机竖屏与窄横屏（如 796pt 宽的横屏手机）走紧凑两行，其余走桌面单行。

## 两种布局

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

## 动作 `PlayerAction`

| 动作 | 触发 |
|---|---|
| `Toggle` / `Prev` / `Next` | 主控、上一集/下一集（直播为上一台/下一台） |
| `SeekBy(i32)` | 快退/快进 10 秒（`-10` / `+10`） |
| `Step(i32)` / `SeekTo(f64)` | 进度条无障碍步进 / 无障碍直接设值 |
| `ToggleMute` / `ToggleRate` | 静音 / 倍速 |
| `ToggleSubtitle` / `ToggleDanmaku` | 字幕 / 弹幕开关 |
| `OpenEpisodes` / `OpenLines` | 选集 / 线路浮层 |
| `ToggleMore` | 「更多设置」面板展开/收起 |
| `VolumeHover(bool)` | 桌面音量区悬停进出 |
| `SetFullscreen(bool)` | 全屏 / 退出全屏 |
| `Rotate` | 旋转画面/屏幕方向 |

进度条（`player-scrub`）与音量滑块（`player-volume`）的拖动不换算数值：组件把
`&mut Drag` 交给 `player_scrub_drag` / `player_volume_drag`，横向位置换算进度由宿主做。

## 控件 key（定位、自动化与像素验收）

| 区域 | key |
|---|---|
| 底栏容器 | `player-dock`、`player-controls-row`、`player-controls`、`player-dock-actions`、`player-time-line` |
| 进度条 | `player-scrub`（slider）、`player-scrub-hit`（28pt 热区）、`player-scrub-track`、`player-scrub-fill`、`player-scrub-knob` |
| 时间 | `player-time-row`、`player-scrub-text`、`player-time-total` |
| 主控 | `player-prev`、`player-rewind`、`player-toggle`、`player-forward`、`player-next` |
| 快捷开关 | `player-sound`、`player-mute`、`player-speed`、`player-subtitle-toggle`、`player-danmaku-toggle`、`player-episodes`、`player-lines`、`player-more`、`player-fullscreen`、`player-rotate` |
| 音量滑块 | `player-volume`（slider）、`player-volume-track`、`player-volume-fill`、`player-volume-knob` |

## 视觉约定

- **主操作**：全底栏唯一实心主色圆（桌面 56pt / 手机 48pt），图标取 `palette.on_primary`；
  播放为圆角实心三角、暂停为两条圆角竖条，均由 `player.rs` 内 `play_pause_icon` 矢量绘制。
- **次控**：40pt 圆形热区、无常态底色；悬停 `WHITE.alpha(0.16)`、按下 `WHITE.alpha(0.26)`。
  图标为 24pt 网格矢量（`ICON_BOX = 24`），可用色 `WHITE.alpha(0.94)`、禁用 `0.28`。
  快退/快进是顶部开口的环形箭头 + 中央「10」，与片头/片尾的 `|<<` `>>|` 一眼可分。
- **文字按钮**：40pt 胶囊；开启态 `WHITE.alpha(0.16)` 底 + 主色加粗字，其余透明底；悬停
  `WHITE.alpha(0.16)`、按下 `WHITE.alpha(0.24)`。手机 13pt、桌面 14pt。
- **进度条**：3pt 轨道（拖动 5pt）、`WHITE.alpha(0.24)` 底 + 主色填充、白圆点 10pt
  （拖动 14pt）；整条 28pt 热区。时间读数 `mm:ss`，满 1 小时显示 `h:mm:ss`。
- 横滑快进/快退（宿主侧手势）期间把预览位置传进 `position` 与 `scrub_preview`，
  进度条与时间读数就会跟着预览走，与拖进度条一致。
- **底栏**：左右边距桌面 24pt / 手机 16pt，上透明下黑的渐变遮罩，与舞台自然衔接。
- 颜色全部取 `Theme::tv()` 的 `Palette` 语义角色（`primary` / `on_primary` / `screen` …），
  不硬编码主题色；深色/浅色共用同一组 token。

## 图标 `icons`

`pholix_ui::icons` 提供 24pt 网格、圆头 1.9pt 描边的线性矢量图标：
`play`、`back`、`cast`、`info`、`star(filled, color)`、`rotate`、`lock(locked, color)`、
`fullscreen(exit, color)`、`skip_start`、`skip_end`。播放页顶栏（返回/投屏/信息/收藏/
旋转/锁）与片头片尾标记共用这套图标，不再用字体箭头拼图标。

## 测试

组件自带 5 项行为测试（`cargo test -p pholix-ui`）：每个控件的 key 与动作映射、桌面音量
滑块只在展开时出现、手机布局不出现桌面专属控件且旋转/全屏可点、直播手机布局保留换台、
禁用上一集/下一集不发动作。测试直接用 `rune::Runtime::new(host, view, (w, h), Env)` +
`rt.find(key)` / `rt.click(key)` 驱动，无需真实窗口。

## 依赖与拆出为独立 crate

`player.rs`、`icons.rs`、`tv.rs`（调色板与 token）只依赖 `rune`，不依赖根包或任何
`pholix-*` 领域 crate。要拆成独立开源 crate，取 `player.rs` + `icons.rs` + `tv.rs`，
把 `PlayerChrome`/`PlayerLabels` 当作公开 API、`chrome::<S>` 当作唯一入口即可；
`lib.rs` 里其余（列表、弹窗、页面外壳、导航）是 Pholix 应用的设计系统，可按需另拆。

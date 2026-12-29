//! 舞台弹幕层：顶部/底部固定弹幕居中，滚动弹幕按预计算轨道横穿画面。
//!
//! 组件只接收中性的条目列表 [`PlayerDanmakuItem`]、宿主预计算的轨道 [`lane_plan`]
//! 与样式档位 [`PlayerDanmakuStyle`]，不依赖任何弹幕抓取/解析 crate；宿主把自己的
//! 弹幕条目映射进来即可。

use rune::tok;
use rune::{Color, El, TextStyle, el, text};

/// 一条弹幕的绘制数据；由宿主从自己的弹幕条目映射。
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PlayerDanmakuItem<'a> {
    /// 出现时间（秒）。
    pub time: f64,
    /// 显示模式：1 滚动、4 底部固定、5 顶部固定、6 反向滚动。
    pub mode: u8,
    /// 源字号（像素，绘制时夹到 16..=32）。
    pub size: f32,
    /// 24 位 RGB 颜色（`0xRRGGBB`）。
    pub color: u32,
    /// 文本。
    pub text: &'a str,
}

/// 弹幕样式档位（来自宿主的弹幕样式设置）。
#[derive(Debug, Clone, PartialEq)]
pub struct PlayerDanmakuStyle<'a> {
    /// 字号百分比 50..=200。
    pub scale: u8,
    /// 不透明度百分比 20..=100。
    pub alpha: u8,
    /// 一条滚动弹幕从进入到完全离场的秒数。
    pub seconds: f64,
    /// 是否显示滚动弹幕（模式 1/6）。
    pub show_scroll: bool,
    /// 是否显示顶部固定弹幕（模式 5）。
    pub show_top: bool,
    /// 是否显示底部固定弹幕（模式 4）。
    pub show_bottom: bool,
    /// 边线档位：0 无、1 描边、2 阴影、3 描边+阴影。
    pub edge: u8,
    /// 是否加粗。
    pub bold: bool,
    /// 已注册的外部字体族名；`None` 用内置字体。
    pub family: Option<&'a str>,
}

/// 弹幕层一帧的输入数据。
pub struct PlayerDanmaku<'a> {
    /// 按时间升序排列的弹幕条目。
    pub items: &'a [PlayerDanmakuItem<'a>],
    /// 与 `items` 一一对应的滚动轨道（由 [`lane_plan`] 预计算）；缺失项退到第 0 轨。
    pub lanes: &'a [usize],
    /// 当前播放时间（秒）。
    pub now: f64,
    /// 舞台高度（底部固定弹幕据此向上叠）。
    pub stage_height: f32,
    pub style: &'a PlayerDanmakuStyle<'a>,
}

/// 弹幕横向行程（逻辑像素）：从右侧进入，到左侧完全离场。
pub const TRAVEL: f32 = 1200.0;
/// 滚动弹幕轨道数；舞台高 300pt，每行 30pt，留出顶部固定弹幕的空间。
pub const LANES: usize = 7;
/// 两段滚动弹幕之间的最小水平间隔（逻辑像素）。
pub const GAP: f32 = 24.0;
/// 同屏最多绘制条数。
pub const MAX_ON_SCREEN: usize = 150;

/// 滚动弹幕的横坐标；`age` 为已出现的秒数。
pub fn scroll_x(age: f64, seconds: f64) -> f32 {
    let progress = (age / seconds.max(0.1)).clamp(0.0, 1.0) as f32;
    TRAVEL.mul_add(-progress, TRAVEL * 0.75)
}

/// 反向滚动弹幕的横坐标：与 [`scroll_x`] 镜像，从左向右。
pub fn reverse_scroll_x(age: f64, seconds: f64) -> f32 {
    let progress = (age / seconds.max(0.1)).clamp(0.0, 1.0) as f32;
    TRAVEL.mul_add(progress, -TRAVEL * 0.75)
}

/// 估算弹幕宽度：ASCII 按半角，其余按全角；只用于选轨，不参与绘制。
pub fn text_width(text: &str, size: f32) -> f32 {
    let size = size.clamp(16.0, 32.0);
    text.chars()
        .map(|ch| if ch.is_ascii() { 0.55 } else { 1.0 })
        .sum::<f32>()
        * size
}

/// 按出现顺序为每条滚动弹幕分配空轨道。
///
/// 一条弹幕只在「文字完全进入画面」前占用轨道；之后下一条可以紧跟其后进入，
/// 因此同一轨道可以连续承载多条。固定顶部/底部弹幕不占滚动轨道。
pub fn lane_plan(items: &[PlayerDanmakuItem<'_>], seconds: f64) -> Vec<usize> {
    let mut free = [0.0_f64; LANES];
    let speed = f64::from(TRAVEL) / seconds.max(0.1);
    let mut lanes = Vec::with_capacity(items.len());
    for item in items {
        if !matches!(item.mode, 1 | 6) || item.text.trim().is_empty() {
            lanes.push(0);
            continue;
        }
        let occupation = f64::from(text_width(item.text, item.size) + GAP) / speed;
        let lane = (0..LANES)
            .filter(|lane| free[*lane] <= item.time)
            .min_by(|a, b| free[*a].total_cmp(&free[*b]))
            .unwrap_or_else(|| {
                (0..LANES)
                    .min_by(|a, b| free[*a].total_cmp(&free[*b]))
                    .unwrap_or(0)
            });
        free[lane] = item.time + occupation;
        lanes.push(lane);
    }
    lanes
}

/// 弹幕字号：源字号乘设置百分比，源字号先夹到 16..=32；加粗时字重 800。
pub fn text_style(size: f32, scale: u8, family: Option<tok::Family>, bold: bool) -> TextStyle {
    let percent = f32::from(scale.clamp(50, 200)) / 100.0;
    let weight = if bold { 800.0 } else { 600.0 };
    let style = TextStyle::new(size.clamp(16.0, 32.0) * percent, weight);
    match family {
        Some(family) => style.family(family),
        None => style,
    }
}

/// 弹幕不透明度：20%..=100%，越界夹取。
pub fn opacity(alpha: u8) -> f32 {
    f32::from(alpha.clamp(20, 100)) / 100.0
}

/// 顶部固定弹幕第 `slot` 条的纵坐标；超过可用行数后叠在最后一行。
pub fn fixed_top(slot: usize) -> f32 {
    12.0 + slot.min(LANES - 1) as f32 * 30.0
}

/// 底部固定弹幕第 `slot` 条的纵坐标，从字幕上方往上叠。
pub fn fixed_bottom(slot: usize, stage_height: f32) -> f32 {
    (stage_height - 36.0 - slot.min(LANES - 1) as f32 * 30.0).max(12.0)
}

/// 把弹幕画在视频上方：顶部/底部固定弹幕居中，其余横向滚动。
///
/// 整层 key `player-danmaku-layer`（绝对铺满舞台）；宿主把返回的 `El` 作为舞台
/// 子节点即可叠在画面上方。弹幕开关关闭时由宿主决定是否保留同名空占位。
pub fn danmaku(props: &PlayerDanmaku<'_>) -> El {
    let style = props.style;
    let family = style.family.map(tok::Family::intern);
    let mut layer = el()
        .key("player-danmaku-layer")
        .absolute(0.0, 0.0)
        .w_full()
        .h_full();
    let mut top_slot = 0;
    let mut bottom_slot = 0;
    let end = props.items.partition_point(|item| item.time <= props.now);
    let start = props.items[..end]
        .partition_point(|item| item.time < props.now - style.seconds)
        .max(end.saturating_sub(MAX_ON_SCREEN));
    for (offset, item) in props.items[start..end].iter().enumerate() {
        let message = item.text.trim();
        if message.is_empty() {
            continue;
        }
        let text_style = text_style(item.size, style.scale, family, style.bold);
        let stroke_width = (text_style.size * 0.12).clamp(1.0, 4.0);
        let color = Color::srgb_u8(
            ((item.color >> 16) & 0xff) as u8,
            ((item.color >> 8) & 0xff) as u8,
            (item.color & 0xff) as u8,
        )
        .alpha(opacity(style.alpha));
        let mut line = text(message.to_owned()).font(text_style).color(color);
        if style.edge == 1 || style.edge == 3 {
            line = line.text_stroke(stroke_width, Color::BLACK.alpha(0.9));
        }
        if style.edge == 2 || style.edge == 3 {
            line = line.text_shadow(1.0, 1.0, 2.0, Color::BLACK.alpha(0.85));
        }
        layer = match item.mode {
            5 if style.show_top => {
                let y = fixed_top(top_slot);
                top_slot += 1;
                layer.child(el().absolute(0.0, y).w_full().center().child(line))
            }
            5 => layer,
            4 if style.show_bottom => {
                let y = fixed_bottom(bottom_slot, props.stage_height);
                bottom_slot += 1;
                layer.child(el().absolute(0.0, y).w_full().center().child(line))
            }
            4 => layer,
            1 | 6 if style.show_scroll => {
                let lane = props.lanes.get(start + offset).copied().unwrap_or_default();
                let top = fixed_top(lane);
                let age = props.now - item.time;
                let left = if item.mode == 6 {
                    reverse_scroll_x(age, style.seconds)
                } else {
                    scroll_x(age, style.seconds)
                };
                layer.child(line.absolute(left, top))
            }
            _ => layer,
        };
    }
    layer
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn style_follows_size_and_opacity() {
        assert!((text_style(20.0, 100, None, false).size - 20.0).abs() < f32::EPSILON);
        assert!((text_style(20.0, 150, None, false).size - 30.0).abs() < 1e-6);
        assert!((text_style(8.0, 200, None, false).size - 32.0).abs() < 1e-6);
        assert!((text_style(40.0, 50, None, false).size - 16.0).abs() < 1e-6);
        assert!((text_style(20.0, 100, None, false).weight - 600.0).abs() < f32::EPSILON);
        assert!((text_style(20.0, 100, None, true).weight - 800.0).abs() < f32::EPSILON);
        let family = tok::Family::intern("思源黑体");
        assert_eq!(text_style(20.0, 100, Some(family), false).family, family);
        assert!((opacity(100) - 1.0).abs() < f32::EPSILON);
        assert!((opacity(40) - 0.4).abs() < 1e-6);
        assert!((opacity(0) - 0.2).abs() < 1e-6);
    }

    #[test]
    fn scrolls_from_right_to_left_inside_the_configured_seconds() {
        assert_eq!(scroll_x(0.0, 8.0), TRAVEL * 0.75);
        assert_eq!(scroll_x(4.0, 8.0), TRAVEL * 0.25);
        assert_eq!(scroll_x(8.0, 8.0), -TRAVEL * 0.25);
        assert_eq!(scroll_x(100.0, 8.0), -TRAVEL * 0.25);
        assert_eq!(
            scroll_x(4.0, 4.0),
            -TRAVEL * 0.25,
            "4 秒档在 4 秒时已完全离场"
        );
    }

    #[test]
    fn reverse_scroll_mirrors_the_forward_travel() {
        assert_eq!(reverse_scroll_x(0.0, 8.0), -TRAVEL * 0.75);
        assert_eq!(reverse_scroll_x(4.0, 8.0), -TRAVEL * 0.25);
        assert_eq!(reverse_scroll_x(8.0, 8.0), TRAVEL * 0.25);
        assert_eq!(reverse_scroll_x(100.0, 8.0), TRAVEL * 0.25);
    }

    #[test]
    fn fixed_items_stack_instead_of_overlapping() {
        assert_eq!(fixed_top(0), 12.0);
        assert_eq!(fixed_top(2), 72.0);
        assert_eq!(fixed_top(LANES + 3), fixed_top(LANES - 1));
        assert_eq!(fixed_bottom(0, 300.0), 300.0 - 36.0);
        assert!(fixed_bottom(1, 300.0) < fixed_bottom(0, 300.0));
        assert_eq!(fixed_bottom(99, 60.0), 12.0);
    }

    fn item(time: f64, mode: u8, text: &str) -> PlayerDanmakuItem<'_> {
        PlayerDanmakuItem {
            time,
            mode,
            size: 24.0,
            color: 0xff_ff_ff,
            text,
        }
    }

    #[test]
    fn lanes_spread_simultaneous_messages_and_are_stable() {
        let texts: Vec<String> = (0..LANES).map(|index| format!("弹幕{index}")).collect();
        let items: Vec<_> = texts.iter().map(|text| item(0.0, 1, text)).collect();
        let lanes = lane_plan(&items, 8.0);
        let mut unique = lanes.clone();
        unique.sort_unstable();
        unique.dedup();
        assert_eq!(unique.len(), LANES, "同时出现应各占一行");
        assert_eq!(lanes, lane_plan(&items, 8.0), "同一输入轨道必须稳定");
        assert_eq!(lanes[0], 0);
        assert_eq!(lanes[LANES - 1], LANES - 1);
    }

    #[test]
    fn fixed_items_do_not_consume_scrolling_lanes_and_lanes_are_reused() {
        let lanes = lane_plan(&[item(0.0, 5, "顶部"), item(0.0, 1, "滚动")], 8.0);
        assert_eq!(lanes[1], 0, "顶部固定弹幕不占滚动轨道");
        let mut items: Vec<_> = (0..LANES).map(|_| item(0.0, 1, "测试")).collect();
        items.extend((0..LANES).map(|_| item(10.0, 1, "测试")));
        let lanes = lane_plan(&items, 8.0);
        assert_eq!(&lanes[LANES..LANES * 2], &lanes[..LANES], "空闲后应复用");
    }
}

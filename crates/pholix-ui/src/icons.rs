//! 跨页面共用的线性矢量图标（24pt 网格）。
//!
//! 统一圆头描边（1.9pt）与圆润转角，供播放页顶栏、片头/片尾标记和底栏按钮复用，
//! 不再用字体箭头/符号拼图标。

use rune::shape::{LineCap, Path, Shape};
use rune::{Color, El, canvas};

const BOX: f32 = 24.0;
const STROKE: f32 = 1.9;

/// 把一条 SVG 路径描成圆头线性图标。
fn stroked(path: &str, width: f32, color: Color) -> Shape {
    Shape::new()
        .view_box(BOX, BOX)
        .stroke_path(&Path::from_svg(path), width, LineCap::Round, color)
}

fn canvas_el(shape: Shape) -> El {
    canvas(shape).w(BOX).h(BOX)
}

/// 播放：圆角实心三角（中央大播放键用；底栏主控的播放/暂停共用另一套竖条造型）。
pub fn play(color: Color) -> El {
    let shape = Shape::new().view_box(BOX, BOX).fill_svg(
        "M8.3 5.5 Q8.3 4.2 9.7 5.0 L19.5 11.2 Q20.9 12 19.5 12.8 L9.7 19.0 Q8.3 19.8 8.3 18.5 Z",
        color,
    );
    canvas_el(shape)
}

/// 返回箭头。
pub fn back(color: Color) -> El {
    canvas_el(stroked("M19 12 H5 M11 6 L5 12 L11 18", STROKE, color))
}

/// 投屏：屏幕外框 + 左下角投放波纹与圆点。
pub fn cast(color: Color) -> El {
    let shape = stroked(
        "M6 5.5 H18 Q20 5.5 20 7.5 V16.5 Q20 18.5 18 18.5 H12.5 M6 5.5 Q4 5.5 4 7.5 V9.5",
        STROKE,
        color,
    )
    .stroke_path(
        &Path::from_svg("M4 13.6 A4.9 4.9 0 0 1 8.9 18.5 M4 9.9 A8.6 8.6 0 0 1 12.6 18.5"),
        1.7,
        LineCap::Round,
        color,
    )
    .rounded_rect([3.1, 17.6, 1.8, 1.8], 0.9, color);
    canvas_el(shape)
}

/// 信息：圆圈 + i。
pub fn info(color: Color) -> El {
    let shape = stroked(
        "M12 3.6 A8.4 8.4 0 1 0 12 20.4 A8.4 8.4 0 1 0 12 3.6 Z M12 11.2 V16.4",
        1.8,
        color,
    )
    .rounded_rect([10.9, 6.5, 2.2, 2.2], 1.1, color);
    canvas_el(shape)
}

const STAR: &str = "M12 3.7 L14.62 9.05 L20.52 9.9 L16.25 14.05 L17.33 19.9 L12 17.15 L6.67 19.9 L7.75 14.05 L3.48 9.9 L9.38 9.05 Z";

/// 收藏星标：实心（已收藏）或线性描边（未收藏）。
pub fn star(filled: bool, color: Color) -> El {
    let shape = Shape::new().view_box(BOX, BOX);
    let shape = if filled {
        shape.fill_svg(STAR, color)
    } else {
        shape.stroke_path(&Path::from_svg(STAR), 1.7, LineCap::Round, color)
    };
    canvas_el(shape)
}

/// 旋转：顺时针环形箭头。
pub fn rotate(color: Color) -> El {
    canvas_el(stroked(
        "M21 12 A9 9 0 1 1 12 3 C14.52 3 16.93 4 18.74 5.74 L21 8 M21 3 V8 H16",
        STROKE,
        color,
    ))
}

/// 锁：`locked=false` 为开锁（可点击锁定），`locked=true` 为闭锁（锁屏/解锁入口）。
pub fn lock(locked: bool, color: Color) -> El {
    let body = "M5 11 H19 Q20.7 11 20.7 12.7 V19.3 Q20.7 21 19 21 H5 Q3.3 21 3.3 19.3 V12.7 Q3.3 11 5 11 Z";
    let shackle = if locked {
        "M7.4 11 V7.3 A4.6 4.6 0 0 1 16.6 7.3 V11"
    } else {
        "M7.4 11 V7.3 A4.6 4.6 0 0 1 16.5 6.1"
    };
    let shape = stroked(body, 1.8, color)
        .stroke_path(&Path::from_svg(shackle), 1.8, LineCap::Round, color)
        .rounded_rect([10.9, 14.8, 2.2, 2.2], 1.1, color);
    canvas_el(shape)
}

/// 全屏：四角向外展开；`exit=true` 为退出全屏（四角向内收拢）。
pub fn fullscreen(exit: bool, color: Color) -> El {
    let path = if exit {
        "M9 4 V7.5 Q9 9 7.5 9 H4 M20 9 H16.5 Q15 9 15 7.5 V4 M15 20 V16.5 Q15 15 16.5 15 H20 M4 15 H7.5 Q9 15 9 16.5 V20"
    } else {
        "M4 9 V5.6 Q4 4 5.6 4 H9 M15 4 H18.4 Q20 4 20 5.6 V9 M20 15 V18.4 Q20 20 18.4 20 H15 M9 20 H5.6 Q4 20 4 18.4 V15"
    };
    canvas_el(stroked(path, STROKE, color))
}

/// 设为片头 / 跳到开头：左侧竖条 + 两个向左的圆头箭头。
pub fn skip_start(color: Color) -> El {
    let shape = stroked(
        "M12.4 6.8 L7.4 12 L12.4 17.2 M19.4 6.8 L14.4 12 L19.4 17.2",
        STROKE,
        color,
    )
    .rounded_rect([4.4, 5.6, 2.2, 12.8], 1.1, color);
    canvas_el(shape)
}

/// 设为片尾 / 跳到结尾：两个向右的圆头箭头 + 右侧竖条。
pub fn skip_end(color: Color) -> El {
    let shape = stroked(
        "M11.6 6.8 L16.6 12 L11.6 17.2 M4.6 6.8 L9.6 12 L4.6 17.2",
        STROKE,
        color,
    )
    .rounded_rect([17.4, 5.6, 2.2, 12.8], 1.1, color);
    canvas_el(shape)
}

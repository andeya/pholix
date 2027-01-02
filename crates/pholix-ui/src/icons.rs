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

// 图标画布是纯装饰：内容由所在按钮的 `label` 或相邻文字表达，避免在无障碍树里
// 多出一层无名 `image` 节点。
fn canvas_el(shape: Shape) -> El {
    canvas(shape).w(BOX).h(BOX).a11y_hidden()
}

fn sized(shape: Shape, size: f32) -> El {
    canvas(shape).w(size).h(size).a11y_hidden()
}

/// 播放：圆角实心三角（中央大播放键用；底栏主控的播放/暂停共用另一套竖条造型）。
pub fn play(color: Color) -> El {
    sized(play_shape(color), BOX)
}

/// 指定尺寸的播放三角。
pub fn play_at(size: f32, color: Color) -> El {
    sized(play_shape(color), size)
}

fn play_shape(color: Color) -> Shape {
    Shape::new().view_box(BOX, BOX).fill_svg(
        "M8.3 5.5 Q8.3 4.2 9.7 5.0 L19.5 11.2 Q20.9 12 19.5 12.8 L9.7 19.0 Q8.3 19.8 8.3 18.5 Z",
        color,
    )
}

/// 返回箭头。
pub fn back(color: Color) -> El {
    sized(back_shape(color), BOX)
}

/// 指定尺寸的返回箭头。
pub fn back_at(size: f32, color: Color) -> El {
    sized(back_shape(color), size)
}

fn back_shape(color: Color) -> Shape {
    stroked("M19 12 H5 M11 6 L5 12 L11 18", STROKE, color)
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

/// 画中画：外框 + 右下角一个实心小窗，即「画中有画」。
pub fn pip(color: Color) -> El {
    let shape = stroked(
        "M6 5.5 H18 Q20 5.5 20 7.5 V16.5 Q20 18.5 18 18.5 H6 Q4 18.5 4 16.5 V7.5 Q4 5.5 6 5.5",
        STROKE,
        color,
    );
    canvas_el(shape.rounded_rect([11.0, 10.5, 7.0, 5.0], 1.2, color))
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
    star_at(filled, color, BOX)
}

/// 指定尺寸的收藏星标，供卡片角标等紧凑位置使用。
pub fn star_at(filled: bool, color: Color, size: f32) -> El {
    let shape = Shape::new().view_box(BOX, BOX);
    let shape = if filled {
        shape.fill_svg(STAR, color)
    } else {
        shape.stroke_path(&Path::from_svg(STAR), 1.8, LineCap::Round, color)
    };
    sized(shape, size)
}

/// 旋转屏幕：两个垂直交叉的手机框，亮的是当前方向，箭头从亮指向暗。
pub fn rotate(landscape: bool, color: Color) -> El {
    let dim = color.alpha(0.32);
    let portrait_box = Path::from_svg(
        "M8.8 2.4 H15.2 Q16.4 2.4 16.4 3.6 V20.4 Q16.4 21.6 15.2 21.6 H8.8 Q7.6 21.6 7.6 20.4 V3.6 Q7.6 2.4 8.8 2.4 Z",
    );
    let landscape_box = Path::from_svg(
        "M3.6 7.6 H20.4 Q21.6 7.6 21.6 8.8 V15.2 Q21.6 16.4 20.4 16.4 H3.6 Q2.4 16.4 2.4 15.2 V8.8 Q2.4 7.6 3.6 7.6 Z",
    );
    // 当前方向用实色，另一方向压暗；箭头从亮的那个弯向暗的那个。
    let (lit, faint) = if landscape {
        (landscape_box, portrait_box)
    } else {
        (portrait_box, landscape_box)
    };
    let arrow = if landscape {
        "M17.6 4.4 A5.2 5.2 0 0 0 19.8 8.6 M19.8 6.2 V9.0 H17.0"
    } else {
        "M6.4 19.6 A5.2 5.2 0 0 1 4.2 15.4 M4.2 17.8 V15.0 H7.0"
    };
    let body = stroked("", STROKE, color)
        .stroke_path(&faint, 1.5, LineCap::Round, dim)
        .stroke_path(&lit, 1.6, LineCap::Round, color);
    canvas_el(body.stroke_path(&Path::from_svg(arrow), 1.5, LineCap::Round, color))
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

/// 音量：喇叭 + 声波；`muted=true` 时声波换成叉。
pub fn volume(muted: bool, color: Color) -> El {
    let body = Shape::new().view_box(BOX, BOX).fill_svg(
        "M3.6 9.6 H7.4 L12.2 5.5 Q13.2 4.7 13.2 6.1 V17.9 Q13.2 19.3 12.2 18.5 L7.4 14.4 H3.6 Q2.6 14.4 2.6 13.4 V10.6 Q2.6 9.6 3.6 9.6 Z",
        color,
    );
    let shape = if muted {
        body.stroke_path(
            &Path::from_svg("M16.4 9.2 L21 14.6 M21 9.2 L16.4 14.6"),
            1.9,
            LineCap::Round,
            color,
        )
    } else {
        body.stroke_path(
            &Path::from_svg("M16.4 8.8 Q18.4 12 16.4 15.2 M19.2 6.4 Q22.6 12 19.2 17.6"),
            1.8,
            LineCap::Round,
            color,
        )
    };
    canvas_el(shape)
}

/// 选集：列表条目 + 播放三角。
pub fn episodes(size: f32, color: Color) -> El {
    let shape = stroked("M4.2 6.8 H12.8 M4.2 12 H10.4 M4.2 17.2 H12.8", 1.8, color).fill_svg(
        "M16.2 9.8 Q16.2 9.2 16.8 9.6 L20.8 11.5 Q21.4 12 20.8 12.5 L16.8 14.4 Q16.2 14.8 16.2 14.2 Z",
        color,
    );
    sized(shape, size)
}

/// 线路：两条相反方向的换线箭头。
pub fn lines(size: f32, color: Color) -> El {
    sized(
        stroked(
            "M4 8.4 H19 M15.6 5 L19 8.4 L15.6 11.8 M20 15.6 H5 M8.4 12.2 L5 15.6 L8.4 19",
            1.8,
            color,
        ),
        size,
    )
}

/// 片头标记：左侧旗杆 + 向右的燕尾小旗（摆在进度条左端）。
pub fn mark_opening(color: Color) -> El {
    let shape = Shape::new()
        .view_box(BOX, BOX)
        .stroke_path(&Path::from_svg("M7 4.6 V19.4"), 2.0, LineCap::Round, color)
        .fill_svg(
            "M7 5.3 H17.1 Q18.6 5.3 17.9 6.6 L16.2 9.4 L17.9 12.2 Q18.6 13.5 17.1 13.5 H7 Z",
            color,
        );
    sized(shape, 20.0)
}

/// 片尾标记：右侧旗杆 + 向左的燕尾小旗（摆在进度条右端）。
pub fn mark_ending(color: Color) -> El {
    let shape = Shape::new()
        .view_box(BOX, BOX)
        .stroke_path(&Path::from_svg("M17 4.6 V19.4"), 2.0, LineCap::Round, color)
        .fill_svg(
            "M17 5.3 H6.9 Q5.4 5.3 6.1 6.6 L7.8 9.4 L6.1 12.2 Q5.4 13.5 6.9 13.5 H17 Z",
            color,
        );
    sized(shape, 20.0)
}

// ---- 跨页面导航与列表图标（可指定尺寸，同一套圆头描边与 24pt 网格） ----

/// 首页：屋顶与房身。
pub fn home(size: f32, color: Color) -> El {
    sized(
        stroked(
            "M3.8 10.8 L12 3.9 L20.2 10.8 M5.6 9.4 V18.2 Q5.6 20 7.4 20 H16.6 Q18.4 20 18.4 18.2 V9.4",
            STROKE,
            color,
        ),
        size,
    )
}

/// 直播：屏幕 + 播放三角。
pub fn live(size: f32, color: Color) -> El {
    let shape = stroked(
        "M4 8.2 Q4 6 6.2 6 H17.8 Q20 6 20 8.2 V15.8 Q20 18 17.8 18 H6.2 Q4 18 4 15.8 Z",
        1.8,
        color,
    )
    .fill_svg(
        "M10.4 9.3 Q10.4 8.8 10.9 9.1 L15 11.6 Q15.5 12 15 12.4 L10.9 14.9 Q10.4 15.2 10.4 14.7 Z",
        color,
    );
    sized(shape, size)
}

/// 我的：头像（圆头 + 肩线）。
pub fn profile(size: f32, color: Color) -> El {
    sized(
        stroked(
            "M12 4.4 A3.9 3.9 0 1 0 12 12.2 A3.9 3.9 0 1 0 12 4.4 Z M4.8 20 Q5 14.8 12 14.8 Q19 14.8 19.2 20",
            1.8,
            color,
        ),
        size,
    )
}

/// 搜索：放大镜。
pub fn search(size: f32, color: Color) -> El {
    sized(
        stroked(
            "M10.8 4.2 A6.4 6.4 0 1 0 10.8 17 A6.4 6.4 0 1 0 10.8 4.2 Z M15.6 15.6 L20 20",
            1.8,
            color,
        ),
        size,
    )
}

/// 右尖括号（列表行尾部、返回上级的“进入”指示）。
pub fn chevron_right(size: f32, color: Color) -> El {
    sized(stroked("M9.4 5.6 L15.8 12 L9.4 18.4", 1.8, color), size)
}

/// 下尖括号（展开指示）。
pub fn chevron_down(size: f32, color: Color) -> El {
    sized(stroked("M5.8 9.2 L12 15.4 L18.2 9.2", 1.8, color), size)
}

/// 历史：时钟。
pub fn history(size: f32, color: Color) -> El {
    sized(
        stroked(
            "M12 3.8 A8.2 8.2 0 1 0 12 20.2 A8.2 8.2 0 1 0 12 3.8 Z M12 7.4 V12 L15.4 14.2",
            1.8,
            color,
        ),
        size,
    )
}

/// 内容源：文件夹。
pub fn folder(size: f32, color: Color) -> El {
    sized(
        stroked(
            "M3.8 7.4 Q3.8 5.4 5.8 5.4 H9.3 L11.3 7.6 H18.2 Q20.2 7.6 20.2 9.6 V16.6 Q20.2 18.6 18.2 18.6 H5.8 Q3.8 18.6 3.8 16.6 Z",
            1.8,
            color,
        ),
        size,
    )
}

/// 设置：三条滑杆。
pub fn sliders(size: f32, color: Color) -> El {
    let shape = stroked("M4 7 H20 M4 12 H20 M4 17 H20", 1.8, color)
        .rounded_rect([7.6, 5.0, 4.0, 4.0], 2.0, color)
        .rounded_rect([13.0, 10.0, 4.0, 4.0], 2.0, color)
        .rounded_rect([6.0, 15.0, 4.0, 4.0], 2.0, color);
    sized(shape, size)
}

/// 关闭：叉。
pub fn close(size: f32, color: Color) -> El {
    sized(
        stroked("M6.4 6.4 L17.6 17.6 M17.6 6.4 L6.4 17.6", STROKE, color),
        size,
    )
}

/// 插件：立方体包裹。
pub fn cube(size: f32, color: Color) -> El {
    sized(
        stroked(
            "M12 3.6 L19.8 8.1 V15.9 L12 20.4 L4.2 15.9 V8.1 Z M4.2 8.1 L12 12.6 L19.8 8.1 M12 12.6 V20.4",
            1.8,
            color,
        ),
        size,
    )
}

/// 数据：三层叠片。
pub fn stack(size: f32, color: Color) -> El {
    sized(
        stroked(
            "M12 4 L20 8 L12 12 L4 8 Z M4 12 L12 16 L20 12 M4 16 L12 20 L20 16",
            1.8,
            color,
        ),
        size,
    )
}

/// 字幕：圆角屏幕 + 两行字。
pub fn captions(size: f32, color: Color) -> El {
    sized(
        stroked(
            "M5.4 6.4 H18.6 Q20 6.4 20 7.8 V16.2 Q20 17.6 18.6 17.6 H5.4 Q4 17.6 4 16.2 V7.8 Q4 6.4 5.4 6.4 Z M7.2 11.2 H11.6 M13.4 11.2 H16.8 M7.2 14 H14.4",
            1.8,
            color,
        ),
        size,
    )
}

/// 播放圆环（设置分组「播放偏好」）。
pub fn play_circle(size: f32, color: Color) -> El {
    let shape = stroked("M12 3.8 A8.2 8.2 0 1 0 12 20.2 A8.2 8.2 0 1 0 12 3.8 Z", 1.8, color)
        .fill_svg(
            "M10.2 8.8 Q10.2 8.2 10.8 8.6 L15.8 11.5 Q16.4 12 15.8 12.5 L10.8 15.4 Q10.2 15.8 10.2 15.2 Z",
            color,
        );
    sized(shape, size)
}

/// 排序：双向竖箭头。
pub fn sort(size: f32, color: Color) -> El {
    sized(
        stroked(
            "M7.5 5.4 V18.6 M7.5 18.6 L4.4 15.4 M7.5 18.6 L10.6 15.4 M16.5 18.6 V5.4 M16.5 5.4 L13.4 8.6 M16.5 5.4 L19.6 8.6",
            1.8,
            color,
        ),
        size,
    )
}

/// 分组：日历。
pub fn calendar(size: f32, color: Color) -> El {
    sized(
        stroked(
            "M4.4 7.2 Q4.4 5.8 5.8 5.8 H18.2 Q19.6 5.8 19.6 7.2 V18 Q19.6 19.4 18.2 19.4 H5.8 Q4.4 19.4 4.4 18 Z M4.4 10.2 H19.6 M8.4 4.2 V7.4 M15.6 4.2 V7.4",
            1.8,
            color,
        ),
        size,
    )
}

/// 删除：垃圾桶。
pub fn trash(size: f32, color: Color) -> El {
    sized(
        stroked(
            "M4.8 7 H19.2 M6.8 7 L7.6 19 Q7.7 20.2 9 20.2 H15 Q16.3 20.2 16.4 19 L17.2 7 M9.6 7 V5 Q9.6 4 10.6 4 H13.4 Q14.4 4 14.4 5 V7 M10.2 10.4 V16.4 M13.8 10.4 V16.4",
            1.8,
            color,
        ),
        size,
    )
}

//! 播放域助手：续播定位、换源回退、线路键与解析判定。
//!
//! 从 `app.rs` 拆出；对 `app` 内其它子模块经 `app.rs` 再导出可见。

use super::*;

// 视频表面是 GPU 纹理：Apple 上 Rune 落到 CPU 渲染器时（Metal 不可用，或 `RUNE_CPU_FIRST=only`）
// 无法出画，挂上 `.video()` 会让整帧退化成黑屏。这时改走音轨播放器，并在播放页把原因说清楚。
// macOS 的 `app()` 已显式请求 `CpuFirst::Gpu`，13+ Intel 核显也会交接给 Metal，默认有画面。
// headless 用虚拟帧，不依赖宿主 GPU。
pub(crate) fn video_picture_available() -> bool {
    // 取证/测试开关：任何宿主都能强制走「无法出画」的降级界面。
    if std::env::var("PHOLIX_NO_VIDEO").is_ok_and(|value| !value.is_empty()) {
        return false;
    }
    // 单测里的 `Runtime::new` 是 headless 渲染，但没有 `--scene` 参数，`is_headless()` 为假。
    if cfg!(test) || rune::is_headless() {
        return true;
    }
    #[cfg(target_os = "ios")]
    {
        video_picture_supported(
            rune::gpu::backend::current() == rune::GpuBackend::Metal,
            false,
        )
    }
    #[cfg(target_os = "macos")]
    {
        rune::gpu::backend::current() == rune::GpuBackend::Metal
            && macos_paints_on_gpu(std::env::var("RUNE_CPU_FIRST").ok().as_deref())
    }
    #[cfg(not(any(target_os = "macos", target_os = "ios")))]
    {
        video_picture_supported(true, false)
    }
}

/// macOS 上视频表面只在 GPU 渲染时可用：
/// - `RUNE_CPU_FIRST=only` 强制 CPU；`=gpu`/`prefer-gpu`/`off`/`0` 强制 GPU；
/// - 默认（未设置）跟随 `app()` 的 `CpuFirst::Gpu`：13+ Intel 核显也会走 Metal，有画面；
/// - 显式 `auto` 回到 Rune 的自动策略：macOS 13+ 的 Intel 机器留在 CpuPainter，
///   用 Rune 自己的判定 `has_auto_shared_event_device()` 对齐。
#[cfg(target_os = "macos")]
pub(crate) fn macos_paints_on_gpu(cpu_first_env: Option<&str>) -> bool {
    let raw = cpu_first_env.map(str::trim);
    match raw {
        Some(value) if value.eq_ignore_ascii_case("only") => false,
        Some(value) if value.eq_ignore_ascii_case("auto") => {
            rune::gpu::metal::has_auto_shared_event_device()
        }
        Some(value)
            if value == "0"
                || value.eq_ignore_ascii_case("off")
                || value.eq_ignore_ascii_case("gpu")
                || value.eq_ignore_ascii_case("prefer-gpu") =>
        {
            true
        }
        _ => true,
    }
}

#[cfg(any(
    target_os = "ios",
    not(any(target_os = "macos", target_os = "ios")),
    test
))]
pub(crate) fn video_picture_supported(metal_backend: bool, headless: bool) -> bool {
    headless || !cfg!(any(target_os = "macos", target_os = "ios")) || metal_backend
}

/// 换源续播位置：前 3 秒视为从头，片尾前 5 秒封顶，避免新源立即结束。
pub(crate) fn resume_position_ms(position: f64, duration: Option<f64>) -> i64 {
    if !position.is_finite() || position < 3.0 {
        return 0;
    }
    let limit = duration
        .filter(|value| value.is_finite() && *value > 0.0)
        .map_or(f64::INFINITY, |value| (value - 5.0).max(0.0));
    (position.min(limit).max(0.0) * 1000.0) as i64
}

/// 换源候选的稳定键：站点与影片 id 可能在不同站重复。
pub(crate) fn source_key(site: &Site, vod_id: &str) -> String {
    format!("{}\u{0}{vod_id}", site.key)
}

/// 过滤自动换源结果：片名完全一致、非当前片、未失败过。
pub(crate) fn source_fallback_hits(
    hits: Vec<catalog::SearchHit>,
    keyword: &str,
    current_site: &str,
    current_id: &str,
    failed: &std::collections::BTreeSet<String>,
) -> Vec<catalog::SearchHit> {
    hits.into_iter()
        .filter(|hit| hit.vod.vod_name == keyword)
        .filter(|hit| !(hit.site.key == current_site && hit.vod.vod_id == current_id))
        .filter(|hit| !failed.contains(&source_key(&hit.site, &hit.vod.vod_id)))
        .collect()
}

/// 新源里接同一集：先精确匹配剧集名，再包含匹配，最后取第一条非空线路的第一集。
pub(crate) fn fallback_episode_indices(
    flags: &[pholix_core::model::Flag],
    wanted: &str,
) -> Option<(usize, usize)> {
    if !wanted.is_empty() {
        for (flag, item) in flags.iter().enumerate() {
            if let Some(index) = item
                .episodes
                .iter()
                .position(|episode| episode.name == wanted)
            {
                return Some((flag, index));
            }
        }
        for (flag, item) in flags.iter().enumerate() {
            if let Some(index) = item
                .episodes
                .iter()
                .position(|episode| episode.name.contains(wanted))
            {
                return Some((flag, index));
            }
        }
    }
    flags
        .iter()
        .enumerate()
        .find(|(_, item)| !item.episodes.is_empty())
        .map(|(flag, _)| (flag, 0))
}

/// 水平拖动满宽对应多少秒（短视频按总时长，长视频最多 180 秒）。
pub(crate) const DRAG_SEEK_SPAN: f64 = 180.0;

/// 水平拖动换算的目标时间；总时长未知时按固定跨度相对快进（直播由调用方忽略），零宽返回 `None`。
pub(crate) fn drag_seek_target(
    start: f64,
    dx: f32,
    width: f32,
    duration: Option<f64>,
) -> Option<f64> {
    if width <= 0.0 {
        return None;
    }
    let Some(duration) = duration.filter(|duration| *duration > 0.0) else {
        let target = start + f64::from(dx) / f64::from(width) * DRAG_SEEK_SPAN;
        return Some(target.max(0.0));
    };
    let span = duration.min(DRAG_SEEK_SPAN);
    let target = start + f64::from(dx) / f64::from(width) * span;
    Some(target.clamp(0.0, duration))
}

/// 进度条横向位置换算的播放时间。
pub(crate) fn scrub_target(x: f32, width: f32, duration: Option<f64>) -> Option<f64> {
    let duration = duration.filter(|duration| *duration > 0.0)?;
    if width <= 0.0 {
        return None;
    }
    Some(f64::from((x / width).clamp(0.0, 1.0)) * duration)
}

/// `mm:ss`，超过一小时用 `h:mm:ss`。
pub(crate) fn clock(seconds: f64) -> String {
    let total = seconds.max(0.0) as u64;
    let (hours, minutes, secs) = (total / 3600, total / 60 % 60, total % 60);
    if hours > 0 {
        format!("{hours}:{minutes:02}:{secs:02}")
    } else {
        format!("{minutes:02}:{secs:02}")
    }
}

/// 垂直拖动换算的音量：半屏满幅（`deltaY * 2 / height`；向上拖增大）。
pub(crate) fn drag_volume_target(start: f32, dy: f32, height: f32) -> f32 {
    if height <= 0.0 {
        return start;
    }
    (start - dy * 2.0 / height).clamp(0.0, 1.0)
}

/// 垂直拖动换算的画面亮度：半屏满幅（向上拖变亮）。
/// 倍速滑杆的合法区间与步长（与设置页同一口径）。
pub(crate) const RATE_MIN: f32 = pholix_feature_settings::SPEED_MIN;
pub(crate) const RATE_MAX: f32 = pholix_feature_settings::SPEED_MAX;

/// 滑杆位置（0..1）→ 倍速，四舍五入到 0.1。
pub(crate) fn rate_slider_target(fraction: f32) -> f32 {
    let steps = ((fraction.clamp(0.0, 1.0) * (RATE_MAX - RATE_MIN)) / 0.1).round();
    (RATE_MIN + steps * 0.1).clamp(RATE_MIN, RATE_MAX)
}

/// 倍速 → 滑杆位置（0..1）。
pub(crate) fn rate_slider_fraction(rate: f32) -> f32 {
    ((rate - RATE_MIN) / (RATE_MAX - RATE_MIN)).clamp(0.0, 1.0)
}

pub(crate) fn drag_brightness_target(start: f32, dy: f32, height: f32) -> f32 {
    if height <= 0.0 {
        return start;
    }
    (start - dy * 2.0 / height).clamp(0.0, 1.0)
}

/// 手势相对档位（0..1，`0.5` 表示起手时的系统当前值）→ 绝对目标（0..1）：
/// `0` 最小、`0.5` 等于基准 `base`、`1` 最大，基准上下的两段各自线性。
pub(crate) fn relative_level(base: f32, level: f32) -> f32 {
    let base = base.clamp(0.0, 1.0);
    let level = level.clamp(0.0, 1.0);
    if level <= 0.5 {
        base * (level * 2.0)
    } else {
        base + (1.0 - base) * ((level - 0.5) * 2.0)
    }
}

/// 播放页拖动：水平快进/快退（松手才 seek），垂直调音量。
/// 暂停或继续播放。
pub(crate) fn toggle_playback(state: &AppState) {
    if let Some(clip) = state.media.as_ref() {
        if clip.state() == rune::PlayerState::Playing {
            clip.pause();
        } else {
            clip.play();
        }
    }
}

/// 地址本身是不是媒体流（按路径扩展名粗判）。不是的（`/share/<id>` 之类播放页）
/// 先做一次页面嗅探，找出 HTML 里真正的媒体地址。
pub(crate) fn looks_like_media_url(url: &str) -> bool {
    // 宿主代理的地址路径固定是 `/proxy`，媒体类型在 `do=` 里：按它判定，不按扩展名。
    if proxy_media_kind(url).is_some() {
        return true;
    }
    // 代理地址但 `do=` 不是媒体（`ck` 健康检查、`pic` 图片）：不是媒体。
    if url
        .split_once('?')
        .is_some_and(|(path, _)| path.ends_with("/proxy"))
    {
        return false;
    }
    let path = url
        .split(['?', '#'])
        .next()
        .unwrap_or(url)
        .to_ascii_lowercase();
    const EXTENSIONS: [&str; 12] = [
        ".m3u8", ".mp4", ".flv", ".mkv", ".ts", ".mov", ".webm", ".avi", ".mp3", ".m4a", ".aac",
        ".ogg",
    ];
    EXTENSIONS.iter().any(|extension| path.ends_with(extension))
}

/// 宿主代理地址（`…/proxy?do=…`）返回的媒体类型；不是代理地址返回 `None`。
///
/// `m3u8` 是播放列表，`seg` 是视频分片；两者都是媒体，但只有前者能当中继的根资源。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum ProxyMedia {
    Playlist,
    Segment,
}

/// 解析宿主代理地址的媒体类型：路径固定为 `/proxy`，类型在 `do=` 里。
pub(crate) fn proxy_media_kind(url: &str) -> Option<ProxyMedia> {
    let (path, query) = url.split_once('?')?;
    if !path.ends_with("/proxy") {
        return None;
    }
    let kind = query
        .split('#')
        .next()
        .unwrap_or(query)
        .split('&')
        .find_map(|pair| match pair {
            "do=m3u8" => Some(ProxyMedia::Playlist),
            "do=seg" => Some(ProxyMedia::Segment),
            _ => None,
        })?;
    Some(kind)
}

/// 配置 `flags` 命中的线路即使返回了地址也交给解析服务。
pub(crate) fn needs_parse(play: &VodResult, flags: &[String]) -> bool {
    play.parse == Some(1)
        || play.jx == Some(1)
        || (play.play_url.is_empty() && flags.iter().any(|flag| flag == &play.flag))
}

/// 网页解析的 jxs：配置里所有非 type 1 的解析站地址，`;` 连接。
///
/// 播放载荷点名了某个解析站（`jx_from`）时先取同名站；没有同名站再退回全部，
/// 与 type 1 服务的回落规则一致。
pub(crate) fn web_jxs(parses: &[Parse], jx_from: &str) -> Option<String> {
    let candidates = |named: bool| {
        parses
            .iter()
            .filter(|parse| parse.kind != Some(1))
            .filter(|parse| !parse.url.trim().is_empty())
            .filter(move |parse| !named || parse.name == jx_from)
            .map(|parse| parse.url.trim())
            .collect::<Vec<_>>()
    };
    let named = candidates(true);
    let urls = if named.is_empty() {
        candidates(false)
    } else {
        named
    };
    (!urls.is_empty()).then(|| urls.join(";"))
}

/// Key::PageDown 在各屏幕上的移动。
pub(crate) fn key_page_down(state: &mut AppState) -> bool {
    match state.screen {
        Screen::Home => state.load_more(),
        Screen::Detail => state
            .detail
            .as_mut()
            .is_some_and(|detail| detail.move_episode(true)),
        Screen::Player => state.step_episode(true),
        _ => false,
    }
}

/// Key::PageUp 在各屏幕上的移动。
pub(crate) fn key_page_up(state: &mut AppState) -> bool {
    match state.screen {
        Screen::Detail => state
            .detail
            .as_mut()
            .is_some_and(|detail| detail.move_episode(false)),
        Screen::Player => state.step_episode(false),
        _ => false,
    }
}

/// 播放偏好里可用单键翻转的两项。
#[derive(Clone, Copy)]
pub(crate) enum PlayPref {
    Subtitle,
    Danmaku,
}

pub(crate) fn toggle_play_pref(state: &mut AppState, pref: PlayPref) -> bool {
    let flag = match pref {
        PlayPref::Subtitle => &mut state.subtitle_on,
        PlayPref::Danmaku => &mut state.danmaku_on,
    };
    *flag = !*flag;
    state.persist_play_prefs();
    true
}

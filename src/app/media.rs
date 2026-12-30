//! 播放缓冲进度：原生经本地媒体中继统计已加载的字节/分段，Web 直接读浏览器缓冲区间。
//!
//! 原生 `rune::Player` 不暴露 buffered ranges，点播起播时把媒体地址换成
//! `http://127.0.0.1:端口/media/...` 的中继地址（[`relay`]），由中继代理上游请求并
//! 记录已拉取的分段/字节；中继不可用（未启动、非 http(s)、直播）时返回 `None` 回落原始地址。

use super::*;

#[cfg(not(target_arch = "wasm32"))]
mod relay;
#[cfg(not(target_arch = "wasm32"))]
pub(crate) use relay::MediaRelay;

/// 当前点播的媒体会话句柄；原生持有本地中继会话，Web 为空壳（缓冲进度直接读 `<video>`）。
#[derive(Debug)]
pub(crate) struct MediaPlayback {
    #[cfg(not(target_arch = "wasm32"))]
    inner: relay::MediaPlayback,
}

impl MediaPlayback {
    /// 中继后的本地播放地址；Web 不启用中继（`open` 恒为 `None`）。
    pub(crate) fn local_url(&self) -> &str {
        #[cfg(not(target_arch = "wasm32"))]
        {
            self.inner.local_url()
        }
        #[cfg(target_arch = "wasm32")]
        {
            ""
        }
    }
}

/// 进程级媒体中继（随本地代理服务启动）。
#[cfg(not(target_arch = "wasm32"))]
pub(crate) fn media_relay() -> Arc<MediaRelay> {
    relay::relay()
}

/// 为点播源建本地中继会话；中继未启动或地址不是 http(s) 时返回 `None`。
pub(crate) fn open(
    source: &str,
    header: &std::collections::BTreeMap<String, String>,
) -> Option<MediaPlayback> {
    #[cfg(not(target_arch = "wasm32"))]
    {
        relay::open(source, header).map(|inner| MediaPlayback { inner })
    }
    #[cfg(target_arch = "wasm32")]
    {
        let _ = (source, header);
        None
    }
}

/// 当前播放的已缓冲位置（秒）；播放器没有缓冲数据时返回 `None`，进度条不画灰段。
pub(crate) fn buffered_seconds(
    state: &AppState,
    clip: &Player,
    duration: Option<f64>,
) -> Option<f64> {
    let duration = duration.filter(|duration| duration.is_finite() && *duration > 0.0)?;
    let position = clip.time();
    #[cfg(not(target_arch = "wasm32"))]
    let end = state
        .media_playback
        .as_ref()?
        .inner
        .buffered_seconds(position, duration)?;
    #[cfg(target_arch = "wasm32")]
    let end = {
        let _ = state;
        wasm_buffered_end(clip, position)?
    };
    Some(end.clamp(0.0, duration))
}

/// 浏览器 `<video>` 的 `buffered` 区间：找包含当前播放位置的区间并返回其终点。
#[cfg(target_arch = "wasm32")]
fn wasm_buffered_end(clip: &Player, position: f64) -> Option<f64> {
    use wasm_bindgen::JsCast as _;
    let element = clip
        .js_element()?
        .dyn_into::<web_sys::HtmlMediaElement>()
        .ok()?;
    let ranges = element.buffered();
    for index in 0..ranges.length() {
        let Ok(start) = ranges.start(index) else {
            continue;
        };
        let Ok(end) = ranges.end(index) else {
            continue;
        };
        if start <= position + 0.5 && end > position {
            return Some(end);
        }
    }
    None
}

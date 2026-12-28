//! 系统媒体会话：把当前播放同步到系统界面（Now Playing / 锁屏 / 浏览器媒体控件），
//! 并把系统媒体键与远程控制命令回传给应用。
//!
//! - macOS / iOS / Windows / Linux：经开源库 `souvlaki` 接入 Now Playing（macOS/iOS）、
//!   SMTC（Windows）与 MPRIS（Linux，zbus 后端）。
//! - Android：`android.media.session.MediaSession` 播报 `PlaybackState` / `Metadata`；
//!   传输键回调需要 Java 子类，按 `docs/platform-matrix.md` 不做。
//! - Web：`navigator.mediaSession`（浏览器媒体控件与媒体键）。
//! - 其它平台：[`available`] 为假，其余函数为空操作。

#[cfg(target_os = "android")]
mod android;
#[cfg(any(
    target_os = "macos",
    target_os = "ios",
    target_os = "windows",
    target_os = "linux"
))]
mod native;
#[cfg(target_arch = "wasm32")]
mod web;

use std::collections::VecDeque;
use std::sync::{Arc, Mutex, PoisonError};

/// 当前播放条目：系统媒体会话显示的元数据、进度与可用的传输动作。
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct NowPlaying {
    /// 影片名。
    pub title: String,
    /// 剧集名；与影片名相同时为空。
    pub artist: String,
    /// 专辑/季集标签；没有时为空。
    pub album: String,
    /// 封面地址；没有时为空。
    pub artwork: String,
    /// 总时长（毫秒）；直播等未知时长为 `None`。
    pub duration_ms: Option<u64>,
    /// 当前播放位置（毫秒）。
    pub position_ms: u64,
    /// 是否正在播放（否则为暂停/缓冲）。
    pub playing: bool,
    /// 是否有下一集/下一台。
    pub can_next: bool,
    /// 是否有上一集/上一台。
    pub can_previous: bool,
}

/// 系统媒体会话回传的控制命令。
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum MediaCommand {
    /// 开始播放。
    Play,
    /// 暂停。
    Pause,
    /// 播放/暂停切换。
    Toggle,
    /// 停止（暂停并回到开头）。
    Stop,
    /// 下一集/下一台。
    Next,
    /// 上一集/上一台。
    Previous,
    /// 跳到指定位置（毫秒）。
    SeekTo(u64),
    /// 相对当前位置跳转（毫秒，正数向前、负数向后）。
    SeekBy(i64),
    /// 设置音量（0.0–1.0）。
    SetVolume(f32),
}

static COMMANDS: Mutex<VecDeque<MediaCommand>> = Mutex::new(VecDeque::new());
static WAKER: Mutex<Option<Arc<dyn Fn() + Send + Sync>>> = Mutex::new(None);

/// 当前平台是否有系统媒体会话实现。
#[must_use]
pub fn available() -> bool {
    #[cfg(any(
        target_os = "macos",
        target_os = "ios",
        target_os = "windows",
        target_os = "linux"
    ))]
    {
        native::available()
    }
    #[cfg(target_os = "android")]
    {
        android::available()
    }
    #[cfg(target_arch = "wasm32")]
    {
        web::available()
    }
    #[cfg(not(any(
        target_os = "macos",
        target_os = "ios",
        target_os = "windows",
        target_os = "linux",
        target_os = "android",
        target_arch = "wasm32"
    )))]
    {
        false
    }
}

/// 把当前播放状态同步到系统媒体会话；不支持的平台为空操作。
pub fn update(state: &NowPlaying) {
    #[cfg(any(
        target_os = "macos",
        target_os = "ios",
        target_os = "windows",
        target_os = "linux"
    ))]
    native::update(state);
    #[cfg(target_os = "android")]
    android::update(state);
    #[cfg(target_arch = "wasm32")]
    web::update(state);
    #[cfg(not(any(
        target_os = "macos",
        target_os = "ios",
        target_os = "windows",
        target_os = "linux",
        target_os = "android",
        target_arch = "wasm32"
    )))]
    {
        let _ = state;
    }
}

/// 结束当前系统媒体会话（清空 Now Playing、停用会话）；不支持的平台为空操作。
pub fn clear() {
    #[cfg(any(
        target_os = "macos",
        target_os = "ios",
        target_os = "windows",
        target_os = "linux"
    ))]
    native::clear();
    #[cfg(target_os = "android")]
    android::clear();
    #[cfg(target_arch = "wasm32")]
    web::clear();
}

/// 取一条系统回传的控制命令；没有时返回 `None`。
#[must_use]
pub fn poll_command() -> Option<MediaCommand> {
    COMMANDS
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .pop_front()
}

/// 注册唤醒回调：系统线程收到控制命令时调用，让应用循环尽快来取。
pub fn set_waker(waker: Arc<dyn Fn() + Send + Sync>) {
    *WAKER.lock().unwrap_or_else(PoisonError::into_inner) = Some(waker);
}

/// souvlaki / Web 实现共用的命令入队与唤醒（Android 没有传输键回调，不调用）。
#[cfg(any(
    target_os = "macos",
    target_os = "ios",
    target_os = "windows",
    target_os = "linux",
    target_arch = "wasm32"
))]
pub(crate) fn push_command(command: MediaCommand) {
    COMMANDS
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .push_back(command);
    let waker = WAKER.lock().unwrap_or_else(PoisonError::into_inner).clone();
    if let Some(waker) = waker {
        waker();
    }
}

#[cfg(all(
    test,
    any(
        target_os = "macos",
        target_os = "ios",
        target_os = "windows",
        target_os = "linux",
        target_arch = "wasm32"
    )
))]
mod tests {
    #![allow(clippy::unwrap_used, reason = "测试断言用 unwrap 失败即失败")]

    use super::*;

    #[test]
    fn commands_are_polled_in_order_and_wake_the_application() {
        let woken = Arc::new(Mutex::new(0_usize));
        let counter = Arc::clone(&woken);
        set_waker(Arc::new(move || {
            *counter.lock().unwrap() += 1;
        }));
        push_command(MediaCommand::Play);
        push_command(MediaCommand::SeekTo(1_500));
        assert_eq!(poll_command(), Some(MediaCommand::Play));
        assert_eq!(poll_command(), Some(MediaCommand::SeekTo(1_500)));
        assert_eq!(poll_command(), None);
        assert_eq!(*woken.lock().unwrap(), 2);
    }
}

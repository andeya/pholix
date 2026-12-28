//! 桌面与 Apple 平台的系统媒体会话：经 `souvlaki` 接入 macOS/iOS Now Playing、
//! Windows SMTC 与 Linux MPRIS（zbus 后端，不依赖 C libdbus）。
//!
//! souvlaki 的行为决定了这里的调用方式：
//! - macOS/iOS 的 `set_metadata` 会重建整个 Now Playing 字典（不含进度），所以只在元数据变化时调用，
//!   且先写元数据再写播放状态（`set_playback` 只更新进度与播放/暂停状态）；
//! - macOS 的封面地址在后台队列加载，iOS 只支持本地文件，所以 iOS 只转发本地封面；
//! - Apple 上所有远程命令始终启用（不能按上下集可用性开关），也不提供 Stop 命令；
//! - Windows 必须提供窗口句柄，拿不到时跳过本次同步，下一帧再试。

#![cfg_attr(
    target_os = "windows",
    allow(
        unsafe_code,
        reason = "Windows SMTC 需要窗口句柄，只能调 Win32 接口枚举本进程窗口"
    )
)]

use std::sync::{Mutex, PoisonError};
use std::time::Duration;

use souvlaki::{
    MediaControlEvent, MediaControls, MediaMetadata, MediaPlayback, MediaPosition, PlatformConfig,
    SeekDirection,
};

use super::{MediaCommand, NowPlaying, push_command};

/// Linux MPRIS 在会话总线上注册的名字（`org.mpris.MediaPlayer2.pholix`）。
const DBUS_NAME: &str = "pholix";
/// 系统媒体界面显示的应用名。
const DISPLAY_NAME: &str = "Pholix";
/// 系统只给“快进/快退”方向、没给步长时的默认跳转量（毫秒）。
const SEEK_STEP_MS: i64 = 10_000;

/// 元数据中决定系统界面显示内容的字段；进度与播放状态不参与比较。
#[derive(Debug, Clone, PartialEq, Eq)]
struct MetadataKey {
    title: String,
    artist: String,
    album: String,
    cover: Option<String>,
    duration_ms: Option<u64>,
}

impl MetadataKey {
    fn of(state: &NowPlaying) -> Self {
        Self {
            title: state.title.clone(),
            artist: state.artist.clone(),
            album: state.album.clone(),
            cover: effective_cover(&state.artwork).map(str::to_owned),
            duration_ms: state.duration_ms,
        }
    }

    fn metadata(&self) -> MediaMetadata<'_> {
        MediaMetadata {
            title: non_empty(&self.title),
            artist: non_empty(&self.artist),
            album: non_empty(&self.album),
            cover_url: self.cover.as_deref(),
            duration: self.duration_ms.map(Duration::from_millis),
        }
    }
}

/// 当前有效的媒体控制句柄及其上次写入的元数据。
struct Entry {
    controls: MediaControls,
    metadata: Option<MetadataKey>,
}

static CONTROLS: Mutex<Option<Entry>> = Mutex::new(None);

pub(super) fn available() -> bool {
    true
}

pub(super) fn update(state: &NowPlaying) {
    let mut slot = CONTROLS.lock().unwrap_or_else(PoisonError::into_inner);
    let Some(entry) = ensure(&mut slot) else {
        return;
    };
    let key = MetadataKey::of(state);
    if entry.metadata.as_ref() != Some(&key) && entry.controls.set_metadata(key.metadata()).is_ok()
    {
        entry.metadata = Some(key);
    }
    let progress = Some(MediaPosition(Duration::from_millis(state.position_ms)));
    let playback = if state.playing {
        MediaPlayback::Playing { progress }
    } else {
        MediaPlayback::Paused { progress }
    };
    let _ = entry.controls.set_playback(playback);
}

pub(super) fn clear() {
    let mut slot = CONTROLS.lock().unwrap_or_else(PoisonError::into_inner);
    let Some(entry) = slot.as_mut() else {
        return;
    };
    let _ = entry.controls.set_playback(MediaPlayback::Stopped);
    // 空字符串能覆盖 Windows SMTC 的文字字段；macOS/iOS 得到不含播放字段的字典，
    // MPRIS 得到只剩 trackid 的元数据，都不再显示旧条目。
    let cleared = MediaMetadata {
        title: Some(""),
        artist: Some(""),
        album: Some(""),
        cover_url: None,
        duration: None,
    };
    let _ = entry.controls.set_metadata(cleared);
    entry.metadata = None;
}

/// 取（必要时创建）媒体控制句柄；Windows 上还没找到窗口句柄时返回 `None`。
fn ensure(slot: &mut Option<Entry>) -> Option<&mut Entry> {
    if slot.is_none() {
        *slot = create();
    }
    slot.as_mut()
}

fn create() -> Option<Entry> {
    #[cfg(target_os = "windows")]
    let hwnd = Some(platform_hwnd()?);
    #[cfg(not(target_os = "windows"))]
    let hwnd = platform_hwnd();
    let config = PlatformConfig {
        display_name: DISPLAY_NAME,
        dbus_name: DBUS_NAME,
        hwnd,
    };
    let mut controls = MediaControls::new(config).ok()?;
    controls
        .attach(|event| {
            if let Some(command) = map_event(&event) {
                push_command(command);
            }
        })
        .ok()?;
    Some(Entry {
        controls,
        metadata: None,
    })
}

/// 把 souvlaki 的回传事件翻译成应用侧命令；不关心的系统事件返回 `None`。
fn map_event(event: &MediaControlEvent) -> Option<MediaCommand> {
    match event {
        MediaControlEvent::Play => Some(MediaCommand::Play),
        MediaControlEvent::Pause => Some(MediaCommand::Pause),
        MediaControlEvent::Toggle => Some(MediaCommand::Toggle),
        MediaControlEvent::Stop => Some(MediaCommand::Stop),
        MediaControlEvent::Next => Some(MediaCommand::Next),
        MediaControlEvent::Previous => Some(MediaCommand::Previous),
        MediaControlEvent::Seek(direction) => {
            Some(MediaCommand::SeekBy(seek_step(*direction, SEEK_STEP_MS)))
        }
        MediaControlEvent::SeekBy(direction, duration) => {
            let millis = i64::try_from(duration.as_millis()).unwrap_or(i64::MAX);
            Some(MediaCommand::SeekBy(seek_step(*direction, millis)))
        }
        MediaControlEvent::SetPosition(position) => {
            let millis = u64::try_from(position.0.as_millis()).unwrap_or(u64::MAX);
            Some(MediaCommand::SeekTo(millis))
        }
        MediaControlEvent::SetVolume(volume) => {
            Some(MediaCommand::SetVolume(volume.clamp(0.0, 1.0) as f32))
        }
        _ => None,
    }
}

/// 按方向给跳转量加正负号。
fn seek_step(direction: SeekDirection, millis: i64) -> i64 {
    match direction {
        SeekDirection::Forward => millis,
        SeekDirection::Backward => -millis,
    }
}

/// 非空字符串作为元数据字段；空串交给 `None` 让平台不显示。
fn non_empty(value: &str) -> Option<&str> {
    (!value.is_empty()).then_some(value)
}

/// 交给 souvlaki 的封面地址：iOS 只能读本地文件，远程封面直接忽略。
#[cfg(target_os = "ios")]
fn effective_cover(artwork: &str) -> Option<&str> {
    (artwork.starts_with("file://") || artwork.starts_with('/')).then_some(artwork)
}

#[cfg(not(target_os = "ios"))]
fn effective_cover(artwork: &str) -> Option<&str> {
    non_empty(artwork)
}

/// 查找本进程的主窗口句柄；非 Windows 平台不使用窗口句柄。
#[cfg(not(target_os = "windows"))]
fn platform_hwnd() -> Option<*mut std::ffi::c_void> {
    None
}

#[cfg(target_os = "windows")]
fn platform_hwnd() -> Option<*mut std::ffi::c_void> {
    use std::ffi::c_void;

    use windows::Win32::Foundation::{HWND, LPARAM};
    use windows::Win32::UI::WindowsAndMessaging::{
        EnumWindows, GetWindowThreadProcessId, IsWindowVisible,
    };
    use windows::core::BOOL;

    struct WindowSearch {
        pid: u32,
        found: Option<HWND>,
    }

    unsafe extern "system" fn first_visible_window(hwnd: HWND, lparam: LPARAM) -> BOOL {
        // SAFETY: lparam 由 `platform_hwnd` 传入，指向调用栈上存活到枚举结束的 WindowSearch。
        let search = unsafe { &mut *(lparam.0 as *mut WindowSearch) };
        let mut pid = 0_u32;
        // SAFETY: hwnd 是系统回调传入的窗口句柄；pid 指向本栈帧内的可写变量。
        unsafe { GetWindowThreadProcessId(hwnd, Some(&raw mut pid)) };
        // SAFETY: IsWindowVisible 只查询窗口的可见性，不修改状态。
        let visible = unsafe { IsWindowVisible(hwnd) }.as_bool();
        if pid == search.pid && visible {
            search.found = Some(hwnd);
            return BOOL(0);
        }
        BOOL(1)
    }

    let mut search = WindowSearch {
        pid: std::process::id(),
        found: None,
    };
    let lparam = LPARAM(std::ptr::from_mut(&mut search).cast::<c_void>() as isize);
    // SAFETY: 回调只在本次 EnumWindows 调用期间使用 search，返回后不再访问。
    let _ = unsafe { EnumWindows(Some(first_visible_window), lparam) };
    search.found.map(|hwnd| hwnd.0)
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, reason = "测试断言用 unwrap 失败即失败")]
    #![cfg_attr(
        target_os = "macos",
        allow(
            unsafe_code,
            reason = "测试读回 Now Playing 信息中心只能调 MediaPlayer 接口"
        )
    )]

    use super::*;

    #[test]
    fn control_events_map_to_application_commands() {
        assert_eq!(
            map_event(&MediaControlEvent::Play),
            Some(MediaCommand::Play)
        );
        assert_eq!(
            map_event(&MediaControlEvent::Pause),
            Some(MediaCommand::Pause)
        );
        assert_eq!(
            map_event(&MediaControlEvent::Toggle),
            Some(MediaCommand::Toggle)
        );
        assert_eq!(
            map_event(&MediaControlEvent::Stop),
            Some(MediaCommand::Stop)
        );
        assert_eq!(
            map_event(&MediaControlEvent::Next),
            Some(MediaCommand::Next)
        );
        assert_eq!(
            map_event(&MediaControlEvent::Previous),
            Some(MediaCommand::Previous)
        );
        assert_eq!(
            map_event(&MediaControlEvent::Seek(SeekDirection::Forward)),
            Some(MediaCommand::SeekBy(SEEK_STEP_MS))
        );
        assert_eq!(
            map_event(&MediaControlEvent::Seek(SeekDirection::Backward)),
            Some(MediaCommand::SeekBy(-SEEK_STEP_MS))
        );
        assert_eq!(
            map_event(&MediaControlEvent::SeekBy(
                SeekDirection::Forward,
                Duration::from_millis(2_500)
            )),
            Some(MediaCommand::SeekBy(2_500))
        );
        assert_eq!(
            map_event(&MediaControlEvent::SetPosition(MediaPosition(
                Duration::from_millis(1_200)
            ))),
            Some(MediaCommand::SeekTo(1_200))
        );
        assert_eq!(
            map_event(&MediaControlEvent::SetVolume(1.5)),
            Some(MediaCommand::SetVolume(1.0))
        );
        assert_eq!(map_event(&MediaControlEvent::SetShuffle(true)), None);
        assert_eq!(map_event(&MediaControlEvent::Quit), None);
    }

    /// 在测试进程里真实写一次 Now Playing 信息并读回；没有应用包也能读写信息中心。
    #[cfg(target_os = "macos")]
    #[test]
    fn update_writes_now_playing_info_and_clear_removes_it() {
        use objc2_foundation::NSString;
        use objc2_media_player::{
            MPMediaItemPropertyTitle, MPNowPlayingInfoCenter, MPNowPlayingPlaybackState,
        };

        let state = NowPlaying {
            title: "示例影片".to_owned(),
            artist: "第 1 集".to_owned(),
            album: String::new(),
            artwork: String::new(),
            duration_ms: Some(120_000),
            position_ms: 30_000,
            playing: true,
            can_next: true,
            can_previous: false,
        };
        update(&state);
        // SAFETY: 信息中心是进程级单例，读取刚写入的字典与播放状态。
        let info = unsafe { MPNowPlayingInfoCenter::defaultCenter() };
        // SAFETY: 同上。
        let dict = unsafe { info.nowPlayingInfo() }.expect("now playing info");
        // SAFETY: 键是框架导出的常量字符串。
        let title_key = unsafe { MPMediaItemPropertyTitle };
        let title = dict
            .objectForKey(title_key)
            .and_then(|value| value.downcast::<NSString>().ok())
            .map(|value| value.to_string());
        assert_eq!(title.as_deref(), Some("示例影片"));
        // SAFETY: 信息中心是进程级单例，读取播放状态。
        let playing = unsafe { info.playbackState() };
        assert_eq!(playing, MPNowPlayingPlaybackState::Playing);
        clear();
        // SAFETY: 清空后字典里不再有标题（空字典或空字符串），播放状态为停止。
        let cleared = unsafe { info.nowPlayingInfo() };
        let cleared_title = cleared
            .as_ref()
            .and_then(|dict| dict.objectForKey(title_key))
            .and_then(|value| value.downcast::<NSString>().ok())
            .map(|value| value.to_string());
        assert!(
            cleared_title.as_deref().is_none_or(str::is_empty),
            "清空后不再显示旧标题：{cleared_title:?}"
        );
        // SAFETY: 信息中心是进程级单例，读取播放状态。
        let stopped = unsafe { info.playbackState() };
        assert_eq!(stopped, MPNowPlayingPlaybackState::Stopped);
    }
}

//! Apple（macOS / iOS）系统媒体会话：`MPNowPlayingInfoCenter` 播报当前播放，
//! `MPRemoteCommandCenter` 接收媒体键与锁屏/控制中心的播放控制。

#![allow(
    unsafe_code,
    reason = "系统媒体会话只有 MediaPlayer 框架的 Objective-C 接口"
)]

use std::ptr::NonNull;
use std::sync::OnceLock;

use block2::RcBlock;
use objc2::ClassType;
use objc2::rc::{Retained, autoreleasepool};
use objc2::runtime::AnyObject;
use objc2_foundation::{NSDictionary, NSNumber, NSString};
#[cfg(target_os = "macos")]
use objc2_media_player::MPNowPlayingPlaybackState;
use objc2_media_player::{
    MPChangePlaybackPositionCommandEvent, MPMediaItemPropertyAlbumTitle, MPMediaItemPropertyArtist,
    MPMediaItemPropertyPlaybackDuration, MPMediaItemPropertyTitle, MPNowPlayingInfoCenter,
    MPNowPlayingInfoPropertyElapsedPlaybackTime, MPNowPlayingInfoPropertyPlaybackRate,
    MPRemoteCommand, MPRemoteCommandCenter, MPRemoteCommandEvent, MPRemoteCommandHandlerStatus,
};

use super::{MediaCommand, NowPlaying, push_command};

static INSTALLED: OnceLock<()> = OnceLock::new();

pub(super) fn available() -> bool {
    true
}

pub(super) fn update(state: &NowPlaying) {
    install();
    autoreleasepool(|_| {
        // SAFETY: Now Playing 信息中心是进程级单例，调用只读写其状态。
        let info = unsafe { MPNowPlayingInfoCenter::defaultCenter() };
        let mut keys: Vec<&'static NSString> = Vec::new();
        let mut values: Vec<Retained<AnyObject>> = Vec::new();
        if !state.title.is_empty() {
            // SAFETY: 框架导出的常量键，进程存活期间有效。
            keys.push(unsafe { MPMediaItemPropertyTitle });
            values.push(NSString::from_str(&state.title).into());
        }
        if !state.artist.is_empty() {
            // SAFETY: 同上。
            keys.push(unsafe { MPMediaItemPropertyArtist });
            values.push(NSString::from_str(&state.artist).into());
        }
        if !state.album.is_empty() {
            // SAFETY: 同上。
            keys.push(unsafe { MPMediaItemPropertyAlbumTitle });
            values.push(NSString::from_str(&state.album).into());
        }
        if let Some(duration_ms) = state.duration_ms {
            // SAFETY: 同上。
            keys.push(unsafe { MPMediaItemPropertyPlaybackDuration });
            values.push(NSNumber::new_f64(duration_ms as f64 / 1000.0).into());
        }
        // SAFETY: 框架导出的属性键，进程存活期间有效。
        keys.push(unsafe { MPNowPlayingInfoPropertyElapsedPlaybackTime });
        values.push(NSNumber::new_f64(state.position_ms as f64 / 1000.0).into());
        // SAFETY: 同上。
        keys.push(unsafe { MPNowPlayingInfoPropertyPlaybackRate });
        let rate = if state.playing { 1.0 } else { 0.0 };
        values.push(NSNumber::new_f64(rate).into());
        let info_dict = NSDictionary::<NSString, AnyObject>::from_retained_objects(&keys, &values);
        // SAFETY: 字典由本函数构造且包含合法键值，setNowPlayingInfo: 只读取并复制它。
        unsafe { info.setNowPlayingInfo(Some(&info_dict)) };
        #[cfg(target_os = "macos")]
        {
            let playback = if state.playing {
                MPNowPlayingPlaybackState::Playing
            } else {
                MPNowPlayingPlaybackState::Paused
            };
            // SAFETY: macOS 需要显式同步播放状态，系统据此分派媒体键与控制中心按钮。
            unsafe { info.setPlaybackState(playback) };
        }
        apply_command_state(state);
    });
}

pub(super) fn clear() {
    autoreleasepool(|_| {
        // SAFETY: Now Playing 信息中心是进程级单例。
        let info = unsafe { MPNowPlayingInfoCenter::defaultCenter() };
        // SAFETY: 传 None 清空当前播放信息。
        unsafe { info.setNowPlayingInfo(None) };
        #[cfg(target_os = "macos")]
        {
            // SAFETY: 同步停止状态，让系统收起控制中心条目。
            unsafe { info.setPlaybackState(MPNowPlayingPlaybackState::Stopped) };
        }
        // SAFETY: 共享命令中心是进程级单例。
        let center = unsafe { MPRemoteCommandCenter::sharedCommandCenter() };
        // SAFETY: 各命令对象由命令中心持有，setEnabled: 只改按钮可用性。
        unsafe {
            center.playCommand().setEnabled(false);
            center.pauseCommand().setEnabled(false);
            center.togglePlayPauseCommand().setEnabled(false);
            center.nextTrackCommand().setEnabled(false);
            center.previousTrackCommand().setEnabled(false);
            center.changePlaybackPositionCommand().setEnabled(false);
        }
    });
}

/// 按当前状态开关控制中心/锁屏上的各按钮。
fn apply_command_state(state: &NowPlaying) {
    // SAFETY: 共享命令中心是进程级单例。
    let center = unsafe { MPRemoteCommandCenter::sharedCommandCenter() };
    let seekable = state.duration_ms.is_some_and(|duration| duration > 0);
    // SAFETY: 各命令对象由命令中心持有，setEnabled: 只改按钮可用性。
    unsafe {
        center.playCommand().setEnabled(!state.playing);
        center.pauseCommand().setEnabled(state.playing);
        center.togglePlayPauseCommand().setEnabled(true);
        center.nextTrackCommand().setEnabled(state.can_next);
        center.previousTrackCommand().setEnabled(state.can_previous);
        center.changePlaybackPositionCommand().setEnabled(seekable);
    }
}

/// 注册一次远程命令回调：事件线程只把命令入队并唤醒应用，播放动作留给应用循环。
fn install() {
    INSTALLED.get_or_init(|| {
        // SAFETY: 共享命令中心是进程级单例。
        let center = unsafe { MPRemoteCommandCenter::sharedCommandCenter() };
        // SAFETY: 各命令对象由命令中心持有，进程存活期间有效。
        unsafe {
            register(&center.playCommand(), |_| {
                push_command(MediaCommand::Play);
                MPRemoteCommandHandlerStatus::Success
            });
            register(&center.pauseCommand(), |_| {
                push_command(MediaCommand::Pause);
                MPRemoteCommandHandlerStatus::Success
            });
            register(&center.togglePlayPauseCommand(), |_| {
                push_command(MediaCommand::Toggle);
                MPRemoteCommandHandlerStatus::Success
            });
            register(&center.stopCommand(), |_| {
                push_command(MediaCommand::Stop);
                MPRemoteCommandHandlerStatus::Success
            });
            register(&center.nextTrackCommand(), |_| {
                push_command(MediaCommand::Next);
                MPRemoteCommandHandlerStatus::Success
            });
            register(&center.previousTrackCommand(), |_| {
                push_command(MediaCommand::Previous);
                MPRemoteCommandHandlerStatus::Success
            });
            register(&center.changePlaybackPositionCommand(), |event| {
                // SAFETY: 事件指针由系统在回调期间保证有效。
                let event = event.as_ref();
                let Some(position) = downcast_position_event(event) else {
                    return MPRemoteCommandHandlerStatus::CommandFailed;
                };
                // SAFETY: 已确认事件是 MPChangePlaybackPositionCommandEvent。
                let seconds = position.positionTime();
                if !seconds.is_finite() || seconds < 0.0 {
                    return MPRemoteCommandHandlerStatus::Success;
                }
                push_command(MediaCommand::SeekTo((seconds * 1000.0).round() as u64));
                MPRemoteCommandHandlerStatus::Success
            });
        }
    });
}

fn downcast_position_event(
    event: &MPRemoteCommandEvent,
) -> Option<&MPChangePlaybackPositionCommandEvent> {
    event
        .as_super()
        .as_super()
        .downcast_ref::<MPChangePlaybackPositionCommandEvent>()
}

fn register(
    command: &MPRemoteCommand,
    handler: impl Fn(NonNull<MPRemoteCommandEvent>) -> MPRemoteCommandHandlerStatus + 'static,
) {
    let block = RcBlock::new(handler);
    // SAFETY: command 来自共享命令中心；block 的参数与返回类型和 addTargetWithHandler: 一致，
    // 命令中心会复制并持有该 block。
    let token = unsafe { command.addTargetWithHandler(&block) };
    // 返回的 opaque 目标只用于 removeTarget:；命令中心自行持有回调，进程内一直有效，
    // 这里不释放目标以免将来需要摘除时找不到。
    std::mem::forget(token);
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, reason = "测试断言用 unwrap 失败即失败")]

    use super::*;

    /// 在测试进程里真实写一次 Now Playing 信息并读回；没有应用包也能读写信息中心。
    #[test]
    fn update_writes_now_playing_info_and_clear_removes_it() {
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
        // SAFETY: 信息中心是进程级单例，读取刚写入的字典。
        let info = unsafe { MPNowPlayingInfoCenter::defaultCenter().nowPlayingInfo() }
            .expect("now playing info");
        // SAFETY: 键是框架导出的常量字符串。
        let title_key = unsafe { MPMediaItemPropertyTitle };
        let title = info
            .objectForKey(title_key)
            .and_then(|value| value.downcast::<NSString>().ok())
            .map(|value| value.to_string());
        assert_eq!(title.as_deref(), Some("示例影片"));
        clear();
        // SAFETY: 清空后信息中心应不再返回字典。
        assert!(unsafe { MPNowPlayingInfoCenter::defaultCenter().nowPlayingInfo() }.is_none());
    }
}

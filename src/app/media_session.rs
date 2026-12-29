//! 系统媒体会话（Now Playing / 锁屏 / 浏览器媒体控件）同步与远程命令处理。
//!
//! 播放状态每帧检查一次：元数据、播放/暂停或切集可用性变化立即同步，进度按秒节流；
//! 系统回传的媒体键/控制中心命令落到当前播放器与剧集上。平台接入统一走 Rune 的
//! `rune::media::MediaSession`（macOS/iOS Now Playing、Windows SMTC、Linux MPRIS、
//! Android MediaSession、Web `navigator.mediaSession`）。

use std::sync::{Mutex, PoisonError};

use rune::media::{
    MediaAction, MediaArtwork, MediaCommand as RemoteCommand, MediaPlayback, MediaSession,
    MediaSessionConfig, NowPlaying as MediaMetadata,
};

use super::*;

/// 当前平台媒体会话的应用标识（Linux MPRIS2 总线名后缀、Android MediaSession tag）。
const APP_ID: &str = "pholix";
/// 系统媒体界面显示的应用名（Linux MPRIS2 Identity）。
const DISPLAY_NAME: &str = "Pholix";
/// 系统只给方向、没给步长时的默认跳转秒数。
const SKIP_SECONDS: f64 = 15.0;

/// 当前播放条目：系统媒体会话显示的元数据、进度与可用的传输动作。
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct NowPlaying {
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
pub(crate) enum MediaCommand {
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
}

/// 进程内唯一的系统媒体会话；离开播放页时清空并释放。
static SESSION: Mutex<Option<MediaSession>> = Mutex::new(None);
/// 系统线程收到控制命令时的唤醒回调，会话创建时挂上。
static WAKER: Mutex<Option<Waker>> = Mutex::new(None);

/// 注册唤醒回调：系统线程收到控制命令时调用，让应用循环尽快来取。
pub(crate) fn set_waker(waker: Waker) {
    *WAKER.lock().unwrap_or_else(PoisonError::into_inner) = Some(waker.clone());
    let guard = SESSION.lock().unwrap_or_else(PoisonError::into_inner);
    if let Some(session) = guard.as_ref() {
        session.set_waker(waker);
    }
}

/// 每帧同步系统媒体会话并处理回传的媒体键/控制中心命令。
pub(crate) fn poll_media_session(state: &mut AppState, now: f64) -> bool {
    let mut dirty = poll_media_commands(state);
    dirty |= sync_media_session(state, now);
    dirty
}

/// 系统回传的命令：只播放页有可操作的播放器，其它页面忽略。
fn poll_media_commands(state: &mut AppState) -> bool {
    let mut dirty = false;
    loop {
        let command = {
            let guard = SESSION.lock().unwrap_or_else(PoisonError::into_inner);
            let Some(session) = guard.as_ref() else {
                break;
            };
            session.next_command()
        };
        let Some(command) = command else {
            break;
        };
        if state.screen != Screen::Player {
            continue;
        }
        if let Some(command) = map_remote_command(command) {
            dirty |= apply_media_command(state, command);
        }
    }
    dirty
}

/// 把 Rune 的平台命令换算成应用层命令；未启用的动作不会到达这里，其余忽略。
pub(crate) fn map_remote_command(command: RemoteCommand) -> Option<MediaCommand> {
    match command {
        RemoteCommand::Play => Some(MediaCommand::Play),
        RemoteCommand::Pause => Some(MediaCommand::Pause),
        RemoteCommand::TogglePlayPause => Some(MediaCommand::Toggle),
        RemoteCommand::Stop => Some(MediaCommand::Stop),
        RemoteCommand::NextTrack => Some(MediaCommand::Next),
        RemoteCommand::PreviousTrack => Some(MediaCommand::Previous),
        RemoteCommand::SeekTo(seconds) => seconds_to_ms(seconds).map(MediaCommand::SeekTo),
        RemoteCommand::SkipForward(seconds) => Some(MediaCommand::SeekBy(skip_ms(seconds))),
        RemoteCommand::SkipBackward(seconds) => Some(MediaCommand::SeekBy(-skip_ms(seconds))),
        _ => None,
    }
}

/// 非负有限秒数换算为毫秒。
fn seconds_to_ms(seconds: f64) -> Option<u64> {
    if seconds.is_finite() && seconds >= 0.0 {
        Some((seconds * 1000.0).round() as u64)
    } else {
        None
    }
}

/// 快进/快退步长（毫秒）；平台未给步长时用默认值。
fn skip_ms(seconds: Option<f64>) -> i64 {
    let seconds = seconds
        .filter(|value| value.is_finite() && *value > 0.0)
        .unwrap_or(SKIP_SECONDS);
    (seconds * 1000.0).round() as i64
}

/// 把一条系统命令落到当前播放器/剧集上；返回是否改变了界面状态。
pub(crate) fn apply_media_command(state: &mut AppState, command: MediaCommand) -> bool {
    if state.media.is_none() {
        return false;
    }
    match command {
        MediaCommand::Play => {
            if let Some(clip) = state.media.as_ref() {
                clip.play();
            }
            true
        }
        MediaCommand::Pause => {
            if let Some(clip) = state.media.as_ref() {
                clip.pause();
            }
            true
        }
        MediaCommand::Toggle => {
            toggle_playback(state);
            true
        }
        MediaCommand::Stop => {
            if let Some(clip) = state.media.as_ref() {
                clip.pause();
                clip.seek(0.0);
            }
            true
        }
        MediaCommand::Next => state.step_episode(true),
        MediaCommand::Previous => state.step_episode(false),
        MediaCommand::SeekTo(position_ms) => {
            if let Some(clip) = state.media.as_ref() {
                let seconds = position_ms as f64 / 1000.0;
                let target = clip
                    .duration()
                    .filter(|duration| duration.is_finite() && *duration > 0.0)
                    .map_or(seconds, |duration| seconds.min(duration));
                clip.seek(target.max(0.0));
            }
            true
        }
        MediaCommand::SeekBy(delta_ms) => state.seek_by(delta_ms as f64 / 1000.0),
    }
}

/// 把当前播放状态同步到系统媒体会话；离开播放页或没有播放器时清空会话。
pub(crate) fn sync_media_session(state: &mut AppState, now: f64) -> bool {
    let desired = match (state.screen, state.media.as_ref()) {
        (Screen::Player, Some(clip)) => Some(desired_now_playing(state, clip)),
        _ => None,
    };
    let Some(desired) = desired else {
        if state.now_playing.take().is_some() {
            clear_media_session();
        }
        return false;
    };
    let due = match state.now_playing.as_ref() {
        None => true,
        Some(last) => {
            now_playing_changed(last, &desired)
                || last.position_ms.abs_diff(desired.position_ms) >= 1000
                || (desired.playing && now - state.now_playing_at >= 1.0)
        }
    };
    if due {
        update_media_session(&desired);
        state.now_playing = Some(desired);
        state.now_playing_at = now;
    }
    false
}

/// 取（必要时创建）进程内唯一的媒体会话；平台不支持或打开失败时返回 `None`。
fn media_session() -> Option<MediaSession> {
    let mut guard = SESSION.lock().unwrap_or_else(PoisonError::into_inner);
    if let Some(session) = guard.as_ref() {
        return Some(session.clone());
    }
    let session = MediaSession::open(MediaSessionConfig::new(APP_ID, DISPLAY_NAME)).ok()?;
    if let Some(waker) = WAKER.lock().unwrap_or_else(PoisonError::into_inner).clone() {
        session.set_waker(waker);
    }
    *guard = Some(session.clone());
    Some(session)
}

/// 把一条播放状态写进系统媒体会话：启用的动作、元数据与进度锚点。
fn update_media_session(desired: &NowPlaying) {
    let Some(session) = media_session() else {
        return;
    };
    let mut actions = vec![
        MediaAction::Play,
        MediaAction::Pause,
        MediaAction::TogglePlayPause,
        MediaAction::Stop,
    ];
    if desired.can_next {
        actions.push(MediaAction::NextTrack);
    }
    if desired.can_previous {
        actions.push(MediaAction::PreviousTrack);
    }
    if desired.duration_ms.is_some_and(|duration| duration > 0) {
        actions.push(MediaAction::SeekTo);
    }
    session.set_actions(&actions);

    let mut metadata = MediaMetadata::new();
    if !desired.title.is_empty() {
        metadata.title = Some(desired.title.clone());
    }
    if !desired.artist.is_empty() {
        metadata.artist = Some(desired.artist.clone());
    }
    if !desired.album.is_empty() {
        metadata.album = Some(desired.album.clone());
    }
    if let Some(duration_ms) = desired.duration_ms {
        metadata.duration = Some(duration_ms as f64 / 1000.0);
    }
    if !desired.artwork.is_empty() {
        metadata.artwork = Some(MediaArtwork::url(desired.artwork.clone()));
    }
    session.set_now_playing(Some(metadata));

    let position = desired.position_ms as f64 / 1000.0;
    let playback = if desired.playing {
        MediaPlayback::playing(position, 1.0)
    } else {
        MediaPlayback::paused(position)
    };
    session.set_playback(playback);
}

/// 清空并释放当前媒体会话。
fn clear_media_session() {
    let session = SESSION
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .take();
    if let Some(session) = session {
        session.clear();
    }
}

/// 当前播放器与剧集状态对应的系统媒体会话条目。
pub(crate) fn desired_now_playing(state: &AppState, clip: &Player) -> NowPlaying {
    let (can_next, can_previous) = episode_step_availability(state);
    NowPlaying {
        title: state.player_title.clone(),
        artist: state.player_artist.clone(),
        album: String::new(),
        artwork: state.player_artwork.clone(),
        duration_ms: clip
            .duration()
            .filter(|duration| duration.is_finite() && *duration > 0.0)
            .map(|duration| (duration * 1000.0).round() as u64),
        position_ms: (clip.time().max(0.0) * 1000.0).round() as u64,
        playing: clip.is_playing(),
        can_next,
        can_previous,
    }
}

/// 上一集/下一集（直播为上一台/下一台）是否可用。
fn episode_step_availability(state: &AppState) -> (bool, bool) {
    if state.player_from_live {
        let switchable = state
            .live
            .as_ref()
            .is_some_and(|live| live.channels().len() > 1);
        return (switchable, switchable);
    }
    let Some(detail) = state.detail.as_ref() else {
        return (false, false);
    };
    // `step_episode(true)` 在倒序播放时向前找上一集，这里按同一个方向换算按钮可用性。
    let next_forward = !state.rev_play;
    (
        detail.has_adjacent_episode(next_forward),
        detail.has_adjacent_episode(!next_forward),
    )
}

/// 除进度外的会话字段是否有变化（元数据、播放/暂停、切集可用性）。
pub(crate) fn now_playing_changed(last: &NowPlaying, next: &NowPlaying) -> bool {
    last.title != next.title
        || last.artist != next.artist
        || last.album != next.album
        || last.artwork != next.artwork
        || last.duration_ms != next.duration_ms
        || last.playing != next.playing
        || last.can_next != next.can_next
        || last.can_previous != next.can_previous
}

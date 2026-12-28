//! 系统媒体会话（Now Playing / 锁屏 / 浏览器媒体控件）同步与远程命令处理。
//!
//! 播放状态每帧检查一次：元数据、播放/暂停或切集可用性变化立即同步，进度按秒节流；
//! 系统回传的媒体键/控制中心命令落到当前播放器与剧集上。

use super::*;
use pholix_platform::media_session::{MediaCommand, NowPlaying};

/// 每帧同步系统媒体会话并处理回传的媒体键/控制中心命令。
pub(crate) fn poll_media_session(state: &mut AppState, now: f64) -> bool {
    let mut dirty = poll_media_commands(state);
    dirty |= sync_media_session(state, now);
    dirty
}

/// 系统回传的命令：只播放页有可操作的播放器，其它页面忽略。
fn poll_media_commands(state: &mut AppState) -> bool {
    let mut dirty = false;
    while let Some(command) = pholix_platform::media_session::poll_command() {
        if state.screen != Screen::Player {
            continue;
        }
        dirty |= apply_media_command(state, command);
    }
    dirty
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
        MediaCommand::SetVolume(volume) => {
            let changed = state.set_player_volume(volume);
            if changed {
                state.persist_volume();
            }
            changed
        }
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
            pholix_platform::media_session::clear();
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
        pholix_platform::media_session::update(&desired);
        state.now_playing = Some(desired);
        state.now_playing_at = now;
    }
    false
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

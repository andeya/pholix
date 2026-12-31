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

/// 媒体会话封面字节的在途下载：原始封面串 + 结果通道。
#[cfg(not(target_arch = "wasm32"))]
pub(crate) type ArtworkPending = (String, Receiver<Result<Vec<u8>, String>>);

/// 已下载的封面字节；Apple/Android 的媒体会话不抓远程 URL。
#[derive(Debug, Clone)]
pub(crate) struct ArtworkBytes {
    /// 原始封面串（可能带 `@Headers` 后缀），用于与 `player_artwork` 匹配。
    pub source: String,
    /// 编码图片字节（PNG/JPEG/WebP）。
    pub data: Arc<[u8]>,
    /// 图片 MIME 类型。
    pub mime: String,
}

impl PartialEq for ArtworkBytes {
    fn eq(&self, other: &Self) -> bool {
        self.source == other.source
            && self.mime == other.mime
            && (Arc::ptr_eq(&self.data, &other.data) || self.data == other.data)
    }
}

impl Eq for ArtworkBytes {}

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
    /// 已下载的封面字节；下载完成且与 `artwork` 匹配时有值。
    pub artwork_bytes: Option<ArtworkBytes>,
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
    #[cfg(not(target_arch = "wasm32"))]
    {
        dirty |= poll_session_artwork(state);
    }
    dirty |= sync_media_session(state, now);
    dirty
}

/// 媒体会话封面字节：data URI 立即解码，远程地址走封面缓存/下载管线，失败不重试。
#[cfg(not(target_arch = "wasm32"))]
pub(crate) fn poll_session_artwork(state: &mut AppState) -> bool {
    let raw = state.player_artwork.trim();
    if raw.is_empty() {
        let cleared = state.session_artwork.take().is_some()
            | state.session_artwork_pending.take().is_some()
            | !state.session_artwork_miss.is_empty();
        state.session_artwork_miss.clear();
        return cleared;
    }
    if state
        .session_artwork
        .as_ref()
        .is_some_and(|art| art.source.as_str() == raw)
        || state.session_artwork_miss.as_str() == raw
    {
        return false;
    }
    // 稳态逐帧检查零分配；只有封面变化或下载在途时才持有字符串。
    let raw = raw.to_owned();
    if let Some(image) = pholix_core::data_uri::decode_image(&raw) {
        state.session_artwork_pending = None;
        return store_session_artwork(state, &raw, image.bytes, Some(image.mime));
    }
    if let Some((source, rx)) = state.session_artwork_pending.take()
        && source == raw
    {
        match rx.try_recv() {
            Ok(Ok(bytes)) => return store_session_artwork(state, &raw, bytes, None),
            Ok(Err(_)) | Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                state.session_artwork_miss = raw;
                return false;
            }
            Err(std::sync::mpsc::TryRecvError::Empty) => {
                state.session_artwork_pending = Some((source, rx));
                return false;
            }
        }
    }
    let converted = catalog::convert_url(&raw);
    let Some((url, extra)) = super::covers::cover_spec(&converted) else {
        state.session_artwork_miss = raw;
        return false;
    };
    let mut headers = state
        .current_site
        .as_ref()
        .map(|site| site.header.clone())
        .unwrap_or_default();
    headers.extend(extra);
    let wake = state.wake.0.clone();
    if let Some(rx) = super::covers::spawn_cover(url, headers, wake) {
        state.session_artwork_pending = Some((raw, rx));
    }
    false
}

/// 存下已校验的封面字节；只接受媒体会话后端支持的 PNG/JPEG/WebP。
#[cfg(not(target_arch = "wasm32"))]
fn store_session_artwork(
    state: &mut AppState,
    source: &str,
    bytes: Vec<u8>,
    mime_hint: Option<String>,
) -> bool {
    const MAX_BYTES: usize = 16 * 1024 * 1024;
    let mime = mime_hint
        .as_deref()
        .filter(|mime| matches!(*mime, "image/png" | "image/jpeg" | "image/webp"))
        .or_else(|| artwork_mime(&bytes));
    let Some(mime) = mime else {
        state.session_artwork_miss = source.to_owned();
        return false;
    };
    if bytes.is_empty() || bytes.len() > MAX_BYTES {
        state.session_artwork_miss = source.to_owned();
        return false;
    }
    state.session_artwork = Some(ArtworkBytes {
        source: source.to_owned(),
        data: Arc::from(bytes),
        mime: mime.to_owned(),
    });
    state.session_artwork_miss.clear();
    true
}

/// 从魔数判断媒体会话支持的图片类型；GIF/BMP 等交回 URL 降级。
#[cfg(not(target_arch = "wasm32"))]
fn artwork_mime(bytes: &[u8]) -> Option<&'static str> {
    const PNG: &[u8] = &[137, 80, 78, 71, 13, 10, 26, 10];
    if bytes.starts_with(PNG) {
        return Some("image/png");
    }
    if bytes.starts_with(&[0xff, 0xd8, 0xff]) {
        return Some("image/jpeg");
    }
    if bytes.starts_with(b"RIFF") && bytes.get(8..12) == Some(b"WEBP") {
        return Some("image/webp");
    }
    None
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
///
/// 逐帧调用：先用借用视图判断是否需要更新，只有元数据变化或进度逢秒节流到期时
/// 才构造拥有所有权的 [`NowPlaying`] 与后台通知文案，稳态下每帧零分配。
pub(crate) fn sync_media_session(state: &mut AppState, now: f64) -> bool {
    let in_player = state.screen == Screen::Player;
    let Some(clip) = state.media.as_ref().filter(|_| in_player) else {
        if state.now_playing.take().is_some() {
            clear_media_session();
        }
        sync_background_notification(state, None);
        return false;
    };
    let due = match state.now_playing.as_ref() {
        None => true,
        Some(last) => {
            let view = now_playing_view(state, clip);
            last.differs_from(&view)
                || last.position_ms.abs_diff(view.position_ms) >= 1000
                || (view.playing && now - state.now_playing_at >= 1.0)
        }
    };
    if due {
        let desired = desired_now_playing(state, clip);
        let notice = background_notice(&desired);
        update_media_session(&desired);
        state.now_playing = Some(desired);
        state.now_playing_at = now;
        // 通知在会话更新之后同步：首次拉起前台服务时要能拿到 MediaSession token。
        sync_background_notification(state, Some(notice));
    }
    false
}

/// 后台播放通知的 `(标题, 副标题, 是否在播)`：只在标题、副标题或播放态变化时更新通知。
fn background_notice(desired: &NowPlaying) -> (String, String, bool) {
    let title = if desired.title.is_empty() {
        DISPLAY_NAME.to_owned()
    } else {
        desired.title.clone()
    };
    let text = match (desired.artist.is_empty(), desired.album.is_empty()) {
        (true, true) => String::new(),
        (true, false) => desired.album.clone(),
        (false, true) => desired.artist.clone(),
        (false, false) => format!("{} · {}", desired.artist, desired.album),
    };
    (title, text, desired.playing)
}

/// 同步 Android 后台播放前台服务与通知；其它平台这两个调用是空操作。
fn sync_background_notification(state: &mut AppState, notice: Option<(String, String, bool)>) {
    if state.playback_notice == notice {
        return;
    }
    match &notice {
        Some((title, text, playing)) => {
            let _ = pholix_platform::background::keep_playing_in_background(true);
            let _ = pholix_platform::background::show_playback_notification(title, text, *playing);
        }
        None => {
            let _ = pholix_platform::background::keep_playing_in_background(false);
            let _ = pholix_platform::background::hide_playback_notification();
        }
    }
    state.playback_notice = notice;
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
    metadata.artwork = media_artwork(desired);
    session.set_now_playing(Some(metadata));

    let position = desired.position_ms as f64 / 1000.0;
    let playback = if desired.playing {
        MediaPlayback::playing(position, 1.0)
    } else {
        MediaPlayback::paused(position)
    };
    session.set_playback(playback);
}

/// 会话封面：能拿到字节时优先传字节（Apple/Android 不抓远程 URL），Linux 只用 URL。
pub(crate) fn media_artwork(desired: &NowPlaying) -> Option<MediaArtwork> {
    #[cfg(target_os = "linux")]
    {
        let _ = desired.artwork_bytes.as_ref();
        return (!desired.artwork.is_empty()).then(|| MediaArtwork::url(desired.artwork.clone()));
    }
    #[cfg(not(target_os = "linux"))]
    {
        if let Some(bytes) = &desired.artwork_bytes {
            return Some(MediaArtwork::bytes(bytes.data.clone(), bytes.mime.clone()));
        }
        (!desired.artwork.is_empty()).then(|| MediaArtwork::url(desired.artwork.clone()))
    }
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

/// 当前播放状态的借用视图：逐帧比较时无需分配，只在真正更新会话时转成 [`NowPlaying`]。
struct NowPlayingView<'a> {
    title: &'a str,
    artist: &'a str,
    artwork: &'a str,
    artwork_bytes: Option<&'a ArtworkBytes>,
    duration_ms: Option<u64>,
    position_ms: u64,
    playing: bool,
    can_next: bool,
    can_previous: bool,
}

impl<'a> NowPlayingView<'a> {
    #[cfg(test)]
    fn from_now_playing(now: &'a NowPlaying) -> Self {
        Self {
            title: &now.title,
            artist: &now.artist,
            artwork: &now.artwork,
            artwork_bytes: now.artwork_bytes.as_ref(),
            duration_ms: now.duration_ms,
            position_ms: now.position_ms,
            playing: now.playing,
            can_next: now.can_next,
            can_previous: now.can_previous,
        }
    }

    fn to_now_playing(&self) -> NowPlaying {
        NowPlaying {
            title: self.title.to_owned(),
            artist: self.artist.to_owned(),
            album: String::new(),
            artwork: self.artwork.to_owned(),
            artwork_bytes: self.artwork_bytes.cloned(),
            duration_ms: self.duration_ms,
            position_ms: self.position_ms,
            playing: self.playing,
            can_next: self.can_next,
            can_previous: self.can_previous,
        }
    }
}

impl NowPlaying {
    /// 除进度外的会话字段是否与期望值不同。
    fn differs_from(&self, view: &NowPlayingView<'_>) -> bool {
        self.title != view.title
            || self.artist != view.artist
            || !self.album.is_empty()
            || self.artwork != view.artwork
            || self.artwork_bytes.as_ref() != view.artwork_bytes
            || self.duration_ms != view.duration_ms
            || self.playing != view.playing
            || self.can_next != view.can_next
            || self.can_previous != view.can_previous
    }
}

/// 当前播放器与剧集状态的借用视图（不分配）。
fn now_playing_view<'a>(state: &'a AppState, clip: &Player) -> NowPlayingView<'a> {
    let (can_next, can_previous) = episode_step_availability(state);
    let artwork = state.player_artwork.trim();
    let duration_ms = clip
        .duration()
        .filter(|duration| duration.is_finite() && *duration > 0.0)
        .map(|duration| (duration * 1000.0).round() as u64);
    NowPlayingView {
        title: &state.player_title,
        artist: &state.player_artist,
        artwork,
        #[cfg(not(target_arch = "wasm32"))]
        artwork_bytes: state
            .session_artwork
            .as_ref()
            .filter(|bytes| bytes.source.as_str() == artwork),
        #[cfg(target_arch = "wasm32")]
        artwork_bytes: None,
        duration_ms,
        position_ms: (clip.time().max(0.0) * 1000.0).round() as u64,
        playing: clip.is_playing(),
        can_next,
        can_previous,
    }
}

/// 当前播放器与剧集状态对应的系统媒体会话条目。
pub(crate) fn desired_now_playing(state: &AppState, clip: &Player) -> NowPlaying {
    now_playing_view(state, clip).to_now_playing()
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
#[cfg(test)]
pub(crate) fn now_playing_changed(last: &NowPlaying, next: &NowPlaying) -> bool {
    last.differs_from(&NowPlayingView::from_now_playing(next))
}

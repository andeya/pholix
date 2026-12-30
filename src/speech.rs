//! 播放地址 → 语音 PCM → 语音分窗（音频翻译链路在项目内的输入端）。
//!
//! Rune 的 `Player` 不暴露解码后 PCM，所以转写只能吃「自己解出来的音频」：本模块把
//! 播放地址（直连音频或 HLS 播放列表）取回来交给 [`pholix_decode`] 解码，折算成 16 kHz
//! 单声道后过 [`pholix_audio::windows`]。转写/翻译协议的传输不在这里。

use pholix_audio::vad::EnergyVad;
use pholix_audio::windows::{Event, SpeechWindow, Windows};
use pholix_decode::hls::{self, Playlist};
use pholix_decode::speech::to_speech_pcm;
use pholix_decode::{DecodeError, Pcm, container::decode_media};
use pholix_net::http::{HttpClient, HttpResponse, NetError, Request};
#[cfg(not(target_arch = "wasm32"))]
use std::time::Duration;
use url::Url;

/// 单次分析的字节上限。语音分窗不需要整片，超限即停，避免把一部电影的音频读进内存。
pub const MAX_SOURCE_BYTES: usize = 32 * 1024 * 1024;

/// 一次解析出的音频来源。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AudioSource {
    /// 已经取到手的直连音频字节。
    Direct {
        bytes: Vec<u8>,
        mime: Option<String>,
    },
    /// HLS 媒体列表：初始化段（fMP4 才有）与分段，按播放顺序。
    Segments {
        init: Option<String>,
        segments: Vec<hls::Segment>,
    },
}

/// 解析/解码失败原因。
#[derive(Debug)]
pub enum SpeechError {
    /// 取数失败（超时、TLS、连接）。
    Net(NetError),
    /// 服务端返回非 2xx。
    Status(u16),
    /// 播放列表无法解析或用到未支持特性。
    Playlist(hls::PlaylistError),
    /// 容器/编解码器不支持、无音轨或码流损坏。
    Decode(DecodeError),
    /// 主列表里没有可用的音频轨或变体。
    NoAudio,
    /// 播放地址不是合法 URL。
    BadUrl,
    /// 取数总量超过 [`MAX_SOURCE_BYTES`]。
    TooLarge,
    /// 实时翻译会话失败（仅原生端）。
    #[cfg(not(target_arch = "wasm32"))]
    Realtime(pholix_audio::realtime::RealtimeError),
    /// 实时会话被服务端拒绝（额度/权限）或报文不符。
    #[cfg(not(target_arch = "wasm32"))]
    Translate(String),
}

impl std::fmt::Display for SpeechError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Net(error) => write!(f, "{error}"),
            Self::Status(status) => write!(f, "http status {status}"),
            Self::Playlist(error) => write!(f, "{error}"),
            Self::Decode(error) => write!(f, "{error}"),
            Self::NoAudio => f.write_str("no audio track in the playlist"),
            Self::BadUrl => f.write_str("unusable play url"),
            Self::TooLarge => f.write_str("audio source exceeds the analysis budget"),
            #[cfg(not(target_arch = "wasm32"))]
            Self::Realtime(error) => write!(f, "{error}"),
            #[cfg(not(target_arch = "wasm32"))]
            Self::Translate(message) => write!(f, "translate: {message}"),
        }
    }
}

impl std::error::Error for SpeechError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Net(error) => Some(error),
            Self::Playlist(error) => Some(error),
            Self::Decode(error) => Some(error),
            #[cfg(not(target_arch = "wasm32"))]
            Self::Realtime(error) => Some(error),
            Self::Status(_)
            | Self::NoAudio
            | Self::BadUrl
            | Self::TooLarge
            | Self::Translate(_) => None,
        }
    }
}

impl From<NetError> for SpeechError {
    fn from(error: NetError) -> Self {
        Self::Net(error)
    }
}

impl From<hls::PlaylistError> for SpeechError {
    fn from(error: hls::PlaylistError) -> Self {
        Self::Playlist(error)
    }
}

impl From<DecodeError> for SpeechError {
    fn from(error: DecodeError) -> Self {
        Self::Decode(error)
    }
}

#[cfg(not(target_arch = "wasm32"))]
impl From<pholix_audio::realtime::RealtimeError> for SpeechError {
    fn from(error: pholix_audio::realtime::RealtimeError) -> Self {
        Self::Realtime(error)
    }
}

/// 解析播放地址：直连音频直接取回字节，`#EXTM3U` 则按主列表/媒体列表展开成分段。
///
/// 只做取数与播放列表展开，不解码；HLS 的分段留给调用方按需逐段处理。
///
/// # Errors
/// 取数失败、播放列表不可解析、地址非法或总量超过预算。
pub fn resolve(
    client: &HttpClient,
    url: &str,
    headers: &[(String, String)],
) -> Result<AudioSource, SpeechError> {
    let response = fetch(client, url, headers)?;
    let mime = response_mime(&response);
    let body = response.body;
    if !looks_like_playlist(&body) {
        return Ok(AudioSource::Direct { bytes: body, mime });
    }
    let base = Url::parse(url).map_err(|_| SpeechError::BadUrl)?;
    let playlist = hls::parse(&text(&body), &base)?;
    let media = match playlist {
        Playlist::Media(media) => media,
        Playlist::Master(_) => {
            let media_url = playlist
                .best_audio()
                .ok_or(SpeechError::NoAudio)?
                .to_owned();
            let response = fetch(client, &media_url, headers)?;
            let base = Url::parse(&media_url).map_err(|_| SpeechError::BadUrl)?;
            match hls::parse(&text(&response.body), &base)? {
                Playlist::Media(media) => media,
                // 两级主列表（主 → 主）不在站点实践里出现，按不可解析处理。
                Playlist::Master(_) => {
                    return Err(SpeechError::Playlist(hls::PlaylistError::NotPlaylist));
                }
            }
        }
    };
    Ok(AudioSource::Segments {
        init: media.init,
        segments: media.segments,
    })
}

/// 把播放地址解成语音段：解析 → 取数 → 解码 → 16 kHz 单声道 → 分窗。
///
/// # Errors
/// 同 [`resolve`]，外加解码失败。
pub fn speech_windows(
    client: &HttpClient,
    url: &str,
    headers: &[(String, String)],
) -> Result<Vec<SpeechWindow>, SpeechError> {
    match resolve(client, url, headers)? {
        AudioSource::Direct { bytes, mime } => {
            let pcm = decode_media(bytes, mime.as_deref())?;
            Ok(windows_of(&pcm))
        }
        AudioSource::Segments { init, segments } => {
            segmented_windows(client, init, &segments, headers)
        }
    }
}

/// HLS 分段流式分窗：逐段取数、解码、喂给同一个分窗器。
///
/// 内存上界是「初始化段 + 单个分段」，与整段时长无关；分窗器状态跨段保留，
/// 因此段边界不会切出额外的静音间隙。
fn segmented_windows(
    client: &HttpClient,
    init: Option<String>,
    segments: &[hls::Segment],
    headers: &[(String, String)],
) -> Result<Vec<SpeechWindow>, SpeechError> {
    let (windows, _duration) = segmented_windows_with_duration(client, init, segments, headers)?;
    Ok(windows)
}

/// 与 [`segmented_windows`] 相同，另返回累计时长（毫秒），供静音间隙判断尾部。
fn segmented_windows_with_duration(
    client: &HttpClient,
    init: Option<String>,
    segments: &[hls::Segment],
    headers: &[(String, String)],
) -> Result<(Vec<SpeechWindow>, u64), SpeechError> {
    let init_body = match init {
        Some(url) => Some(fetch(client, &url, headers)?.body),
        None => None,
    };
    let mut windows = Windows::new(EnergyVad::default());
    let mut speech_windows = Vec::new();
    let mut duration_ms = 0u64;
    for segment in segments {
        let body = fetch(client, &segment.url, headers)?.body;
        if body.len() > MAX_SOURCE_BYTES {
            return Err(SpeechError::TooLarge);
        }
        // fMP4 分段缺初始化段就解不出来；ADTS/TS 分段自带完整帧，忽略 init。
        let blob = match &init_body {
            Some(init) => [init.as_slice(), body.as_slice()].concat(),
            None => body,
        };
        let pcm = decode_media(blob, Some("audio/mp4"))?;
        duration_ms = duration_ms.saturating_add(pcm.duration_ms());
        let mut events = windows.push(&to_speech_pcm(&pcm));
        drain_speech(&mut events, &mut speech_windows);
    }
    let mut tail = windows.finish();
    drain_speech(&mut tail, &mut speech_windows);
    Ok((speech_windows, duration_ms))
}

/// 只留下语音段：静音事件用来判断间隔，调用方拿不到静音段。
fn drain_speech(events: &mut Vec<Event>, out: &mut Vec<SpeechWindow>) {
    for event in events.drain(..) {
        if let Event::Speech(window) = event {
            out.push(window);
        }
    }
}

/// 把解码结果折成提供方要求的采样率与单声道 `i16`，再按该提供方的帧长切帧。
///
/// 末帧可能不足一帧，按实际长度送出：协议不要求整数帧。
#[must_use]
pub fn realtime_frames(pcm: &Pcm, config: &pholix_audio::realtime::Config) -> Vec<Vec<i16>> {
    let rate = config.sample_rate();
    let samples = pholix_decode::speech::to_pcm16(pcm, rate);
    let frame = usize::try_from(rate).unwrap_or_default()
        * usize::try_from(config.frame_duration_ms()).unwrap_or_default()
        / 1000;
    if frame == 0 {
        return Vec::new();
    }
    samples.chunks(frame).map(<[i16]>::to_vec).collect()
}

/// 一次实时翻译的产物：字幕行（时间相对播放起点）。
/// Gemini 会话恢复状态：最近一次恢复句柄、是否在等待重连、当前会话是否已就绪。
#[cfg(not(target_arch = "wasm32"))]
#[derive(Debug, Default)]
struct ResumeState {
    /// 最近一次 `sessionResumptionUpdate` 给出的句柄；空串表示当前不可恢复。
    handle: String,
    /// 收到 `goAway` 后还没重连，等下一个恢复句柄就立即续接。
    leaving: bool,
    /// 当前会话已经收到过 `Ready`（同一会话的后续分段不再等）。
    ready: bool,
}

#[cfg(not(target_arch = "wasm32"))]
use pholix_audio::caption::Captions;
#[cfg(not(target_arch = "wasm32"))]
use pholix_audio::realtime::{
    Config as RealtimeConfig, Event as RealtimeEvent, RealtimeError, Session as RealtimeSession,
};

#[cfg(not(target_arch = "wasm32"))]
pub fn translate(
    client: &HttpClient,
    url: &str,
    headers: &[(String, String)],
    config: &pholix_audio::realtime::Config,
) -> Result<Vec<pholix_audio::caption::Caption>, SpeechError> {
    let mut session = pholix_audio::realtime::Session::open(config)?;
    let mut captions = pholix_audio::caption::Captions::default();
    let mut elapsed_ms: u64 = 0;
    let mut resume = ResumeState::default();
    match resolve(client, url, headers)? {
        AudioSource::Direct { bytes, mime } => {
            let pcm = decode_media(bytes, mime.as_deref())?;
            stream_pcm(
                &mut session,
                config,
                &pcm,
                &mut captions,
                &mut elapsed_ms,
                &mut resume,
            )?;
        }
        AudioSource::Segments { init, segments } => {
            let init_body = match init {
                Some(url) => Some(fetch(client, &url, headers)?.body),
                None => None,
            };
            for segment in segments {
                let body = fetch(client, &segment.url, headers)?.body;
                let blob = match &init_body {
                    Some(init) => [init.as_slice(), body.as_slice()].concat(),
                    None => body,
                };
                let duration = u64::try_from(blob.len()).unwrap_or(u64::MAX);
                let _ = duration;
                let pcm = decode_media(blob, Some("audio/mp4"))?;
                stream_pcm(
                    &mut session,
                    config,
                    &pcm,
                    &mut captions,
                    &mut elapsed_ms,
                    &mut resume,
                )?;
            }
        }
    }
    finish_session(
        &mut session,
        config,
        &mut captions,
        &mut elapsed_ms,
        &mut resume,
    )?;
    drain_until_closed(
        &mut session,
        config.acknowledges_finish(),
        &mut captions,
        &mut elapsed_ms,
    )?;
    session.close();
    Ok(captions.take())
}

/// 告知服务端音频结束；Gemini 连接在发完前断开时用恢复句柄重连后再发一次。
#[cfg(not(target_arch = "wasm32"))]
fn finish_session(
    session: &mut RealtimeSession,
    config: &RealtimeConfig,
    captions: &mut Captions,
    elapsed_ms: &mut u64,
    resume: &mut ResumeState,
) -> Result<(), SpeechError> {
    match session.finish() {
        Ok(()) => Ok(()),
        Err(_) if config.provider.supports_resumption() => {
            reconnect_session(session, resume, captions, elapsed_ms)?;
            Ok(session.finish()?)
        }
        Err(error) => Err(SpeechError::Realtime(error)),
    }
}

/// 送一段 PCM：按提供方的采样率与帧长分帧发送（首个分段先等会话就绪）。
///
/// Gemini 在 `goAway` 或连接断开时用最近恢复句柄重连并继续发剩余帧；没有句柄时开新会话
/// 从当前帧继续。其它提供方连接失败直接报错。
#[cfg(not(target_arch = "wasm32"))]
fn stream_pcm(
    session: &mut RealtimeSession,
    config: &RealtimeConfig,
    pcm: &Pcm,
    captions: &mut Captions,
    elapsed_ms: &mut u64,
    resume: &mut ResumeState,
) -> Result<(), SpeechError> {
    if !resume.ready {
        wait_ready(session, captions, elapsed_ms, resume)?;
    }
    let frames = realtime_frames(pcm, config);
    let mut index = 0_usize;
    while index < frames.len() {
        if let Err(error) = session.send_audio(&frames[index]) {
            if !recover(session, config, resume, captions, elapsed_ms)? {
                return Err(SpeechError::Realtime(error));
            }
            continue;
        }
        index += 1;
        // 边送边收：读超时视为「暂无事件」，避免只发不收把接收缓冲顶满。
        loop {
            match session.next_event(Duration::from_millis(20)) {
                Ok(Some(event)) => {
                    if advance(session, resume, captions, elapsed_ms, event)? {
                        break;
                    }
                }
                Ok(None) => {}
                Err(RealtimeError::Transport(pholix_net::ws::WsError::Timeout)) => break,
                Err(error) => {
                    if !recover(session, config, resume, captions, elapsed_ms)? {
                        return Err(SpeechError::Realtime(error));
                    }
                    break;
                }
            }
        }
    }
    Ok(())
}

/// 连接中断后按提供方恢复：支持会话恢复的（Gemini）重连并返回 `true`，否则返回 `false` 由调用方报错。
#[cfg(not(target_arch = "wasm32"))]
fn recover(
    session: &mut RealtimeSession,
    config: &RealtimeConfig,
    resume: &mut ResumeState,
    captions: &mut Captions,
    elapsed_ms: &mut u64,
) -> Result<bool, SpeechError> {
    if !config.provider.supports_resumption() {
        return Ok(false);
    }
    reconnect_session(session, resume, captions, elapsed_ms)?;
    Ok(true)
}

/// 处理一条服务端事件；返回 `true` 表示已经重连、应回到外层继续发帧。
#[cfg(not(target_arch = "wasm32"))]
fn advance(
    session: &mut RealtimeSession,
    resume: &mut ResumeState,
    captions: &mut Captions,
    elapsed_ms: &mut u64,
    event: RealtimeEvent,
) -> Result<bool, SpeechError> {
    match event {
        RealtimeEvent::Resumption { handle } => {
            resume.handle = handle;
            if resume.leaving && !resume.handle.is_empty() {
                reconnect_session(session, resume, captions, elapsed_ms)?;
                return Ok(true);
            }
        }
        RealtimeEvent::GoAway { .. } => {
            resume.leaving = true;
            if !resume.handle.is_empty() {
                reconnect_session(session, resume, captions, elapsed_ms)?;
                return Ok(true);
            }
        }
        other => absorb(other, captions, elapsed_ms)?,
    }
    Ok(false)
}

/// 用最近恢复句柄重连（句柄为空则开新会话）并重新等就绪。
#[cfg(not(target_arch = "wasm32"))]
fn reconnect_session(
    session: &mut RealtimeSession,
    resume: &mut ResumeState,
    captions: &mut Captions,
    elapsed_ms: &mut u64,
) -> Result<(), SpeechError> {
    let handle = std::mem::take(&mut resume.handle);
    resume.leaving = false;
    resume.ready = false;
    session.reconnect(&handle)?;
    wait_ready(session, captions, elapsed_ms, resume)
}

/// 收尾阶段读到 `Finished` 或超时为止；不回显结束事件的提供方（Gemini）等一次静默即收尾。
#[cfg(not(target_arch = "wasm32"))]
fn drain_until_closed(
    session: &mut pholix_audio::realtime::Session,
    wait_for_finish: bool,
    captions: &mut pholix_audio::caption::Captions,
    elapsed_ms: &mut u64,
) -> Result<(), SpeechError> {
    loop {
        match session.next_event(Duration::from_millis(500)) {
            Ok(Some(event)) => {
                let finished = matches!(event, pholix_audio::realtime::Event::Finished);
                absorb(event, captions, elapsed_ms)?;
                if finished {
                    return Ok(());
                }
            }
            Ok(None) => {}
            Err(pholix_audio::realtime::RealtimeError::Transport(
                pholix_net::ws::WsError::Closed,
            )) => return Ok(()),
            // 收尾阶段允许慢回投：单次超时只说明还没等到，继续读；
            // 不需要结束回执的提供方在第一次静默后收尾。
            Err(pholix_audio::realtime::RealtimeError::Transport(
                pholix_net::ws::WsError::Timeout,
            )) => {
                if !wait_for_finish {
                    return Ok(());
                }
            }
            Err(error) => return Err(SpeechError::Realtime(error)),
        }
    }
}

/// 等 `Ready`：期间可能先到错误事件，直接失败；恢复句柄与 `goAway` 先记下。
#[cfg(not(target_arch = "wasm32"))]
fn wait_ready(
    session: &mut RealtimeSession,
    captions: &mut Captions,
    elapsed_ms: &mut u64,
    resume: &mut ResumeState,
) -> Result<(), SpeechError> {
    loop {
        match session.next_event(Duration::from_secs(5))? {
            Some(RealtimeEvent::Ready) => {
                resume.ready = true;
                return Ok(());
            }
            Some(RealtimeEvent::Resumption { handle }) => resume.handle = handle,
            Some(RealtimeEvent::GoAway { .. }) => resume.leaving = true,
            // 会话更新前的其它事件（含增量）先并进字幕，不当作失败。
            Some(event) => absorb(event, captions, elapsed_ms)?,
            None => {}
        }
    }
}

/// 把一条服务端事件并进字幕累积器。
#[cfg(not(target_arch = "wasm32"))]
fn absorb(
    event: pholix_audio::realtime::Event,
    captions: &mut pholix_audio::caption::Captions,
    elapsed_ms: &mut u64,
) -> Result<(), SpeechError> {
    use pholix_audio::realtime::Event;
    match event {
        Event::Delta {
            text,
            elapsed_ms: at,
        } => {
            let start = at
                .and_then(|ms| u64::try_from(ms).ok())
                .unwrap_or(*elapsed_ms);
            captions.push(start, start.max(*elapsed_ms), text);
        }
        Event::Final {
            text,
            source_end_ms,
        } => {
            let end = source_end_ms
                .and_then(|ms| u64::try_from(ms).ok())
                .unwrap_or(*elapsed_ms);
            let start = (*elapsed_ms).min(end);
            captions.push(start, end.max(start), text);
        }
        Event::Caption(caption) if caption.complete => {
            let start = u64::try_from(caption.start_ms).unwrap_or(*elapsed_ms);
            let end = u64::try_from(caption.end_ms).unwrap_or(start);
            captions.push(start, end.max(start), caption.text);
        }
        Event::NewSegment
        | Event::Caption(_)
        | Event::Ready
        | Event::Finished
        | Event::Limit
        | Event::Access
        | Event::GoAway { .. }
        | Event::Resumption { .. } => {}
        Event::Failed(message) => return Err(SpeechError::Translate(message)),
    }
    Ok(())
}

/// 音轨里的静音间隙（秒，起止）：两段语音之间、以及首尾空白，至少 `min_ms` 毫秒。
///
/// 「跳过静音」：播放时命中这些间隙就跳到末尾。整段直接下载有
/// [`MAX_SOURCE_BYTES`] 上界，超限或解码失败返回错误，由调用方静默降级。
pub fn silence_gaps(
    client: &HttpClient,
    url: &str,
    headers: &[(String, String)],
    min_ms: u64,
) -> Result<Vec<(f64, f64)>, SpeechError> {
    match resolve(client, url, headers)? {
        AudioSource::Direct { bytes, mime } => {
            let pcm = decode_media(bytes, mime.as_deref())?;
            let total = pcm.duration_ms();
            Ok(gaps_from_windows(&windows_of(&pcm), total, min_ms))
        }
        AudioSource::Segments { init, segments } => {
            let (windows, total) =
                segmented_windows_with_duration(client, init, &segments, headers)?;
            Ok(gaps_from_windows(&windows, total, min_ms))
        }
    }
}

/// 从语音窗与总时长算出静音间隙（秒）；首尾空白也算。
#[must_use]
pub fn gaps_from_windows(windows: &[SpeechWindow], total_ms: u64, min_ms: u64) -> Vec<(f64, f64)> {
    let mut gaps = Vec::new();
    let mut cursor = 0u64;
    for window in windows {
        if window.start_ms > cursor && window.start_ms - cursor >= min_ms {
            gaps.push((cursor as f64 / 1000.0, window.start_ms as f64 / 1000.0));
        }
        cursor = cursor.max(window.end_ms);
    }
    if total_ms > cursor && total_ms - cursor >= min_ms {
        gaps.push((cursor as f64 / 1000.0, total_ms as f64 / 1000.0));
    }
    gaps
}

/// 语音分窗；静音间隙不返回（调用方用字幕行的间隔自行判断）。
#[must_use]
pub fn windows_of(pcm: &Pcm) -> Vec<SpeechWindow> {
    let speech = to_speech_pcm(pcm);
    let mut windows = Windows::new(EnergyVad::default());
    let mut events = windows.push(&speech);
    events.append(&mut windows.finish());
    events
        .into_iter()
        .filter_map(|event| match event {
            // 只保留语音段：字幕行之间靠 `Event::Silence` 判断，但调用方拿不到
            // 静音段就不需要它，这里丢弃以免产生无用的空窗。
            Event::Speech(window) => Some(window),
            Event::Silence { .. } => None,
        })
        .collect()
}

fn fetch(
    client: &HttpClient,
    url: &str,
    headers: &[(String, String)],
) -> Result<HttpResponse, SpeechError> {
    let mut request = Request::new(url);
    for (name, value) in headers {
        request.options.headers.insert(name.clone(), value.clone());
    }
    let response = client.execute(&request)?;
    if !response.is_success() {
        return Err(SpeechError::Status(response.status));
    }
    if response.body.len() > MAX_SOURCE_BYTES {
        return Err(SpeechError::TooLarge);
    }
    Ok(response)
}

/// 媒体类型取自响应；symphonia 只把它当读取器提示。
fn response_mime(response: &HttpResponse) -> Option<String> {
    response
        .header("content-type")
        .map(|value| value.split(';').next().unwrap_or(value).trim().to_owned())
}

/// 正文按 UTF-8 读出（播放列表是纯文本）。
fn text(bytes: &[u8]) -> String {
    String::from_utf8_lossy(bytes).into_owned()
}

/// 正文是否以 `#EXTM3U` 开头（HLS 的唯一判据，不看扩展名：站点常用 `?fmt=m3u8` 等）。
///
/// 直接按字节比较：媒体正文可达数十兆，为判类型复制成 `String` 不值得。
fn looks_like_playlist(bytes: &[u8]) -> bool {
    const MAGIC: &[u8] = b"#EXTM3U";
    let start = bytes
        .iter()
        .position(|byte| !byte.is_ascii_whitespace())
        .unwrap_or(bytes.len());
    bytes[start..].starts_with(MAGIC)
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, reason = "测试断言用 unwrap 失败即失败")]

    use super::*;
    use pholix_net::http::ClientConfig;
    use std::io::{Read, Write};
    use std::net::{SocketAddr, TcpListener};
    use std::sync::{Arc, Mutex};
    use std::thread;

    /// 回环 HTTP 站点：按路径回固定响应，并记录收到的路径。
    struct Site {
        addr: SocketAddr,
        paths: Arc<Mutex<Vec<String>>>,
        heads: Arc<Mutex<Vec<String>>>,
    }

    impl Site {
        fn start(routes: Vec<(&'static str, &'static str, Vec<u8>)>) -> Self {
            let listener = TcpListener::bind(("127.0.0.1", 0)).unwrap();
            let addr = listener.local_addr().unwrap();
            let paths = Arc::new(Mutex::new(Vec::new()));
            let recorded = Arc::clone(&paths);
            let heads = Arc::new(Mutex::new(Vec::new()));
            let recorded_heads = Arc::clone(&heads);
            thread::spawn(move || {
                for stream in listener.incoming() {
                    let Ok(mut stream) = stream else { continue };
                    let mut buffer = Vec::new();
                    let mut chunk = [0_u8; 1024];
                    // 读到请求行结束即可：测试只发 GET，无正文。
                    while !buffer.ends_with(b"\r\n\r\n") {
                        match stream.read(&mut chunk) {
                            Ok(0) | Err(_) => break,
                            Ok(count) => buffer.extend_from_slice(&chunk[..count]),
                        }
                    }
                    let line = String::from_utf8_lossy(&buffer).to_string();
                    let path = line.split_whitespace().nth(1).unwrap_or("/").to_owned();
                    recorded.lock().unwrap().push(path.clone());
                    recorded_heads.lock().unwrap().push(line.clone());
                    let (mime, body) = routes
                        .iter()
                        .find(|(route, _, _)| *route == path)
                        .map_or(("text/plain", b"not found".to_vec()), |(_, mime, body)| {
                            (*mime, body.clone())
                        });
                    let status = if routes.iter().any(|(route, _, _)| *route == path) {
                        "200 OK"
                    } else {
                        "404 Not Found"
                    };
                    let response = format!(
                        "HTTP/1.1 {status}\r\nContent-Type: {mime}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                        body.len()
                    );
                    let _ = stream.write_all(response.as_bytes());
                    let _ = stream.write_all(&body);
                }
            });
            Self { addr, paths, heads }
        }

        fn url(&self, path: &str) -> String {
            format!("http://{}{path}", self.addr)
        }

        fn requests(&self) -> Vec<String> {
            self.paths.lock().unwrap().clone()
        }

        fn head_of(&self, path: &str) -> String {
            self.heads
                .lock()
                .unwrap()
                .iter()
                .find(|head| head.contains(&format!("GET {path} ")))
                .cloned()
                .unwrap_or_default()
        }
    }

    fn client() -> HttpClient {
        HttpClient::new(&ClientConfig::default()).unwrap()
    }

    fn fixture(name: &str) -> Vec<u8> {
        let path = format!("{}/assets/media/{name}", env!("CARGO_MANIFEST_DIR"));
        std::fs::read(path).unwrap()
    }

    #[test]
    fn realtime_frames_are_24khz_hundred_millisecond_chunks() {
        use pholix_decode::{Pcm, SPEECH_RATE};
        let pcm = Pcm {
            samples: vec![0.5; SPEECH_RATE as usize],
            sample_rate: SPEECH_RATE,
            channels: 1,
        };
        let frames = realtime_frames(&pcm, &pholix_audio::realtime::Config::openai("k", "zh"));
        // 1 秒 16 kHz → 24 kHz 后 24000 样本 → 100 ms 一帧正好 10 帧。
        assert_eq!(frames.len(), 10);
        let total: usize = frames.iter().map(Vec::len).sum();
        assert_eq!(total, pholix_audio::realtime::REALTIME_RATE as usize);
        assert!(frames.iter().all(|frame| frame.len() <= 2_400));
    }

    #[test]
    fn hls_segments_are_streamed_one_at_a_time() {
        let media = "\
#EXTM3U
#EXTINF:4.0,
seg-1.m4s
#EXTINF:2.0,
seg-2.m4s
";
        let site = Site::start(vec![
            (
                "/list.m3u8",
                "application/vnd.apple.mpegurl",
                media.as_bytes().to_vec(),
            ),
            ("/seg-1.m4s", "audio/mp4", fixture("silence.m4a")),
            ("/seg-2.m4s", "audio/mp4", fixture("silence.m4a")),
        ]);
        let windows = speech_windows(&client(), &site.url("/list.m3u8"), &[]).unwrap();
        // 两段静音：分窗器逐段喂入，不该产出语音段，也不该重复请求。
        assert!(windows.is_empty());
        assert_eq!(
            site.requests(),
            vec!["/list.m3u8", "/seg-1.m4s", "/seg-2.m4s"],
            "分段应逐个取，不预取整段拼接"
        );
    }

    #[test]
    fn direct_audio_url_is_decoded_and_windowed() {
        let site = Site::start(vec![("/clip.m4a", "audio/mp4", fixture("silence.m4a"))]);
        let windows = speech_windows(&client(), &site.url("/clip.m4a"), &[]).unwrap();
        // 静音码流不该产出语音段；能走到这里说明取数、解码、折算、分窗都通了。
        assert!(windows.is_empty(), "静音不应产生语音段");
        assert_eq!(site.requests(), vec!["/clip.m4a"]);
    }

    #[test]
    fn hls_master_resolves_the_default_audio_playlist_into_segments() {
        let master = "\
#EXTM3U
#EXT-X-MEDIA:TYPE=AUDIO,GROUP-ID=\"aud\",NAME=\"国语\",DEFAULT=YES,URI=\"audio/index.m3u8\"
#EXT-X-STREAM-INF:BANDWIDTH=900000,AUDIO=\"aud\"
video/low.m3u8
";
        let media = "\
#EXTM3U
#EXT-X-MAP:URI=\"init.mp4\"
#EXTINF:4.0,
seg-1.m4s
#EXTINF:2.0,
seg-2.m4s
";
        let site = Site::start(vec![
            (
                "/master.m3u8",
                "application/vnd.apple.mpegurl",
                master.as_bytes().to_vec(),
            ),
            (
                "/audio/index.m3u8",
                "application/vnd.apple.mpegurl",
                media.as_bytes().to_vec(),
            ),
        ]);
        let source = resolve(&client(), &site.url("/master.m3u8"), &[]).unwrap();
        let AudioSource::Segments { init, segments } = source else {
            panic!("主列表应展开成分段");
        };
        assert_eq!(
            init.as_deref(),
            Some(site.url("/audio/init.mp4").as_str()),
            "初始化段要按媒体列表的相对地址解析"
        );
        assert_eq!(
            segments
                .iter()
                .map(|segment| (segment.url.as_str(), segment.duration_ms))
                .collect::<Vec<_>>(),
            vec![
                (site.url("/audio/seg-1.m4s").as_str(), Some(4000)),
                (site.url("/audio/seg-2.m4s").as_str(), Some(2000)),
            ]
        );
        assert_eq!(
            site.requests(),
            vec!["/master.m3u8", "/audio/index.m3u8"],
            "解析阶段只取播放列表，不预取分段"
        );
    }

    #[test]
    fn media_playlist_url_is_used_directly() {
        let media = "#EXTM3U\n#EXTINF:4.0,\nseg-1.m4s\n";
        let site = Site::start(vec![(
            "/list.m3u8",
            "application/vnd.apple.mpegurl",
            media.as_bytes().to_vec(),
        )]);
        let source = resolve(&client(), &site.url("/list.m3u8"), &[]).unwrap();
        let AudioSource::Segments { init, segments } = source else {
            panic!("媒体列表应展开成分段");
        };
        assert_eq!(init, None);
        assert_eq!(
            segments,
            vec![hls::Segment {
                url: site.url("/seg-1.m4s"),
                duration_ms: Some(4000),
            }]
        );
        assert_eq!(
            site.requests(),
            vec!["/list.m3u8"],
            "媒体列表不该被再取一遍"
        );
    }

    #[test]
    fn http_failure_and_empty_master_surface_distinct_errors() {
        let empty_master = "#EXTM3U\n#EXT-X-STREAM-INF:BANDWIDTH=1\nonly.m3u8\n";
        let site = Site::start(vec![(
            "/empty.m3u8",
            "application/vnd.apple.mpegurl",
            empty_master.as_bytes().to_vec(),
        )]);
        let missing = speech_windows(&client(), &site.url("/missing.m4a"), &[]).unwrap_err();
        assert!(matches!(missing, SpeechError::Status(404)), "{missing}");
        // 只有变体、没有音轨与 `EXT-X-MEDIA` 的主列表：`best_audio` 退到带宽最高的变体，
        // 变体指向的播放列表不存在 → 404，而不是「无音轨」。
        let no_media = resolve(&client(), &site.url("/empty.m3u8"), &[]).unwrap_err();
        assert!(matches!(no_media, SpeechError::Status(404)), "{no_media}");
    }

    #[test]
    fn unsupported_playlists_are_reported_as_playlist_errors() {
        let encrypted = "\
#EXTM3U
#EXT-X-KEY:METHOD=AES-128,URI=\"key.bin\"
#EXTINF:4.0,
seg.m4s
";
        let site = Site::start(vec![(
            "/enc.m3u8",
            "application/vnd.apple.mpegurl",
            encrypted.as_bytes().to_vec(),
        )]);
        let error = resolve(&client(), &site.url("/enc.m3u8"), &[]).unwrap_err();
        assert!(
            matches!(
                error,
                SpeechError::Playlist(hls::PlaylistError::Unsupported)
            ),
            "{error}"
        );
    }

    /// 回环 WebSocket 服务端：按报文类型回复协议事件（`session.update` → Ready，
    /// `append` → delta，`session.close` → closed 后断开）。
    fn realtime_server() -> (String, thread::JoinHandle<()>) {
        use pholix_net::ws::tungstenite::{Message, accept};
        let listener = TcpListener::bind(("127.0.0.1", 0)).unwrap();
        let addr = listener.local_addr().unwrap();
        let handle = thread::spawn(move || {
            let Ok((stream, _)) = listener.accept() else {
                return;
            };
            let Ok(mut socket) = accept(stream) else {
                return;
            };
            while let Ok(Message::Text(text)) = socket.read() {
                let reply = if text.contains("session.update") {
                    r#"{"type":"session.updated"}"#
                } else if text.contains("session.close") {
                    r#"{"type":"session.closed"}"#
                } else {
                    r#"{"type":"session.output_transcript.delta","delta":"译文","elapsed_ms":300}"#
                };
                if socket.send(Message::Text(reply.to_owned())).is_err() {
                    return;
                }
                if text.contains("session.close") {
                    let _ = socket.close(None);
                    return;
                }
            }
        });
        (format!("ws://{addr}/realtime"), handle)
    }

    #[cfg(not(target_arch = "wasm32"))]
    #[test]
    fn translate_streams_the_whole_clip_and_returns_captions() {
        let site = Site::start(vec![("/clip.m4a", "audio/mp4", fixture("silence.m4a"))]);
        let (endpoint, server) = realtime_server();
        let config = pholix_audio::realtime::Config {
            endpoint,
            ..pholix_audio::realtime::Config::openai("sk-test", "zh-CN")
        };
        let captions = translate(&client(), &site.url("/clip.m4a"), &[], &config).unwrap();
        assert_eq!(site.requests(), vec!["/clip.m4a"], "整轨只取一次");
        assert!(!captions.is_empty(), "静音轨也该产出增量字幕行");
        assert!(
            captions.iter().all(|caption| caption.text.contains("译文")),
            "字幕文本取自服务端增量；相邻增量按合并规则接续"
        );
        server.join().unwrap();
    }

    /// 回环 Gemini 服务端：第一连接就绪后收到首帧音频即发恢复句柄（可选再发 `goAway`）并断开；
    /// 第二连接记录 setup，回就绪后对每帧音频回一条「恢复」增量、对 `audioStreamEnd` 回「收尾」。
    fn gemini_resume_server(
        go_away: bool,
    ) -> (
        String,
        Arc<Mutex<Vec<serde_json::Value>>>,
        thread::JoinHandle<()>,
    ) {
        use pholix_net::ws::tungstenite::{Message, accept};
        let listener = TcpListener::bind(("127.0.0.1", 0)).unwrap();
        let addr = listener.local_addr().unwrap();
        let setups = Arc::new(Mutex::new(Vec::new()));
        let recorded = Arc::clone(&setups);
        let handle = thread::spawn(move || {
            let (stream, _) = listener.accept().unwrap();
            let mut first = accept(stream).unwrap();
            if let Ok(Message::Text(text)) = first.read() {
                recorded
                    .lock()
                    .unwrap()
                    .push(serde_json::from_str(&text).unwrap());
            }
            first
                .send(Message::Text(r#"{"setupComplete":{}}"#.to_owned()))
                .unwrap();
            if let Ok(Message::Text(_audio)) = first.read() {
                first
                    .send(Message::Text(
                        r#"{"sessionResumptionUpdate":{"resumable":true,"newHandle":"h-1"}}"#
                            .to_owned(),
                    ))
                    .unwrap();
                if go_away {
                    first
                        .send(Message::Text(
                            r#"{"goAway":{"timeLeft":"0.1s"}}"#.to_owned(),
                        ))
                        .unwrap();
                }
            }
            let _ = first.close(None);
            drop(first);

            let (stream, _) = listener.accept().unwrap();
            let mut second = accept(stream).unwrap();
            if let Ok(Message::Text(text)) = second.read() {
                recorded
                    .lock()
                    .unwrap()
                    .push(serde_json::from_str(&text).unwrap());
            }
            second
                .send(Message::Text(r#"{"setupComplete":{}}"#.to_owned()))
                .unwrap();
            while let Ok(message) = second.read() {
                let Message::Text(text) = message else { break };
                let reply = if text.contains("audioStreamEnd") {
                    r#"{"serverContent":{"outputTranscription":{"text":"收尾"}}}"#
                } else if text.contains("realtimeInput") {
                    r#"{"serverContent":{"outputTranscription":{"text":"恢复"}}}"#
                } else {
                    continue;
                };
                second.send(Message::Text(reply.to_owned())).unwrap();
            }
        });
        (format!("ws://{addr}/realtime"), setups, handle)
    }

    #[cfg(not(target_arch = "wasm32"))]
    #[test]
    fn translate_resumes_gemini_session_after_go_away() {
        let site = Site::start(vec![("/clip.m4a", "audio/mp4", fixture("silence.m4a"))]);
        let (endpoint, setups, server) = gemini_resume_server(true);
        let config = pholix_audio::realtime::Config {
            endpoint,
            ..pholix_audio::realtime::Config::gemini("g-test", "zh-CN")
        };
        let captions = translate(&client(), &site.url("/clip.m4a"), &[], &config).unwrap();
        server.join().unwrap();
        let setups = setups.lock().unwrap();
        assert_eq!(setups.len(), 2, "goAway 后重连一次");
        assert_eq!(
            setups[0]["setup"]["sessionResumption"],
            serde_json::json!({})
        );
        assert_eq!(
            setups[1]["setup"]["sessionResumption"]["handle"], "h-1",
            "重连的 setup 带上恢复句柄"
        );
        assert!(
            captions.iter().any(|caption| caption.text.contains("恢复")),
            "重连后的增量并入字幕"
        );
        assert!(
            captions.iter().any(|caption| caption.text.contains("收尾")),
            "重连后照常收尾"
        );
    }

    #[cfg(not(target_arch = "wasm32"))]
    #[test]
    fn translate_reconnects_gemini_session_after_disconnect() {
        let site = Site::start(vec![("/clip.m4a", "audio/mp4", fixture("silence.m4a"))]);
        let (endpoint, setups, server) = gemini_resume_server(false);
        let config = pholix_audio::realtime::Config {
            endpoint,
            ..pholix_audio::realtime::Config::gemini("g-test", "zh-CN")
        };
        let captions = translate(&client(), &site.url("/clip.m4a"), &[], &config).unwrap();
        server.join().unwrap();
        let setups = setups.lock().unwrap();
        assert_eq!(setups.len(), 2, "连接中断后用恢复句柄重连一次");
        assert_eq!(
            setups[1]["setup"]["sessionResumption"]["handle"], "h-1",
            "断线重连的 setup 带上恢复句柄"
        );
        assert!(
            captions.iter().any(|caption| caption.text.contains("恢复")),
            "重连后的增量并入字幕"
        );
    }

    #[cfg(not(target_arch = "wasm32"))]
    #[test]
    fn translate_streams_hls_segments_on_one_session() {
        let media = "\
#EXTM3U
#EXTINF:1.0,
seg-1.m4s
#EXTINF:1.0,
seg-2.m4s
";
        let site = Site::start(vec![
            (
                "/list.m3u8",
                "application/vnd.apple.mpegurl",
                media.as_bytes().to_vec(),
            ),
            ("/seg-1.m4s", "audio/mp4", fixture("silence.m4a")),
            ("/seg-2.m4s", "audio/mp4", fixture("silence.m4a")),
        ]);
        let (endpoint, server) = realtime_server();
        let config = pholix_audio::realtime::Config {
            endpoint,
            ..pholix_audio::realtime::Config::openai("sk-test", "zh-CN")
        };
        let captions = translate(&client(), &site.url("/list.m3u8"), &[], &config).unwrap();
        server.join().unwrap();
        assert_eq!(
            site.requests(),
            vec!["/list.m3u8", "/seg-1.m4s", "/seg-2.m4s"],
            "分段逐个取，不重复"
        );
        assert!(!captions.is_empty(), "两段音频在同一会话里翻译");
    }

    #[test]
    fn headers_reach_the_catalog_request() {
        let site = Site::start(vec![("/clip.m4a", "audio/mp4", fixture("silence.m4a"))]);
        let headers = [("Referer".to_owned(), "https://example.com/".to_owned())];
        speech_windows(&client(), &site.url("/clip.m4a"), &headers).unwrap();
        assert_eq!(site.requests(), vec!["/clip.m4a"]);
        let head = site.head_of("/clip.m4a");
        assert!(
            head.to_lowercase()
                .contains("referer: https://example.com/"),
            "请求头应随请求发出：{head}"
        );
    }
}

#[cfg(test)]
mod silence_gap_tests {
    use super::gaps_from_windows;
    use pholix_audio::windows::SpeechWindow;

    fn window(start_ms: u64, end_ms: u64) -> SpeechWindow {
        SpeechWindow {
            start_ms,
            end_ms,
            pcm: Vec::new(),
        }
    }

    #[test]
    fn gaps_cover_leading_inner_and_trailing_silence() {
        let windows = [window(800, 2_000), window(2_900, 4_000)];
        let gaps = gaps_from_windows(&windows, 5_000, 600);
        assert_eq!(gaps, vec![(0.0, 0.8), (2.0, 2.9), (4.0, 5.0)]);
        let long_only = gaps_from_windows(&windows, 5_000, 1_000);
        assert_eq!(long_only, vec![(4.0, 5.0)]);
    }
}

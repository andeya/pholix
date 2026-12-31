//! 自解码 PCM 播放会话：后台线程取流解码、送进系统输出，并与平台播放器保持同步。
//!
//! 平台 `rune::Player` 继续负责画面与时间轴（由调用方静音）；本模块负责声音：
//! 从播放地址取流（直连媒体或 HLS 分段），增量解码成交错 `f32` PCM，经
//! [`PcmPlayer`] 的均衡器链出声。播放/暂停/进度由 [`PcmControl`] 每帧写入；
//! 听到的位置与目标相差超过阈值时，解码器跳转重对齐。

use std::collections::{BTreeMap, VecDeque};
use std::io::{self, Read};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc::{self, Receiver, Sender, TryRecvError};
use std::sync::{Arc, Mutex, PoisonError};
use std::thread;
use std::time::Duration;

use pholix_decode::Pcm;
use pholix_decode::container::decode_media;
use pholix_decode::hls::{self, Playlist, Segment};
use pholix_decode::stream::{StreamDecoder, StreamSource};
use pholix_net::http::{ClientConfig, HttpClient, HttpStream, Request};
use pholix_platform::audio::PcmPlayer;
use pholix_playback::audio_effect::Bands;
use url::Url;

/// 与平台播放器进度相差超过这个值（毫秒）就重新定位解码器。
const RESYNC_MS: f64 = 500.0;
/// 音画偏差超过这个值（毫秒）才开始微重采样校正：更小的偏差听不出来，动了反而引入抖动。
const SYNC_DEADBAND_MS: f64 = 30.0;
/// 微重采样的最大比例（±1.5%，约 26 音分，持续一两秒听不出）；更大的偏差靠起播对齐解决。
const SYNC_MAX_RATIO: f64 = 0.015;
/// 偏差达到这个值（毫秒）时用满比例，介于死区与它之间线性过渡。
const SYNC_FULL_MS: f64 = 120.0;
/// PCM 接管后设备多久不渲染就判定"没声音"并回退平台音频。
pub(crate) const PCM_STALL_MS: i64 = 2000;
/// 接管后环形缓冲连续空这么久就判定"设备在转但没数据"，回退平台音频。
pub(crate) const PCM_STARVE_MS: i64 = 400;
/// 出帧稳定这么久才允许接管；太早接管会把"缓冲还没垫满"的空档放给用户听。
pub(crate) const PCM_SETTLE_MS: i64 = 500;
/// 平台播放器音量淡出/淡入时长：硬切在切换点会顿一下，用户能听出来。
pub(crate) const PCM_FADE_MS: i64 = 250;
/// 接管判定要求环形缓冲至少垫这么多毫秒数据（与解码块长 `CHUNK_MS` 对齐）。
pub(crate) const PCM_MIN_QUEUED_MS: f64 = 40.0;
/// 画面真正上屏并推进这么久之后才让 PCM 出声。
/// 视频还没出画就先放音频、等视频起播再重新对齐，用户听到的就是"先有声、然后断一下"。
pub(crate) const PCM_VIDEO_START_MS: i64 = 200;
/// 每次解码块的时长上限（毫秒）。
const CHUNK_MS: u32 = 40;
/// 解码线程没有可推数据时的休眠间隔。
const IDLE_SLEEP: Duration = Duration::from_millis(5);
/// 播放列表的取数上限。
const MAX_PLAYLIST_BYTES: usize = 2 * 1024 * 1024;
/// 单个 HLS 分段的取数上限。
const MAX_SEGMENT_BYTES: usize = 64 * 1024 * 1024;
/// 嗅探阶段单次读取的字节数。
const SNIFF_READ_BYTES: usize = 1024;

/// 主线程写入、解码线程读取的同步状态。
#[derive(Debug, Default)]
pub(crate) struct PcmControl {
    target_ms: AtomicU64,
    playing: AtomicBool,
    closed: AtomicBool,
    /// 通知解码线程"按新目标重新定位"（起播对齐、起播前的同步），在它出声之前完成。
    resync: AtomicBool,
}

impl PcmControl {
    /// 平台播放器的当前进度（毫秒）。
    pub(crate) fn set_target(&self, target_ms: u64) {
        self.target_ms.store(target_ms, Ordering::Relaxed);
    }

    /// 平台播放器是否处于播放态。
    pub(crate) fn set_playing(&self, playing: bool) {
        self.playing.store(playing, Ordering::Relaxed);
    }

    /// 请求一次重新定位（清空缓冲并 seek 到最新目标），用于起播对齐。
    pub(crate) fn request_resync(&self) {
        self.resync.store(true, Ordering::Release);
    }

    fn take_resync(&self) -> bool {
        self.resync.swap(false, Ordering::AcqRel)
    }

    /// 关闭会话：解码线程在下一个循环退出。
    pub(crate) fn close(&self) {
        self.closed.store(true, Ordering::Release);
    }

    fn is_closed(&self) -> bool {
        self.closed.load(Ordering::Acquire)
    }

    fn target_ms(&self) -> u64 {
        self.target_ms.load(Ordering::Relaxed)
    }

    fn playing(&self) -> bool {
        self.playing.load(Ordering::Relaxed)
    }
}

/// 解码线程向主线程回报的一次性事件。
pub(crate) enum PcmEvent {
    /// 已按实际采样率/声道打开输出；主线程接管音量、均衡与播放控制。
    Ready {
        player: Arc<PcmPlayer>,
        sample_rate: u32,
        channels: u16,
    },
    /// 取流/解码/打开输出失败；主线程回退到平台音频。
    Failed(String),
    /// 做了一次硬对齐（seek）：值为校正前的偏差（毫秒）。
    Adjusted(f64),
}

/// 一次自解码播放会话（主线程侧句柄）。
pub(crate) struct PcmSession {
    control: Arc<PcmControl>,
    events: Receiver<PcmEvent>,
    player: Option<Arc<PcmPlayer>>,
    sample_rate: u32,
    channels: u16,
}

impl std::fmt::Debug for PcmSession {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("PcmSession")
            .field("ready", &self.is_ready())
            .field("sample_rate", &self.sample_rate)
            .field("channels", &self.channels)
            .finish_non_exhaustive()
    }
}

impl PcmSession {
    /// 起一个后台解码会话；从 `start_ms` 开始出声。
    pub(crate) fn start(url: String, headers: BTreeMap<String, String>, start_ms: u64) -> Self {
        let control = Arc::new(PcmControl::default());
        control.set_target(start_ms);
        let (tx, rx) = mpsc::channel();
        let worker_control = Arc::clone(&control);
        let _ = thread::Builder::new()
            .name("pholix-pcm".to_owned())
            .spawn(move || {
                if let Err(message) = run_worker(&url, &headers, &worker_control, &tx)
                    && !worker_control.is_closed()
                {
                    let _ = tx.send(PcmEvent::Failed(message));
                }
            });
        Self {
            control,
            events: rx,
            player: None,
            sample_rate: 0,
            channels: 0,
        }
    }

    /// 同步控制块。
    pub(crate) fn control(&self) -> &PcmControl {
        &self.control
    }

    /// 非阻塞收取解码线程的事件。
    pub(crate) fn try_recv(&self) -> Result<PcmEvent, TryRecvError> {
        self.events.try_recv()
    }

    /// 接管就绪的输出。
    pub(crate) fn adopt(&mut self, player: Arc<PcmPlayer>, sample_rate: u32, channels: u16) {
        self.player = Some(player);
        self.sample_rate = sample_rate;
        self.channels = channels;
    }

    /// 已就绪的输出；未就绪时为 `None`。
    pub(crate) fn player(&self) -> Option<&Arc<PcmPlayer>> {
        self.player.as_ref()
    }

    /// 输出是否已就绪。
    pub(crate) fn is_ready(&self) -> bool {
        self.player.is_some()
    }

    /// 输出实际采样率（就绪前为 0）。
    pub(crate) fn sample_rate(&self) -> u32 {
        self.sample_rate
    }

    /// 输出实际声道数（就绪前为 0）。
    pub(crate) fn channels(&self) -> u16 {
        self.channels
    }

    /// 关闭会话：立即静音并通知解码线程退出。
    pub(crate) fn close(&mut self) {
        self.control.close();
        if let Some(player) = self.player.take() {
            player.output().pause();
            player.clear();
        }
    }
}

impl Drop for PcmSession {
    fn drop(&mut self) {
        self.close();
    }
}

fn run_worker(
    url: &str,
    headers: &BTreeMap<String, String>,
    control: &PcmControl,
    tx: &Sender<PcmEvent>,
) -> Result<(), String> {
    let client = HttpClient::new(&ClientConfig::default()).map_err(|error| error.to_string())?;
    let source = resolve_source(&client, url, headers)?;
    let mut reader: Box<dyn PcmReader> = match source {
        PlaybackSource::Direct { url, mime } => {
            Box::new(DirectReader::open(client, url, headers.clone(), mime)?)
        }
        PlaybackSource::Hls { init, segments } => {
            Box::new(HlsReader::new(client, headers.clone(), init, segments))
        }
    };
    let start_ms = control.target_ms();
    reader.seek(start_ms)?;

    let mut player_handle: Option<Arc<PcmPlayer>> = None;
    let mut rate = 0_u32;
    let mut channels = 0_u16;
    let mut decoded_ms = start_ms as f64;
    let mut pending: VecDeque<f32> = VecDeque::new();
    let mut pending_frames = 0_usize;
    let mut eof = false;
    // 微重采样器与累计"被压缩/拉长掉"的时长：输出帧比输入帧少/多出的毫秒数。
    let mut stretcher = Stretcher::new();
    let mut stretched_ms = 0.0_f64;
    loop {
        if control.is_closed() {
            return Ok(());
        }
        if player_handle.is_none() {
            let Some(pcm) = reader.next_chunk(2048)? else {
                return Err("audio stream ended before any samples".to_owned());
            };
            rate = pcm.sample_rate;
            channels = pcm.channels;
            if rate == 0 || channels == 0 {
                return Err("invalid audio format".to_owned());
            }
            let eq = pholix_audio::EqChain::new(rate, channels, Bands::standard());
            let opened = if cfg!(test) {
                PcmPlayer::open_silent(rate, channels, eq)
            } else {
                PcmPlayer::open(rate, channels, eq)
            }
            .map_err(|error| error.to_string())?;
            opened.output().pause();
            let player = Arc::new(opened);
            let _ = tx.send(PcmEvent::Ready {
                player: Arc::clone(&player),
                sample_rate: rate,
                channels,
            });
            let frames = pcm.frames();
            decoded_ms += frames_ms(frames, rate);
            pending.extend(pcm.samples.iter().copied());
            pending_frames = frames;
            player_handle = Some(player);
        }
        let target_ms = control.target_ms();
        let playing = control.playing();
        let Some(player) = player_handle.as_ref() else {
            continue;
        };
        // 主线程要求重新定位（起播对齐）：先清空缓冲再 seek，全程无声，不会在出声中途跳。
        if control.take_resync() {
            player.clear();
            pending.clear();
            pending_frames = 0;
            eof = false;
            reader.seek(target_ms)?;
            decoded_ms = target_ms as f64;
            // seek 要花时间（网络、解复用），期间画面已经往前走了：用"现在"的画面位置
            // 补齐差值（只解码不输出，无网络开销），第一声就落在当前画面上。
            let now_ms = control.target_ms();
            if now_ms > target_ms {
                let skip = (now_ms - target_ms) as f64;
                reader.skip(skip, rate)?;
                decoded_ms += skip;
            }
            stretcher.reset();
            stretched_ms = 0.0;
            thread::sleep(IDLE_SLEEP);
            continue;
        }
        let pending_ms = frames_ms(pending_frames, rate);
        let ring_ms = frames_ms(player.latency_frames(), rate);
        // 已被听到的位置 = 解码到的位置 − 被重采样压缩掉的 − 还在队列里的。
        let played_ms = (decoded_ms - stretched_ms - pending_ms - ring_ms).max(0.0);
        let drift = target_ms as f64 - played_ms;
        if drift.abs() > RESYNC_MS {
            let _ = tx.send(PcmEvent::Adjusted(drift));
            player.clear();
            pending.clear();
            pending_frames = 0;
            eof = false;
            stretcher.reset();
            stretched_ms = 0.0;
            reader.seek(target_ms)?;
            decoded_ms = target_ms as f64;
            let now_ms = control.target_ms();
            if now_ms > target_ms {
                let skip = (now_ms - target_ms) as f64;
                reader.skip(skip, rate)?;
                decoded_ms += skip;
            }
            continue;
        }
        // 连续微校正：偏差在死区外时按比例微重采样（音频落后就压缩一点点，超前就拉长一点点），
        // 不丢帧、不暂停，听感上无痕；这是 mpv/ExoPlayer 一类播放器的做法。
        let ratio = if playing { stretch_ratio(drift) } else { 1.0 };
        if playing && !eof {
            push_pending(player, &mut pending, &mut pending_frames, channels);
            while control.playing() && !control.is_closed() {
                let capacity = player.capacity_frames();
                if player.latency_frames() * 4 >= capacity * 3 {
                    break;
                }
                match reader.next_chunk(chunk_frames(rate))? {
                    Some(pcm) => {
                        if pcm.sample_rate != rate || pcm.channels != channels {
                            return Err("audio format changed mid-stream".to_owned());
                        }
                        let frames = pcm.frames();
                        decoded_ms += frames_ms(frames, rate);
                        let samples = stretcher.process(&pcm.samples, channels, ratio);
                        stretched_ms += frames_ms(frames, rate)
                            - frames_ms(samples.len() / usize::from(channels.max(1)), rate);
                        let out_frames = samples.len() / usize::from(channels.max(1));
                        let accepted = player.push(&samples);
                        if accepted < out_frames {
                            let channels = usize::from(channels);
                            let start = accepted.saturating_mul(channels);
                            pending.extend(samples.iter().skip(start).copied());
                            pending_frames += out_frames - accepted;
                        }
                        if pending_frames > 0 {
                            break;
                        }
                    }
                    None => {
                        eof = true;
                        break;
                    }
                }
            }
        }
        thread::sleep(IDLE_SLEEP);
    }
}

/// 偏差（毫秒，正数=音频落后）→ 重采样比例（输入帧/输出帧；>1 压缩、<1 拉长）。
///
/// 死区内恒为 1；死区到 [`SYNC_FULL_MS`] 之间线性上升，之后封顶在 [`SYNC_MAX_RATIO`]。
fn stretch_ratio(drift_ms: f64) -> f64 {
    let excess = drift_ms.abs() - SYNC_DEADBAND_MS;
    if excess <= 0.0 {
        return 1.0;
    }
    let strength = (excess / (SYNC_FULL_MS - SYNC_DEADBAND_MS)).min(1.0) * SYNC_MAX_RATIO;
    1.0 + strength * drift_ms.signum()
}

/// 线性插值的流式重采样器：按 `ratio`（输入帧/输出帧）压缩或拉长音频，用于音画微校正。
///
/// 保留上一帧做跨块插值，块边界处连续；比例恰为 1 时直通，不引入任何插值损失。
struct Stretcher {
    last: Vec<f32>,
    pos: f64,
}

impl Stretcher {
    fn new() -> Self {
        Self {
            last: Vec::new(),
            pos: 0.0,
        }
    }

    fn reset(&mut self) {
        self.last.clear();
        self.pos = 0.0;
    }

    /// 处理一块交错样本，返回重采样后的交错样本。
    fn process(&mut self, samples: &[f32], channels: u16, ratio: f64) -> Vec<f32> {
        let channels = usize::from(channels.max(1));
        let frames = samples.len() / channels;
        if frames == 0 {
            return Vec::new();
        }
        if (ratio - 1.0).abs() < f64::EPSILON {
            self.last.clear();
            self.last
                .extend_from_slice(&samples[(frames - 1) * channels..]);
            self.pos = 0.0;
            return samples.to_vec();
        }
        if self.last.len() != channels {
            // 第一块没有"上一帧"：用本块首帧代替，避免开头被整块直通。
            self.last = samples[..channels].to_vec();
            self.pos = 0.0;
        }
        // 帧序列：上一块的末帧记作 -1，之后是本块的 0..frames。
        let frame_at = |index: i64, out: &mut Vec<f32>| {
            if index < 0 {
                out.extend_from_slice(&self.last);
            } else {
                let start = index as usize * channels;
                out.extend_from_slice(&samples[start..start + channels]);
            }
        };
        let mut out =
            Vec::with_capacity((f64::from(samples.len() as u32) / ratio) as usize + channels * 2);
        let mut pos = self.pos;
        // 可以插值的最后一帧位置：需要 index+1 <= frames-1。
        while pos <= f64::from(frames as u32 - 1) {
            let index = pos.floor() as i64;
            let frac = (pos - index as f64) as f32;
            let (mut a, mut b) = (Vec::with_capacity(channels), Vec::with_capacity(channels));
            frame_at(index, &mut a);
            frame_at(index + 1, &mut b);
            for (x, y) in a.iter().zip(&b) {
                out.push(x + (y - x) * frac);
            }
            pos += ratio;
        }
        self.pos = pos - f64::from(frames as u32 - 1);
        self.last.clear();
        self.last
            .extend_from_slice(&samples[(frames - 1) * channels..]);
        out
    }
}

fn frames_ms(frames: usize, rate: u32) -> f64 {
    if rate == 0 {
        0.0
    } else {
        frames as f64 * 1000.0 / f64::from(rate)
    }
}

fn chunk_frames(rate: u32) -> usize {
    let frames = u64::from(rate) * u64::from(CHUNK_MS) / 1000;
    usize::try_from(frames.max(1)).unwrap_or(usize::MAX)
}

fn push_pending(
    player: &PcmPlayer,
    pending: &mut VecDeque<f32>,
    pending_frames: &mut usize,
    channels: u16,
) {
    if *pending_frames == 0 {
        return;
    }
    let channels = usize::from(channels.max(1));
    let room = player
        .capacity_frames()
        .saturating_sub(player.latency_frames());
    let frames = (*pending_frames).min(room);
    if frames == 0 {
        return;
    }
    pending.make_contiguous();
    let samples = frames.saturating_mul(channels);
    let some = pending.as_slices().0;
    if some.len() < samples {
        return;
    }
    let accepted = player.push(&some[..samples]);
    pending.drain(..accepted.saturating_mul(channels));
    *pending_frames = pending_frames.saturating_sub(accepted);
}

/// 增量 PCM 源：可定位、按块返回。
trait PcmReader {
    /// 跳到目标毫秒位置；下一次 `next_chunk` 从该位置开始。
    fn seek(&mut self, target_ms: u64) -> Result<(), String>;

    /// 解下一块 PCM；流尾返回 `None`。
    fn next_chunk(&mut self, max_frames: usize) -> Result<Option<Pcm>, String>;

    /// 解码并丢弃约 `ms` 毫秒（按整块丢，粒度为一个解码块）；细同步用。
    fn skip(&mut self, ms: f64, rate: u32) -> Result<(), String> {
        let mut remaining = ms;
        while remaining > 0.5 {
            let Some(pcm) = self.next_chunk(chunk_frames(rate))? else {
                return Ok(());
            };
            remaining -= frames_ms(pcm.frames(), rate);
        }
        Ok(())
    }
}

/// 解析出的播放源。
enum PlaybackSource {
    Direct {
        url: String,
        mime: Option<String>,
    },
    Hls {
        init: Option<String>,
        segments: Vec<Segment>,
    },
}

fn resolve_source(
    client: &HttpClient,
    url: &str,
    headers: &BTreeMap<String, String>,
) -> Result<PlaybackSource, String> {
    let mut stream = open_http(client, url, headers, None)?;
    let mut prefix = Vec::new();
    let mut buf = [0_u8; SNIFF_READ_BYTES];
    let is_playlist = loop {
        match sniff_playlist(&prefix) {
            Some(is_playlist) => break is_playlist,
            None => {
                let read = stream.read(&mut buf).map_err(|error| error.to_string())?;
                if read == 0 {
                    break false;
                }
                prefix.extend_from_slice(&buf[..read]);
                if prefix.len() > 64 * 1024 {
                    break false;
                }
            }
        }
    };
    if !is_playlist {
        let final_url = stream.url.clone();
        let mime = header(&stream.headers, "content-type")
            .map(|value| value.split(';').next().unwrap_or(value).trim().to_owned());
        return Ok(PlaybackSource::Direct {
            url: final_url,
            mime,
        });
    }
    let mut body = prefix;
    loop {
        let read = stream.read(&mut buf).map_err(|error| error.to_string())?;
        if read == 0 {
            break;
        }
        body.extend_from_slice(&buf[..read]);
        if body.len() > MAX_PLAYLIST_BYTES {
            return Err("playlist is too large".to_owned());
        }
    }
    let base = Url::parse(&stream.url).map_err(|_| "unusable playlist url".to_owned())?;
    let playlist = hls::parse(&String::from_utf8_lossy(&body), &base).map_err(|e| e.to_string())?;
    let media = match playlist {
        Playlist::Media(media) => media,
        Playlist::Master(_) => {
            let media_url = playlist
                .best_audio()
                .ok_or_else(|| "no audio track in the playlist".to_owned())?
                .to_owned();
            let response = fetch_response(client, &media_url, headers, MAX_PLAYLIST_BYTES)?;
            let base = Url::parse(&response.url).map_err(|_| "unusable playlist url".to_owned())?;
            let playlist = hls::parse(&String::from_utf8_lossy(&response.body), &base)
                .map_err(|error| error.to_string())?;
            match playlist {
                Playlist::Media(media) => media,
                Playlist::Master(_) => {
                    return Err("nested master playlist is not supported".to_owned());
                }
            }
        }
    };
    Ok(PlaybackSource::Hls {
        init: media.init,
        segments: media.segments,
    })
}

/// 是否以 `#EXTM3U` 开头（允许 UTF-8 BOM 与前导空白）。
/// 前缀还不足以判断时返回 `None`。
fn sniff_playlist(prefix: &[u8]) -> Option<bool> {
    const MAGIC: &[u8] = b"#EXTM3U";
    let rest = prefix.strip_prefix(&[0xEF, 0xBB, 0xBF]).unwrap_or(prefix);
    let start = rest
        .iter()
        .position(|byte| !byte.is_ascii_whitespace())
        .unwrap_or(rest.len());
    let rest = &rest[start..];
    if rest.starts_with(MAGIC) {
        return Some(true);
    }
    if rest.len() < MAGIC.len() && MAGIC.starts_with(rest) {
        return None;
    }
    Some(false)
}

fn open_http(
    client: &HttpClient,
    url: &str,
    headers: &BTreeMap<String, String>,
    range_from: Option<u64>,
) -> Result<HttpStream, String> {
    let mut request = Request::new(url);
    for (name, value) in headers {
        request.options.headers.insert(name.clone(), value.clone());
    }
    if let Some(from) = range_from {
        request
            .options
            .headers
            .insert("Range".to_owned(), format!("bytes={from}-"));
    }
    let stream = client
        .open_stream(&request)
        .map_err(|error| error.to_string())?;
    if !(200..300).contains(&stream.status) {
        return Err(format!("http status {}", stream.status));
    }
    Ok(stream)
}

fn fetch_response(
    client: &HttpClient,
    url: &str,
    headers: &BTreeMap<String, String>,
    limit: usize,
) -> Result<pholix_net::http::HttpResponse, String> {
    let mut request = Request::new(url);
    for (name, value) in headers {
        request.options.headers.insert(name.clone(), value.clone());
    }
    let response = client
        .execute(&request)
        .map_err(|error| error.to_string())?;
    if !response.is_success() {
        return Err(format!("http status {}", response.status));
    }
    if response.body.len() > limit {
        return Err("audio segment is too large".to_owned());
    }
    Ok(response)
}

fn header<'a>(headers: &'a BTreeMap<String, Vec<String>>, name: &str) -> Option<&'a str> {
    headers
        .iter()
        .find(|(key, _)| key.eq_ignore_ascii_case(name))
        .and_then(|(_, values)| values.first())
        .map(String::as_str)
}

/// 解析 `Content-Range: bytes start-end/total`。
fn content_range(headers: &BTreeMap<String, Vec<String>>) -> Option<(u64, Option<u64>)> {
    let value = header(headers, "content-range")?.trim();
    let rest = value.strip_prefix("bytes ")?;
    let (range, total) = rest.split_once('/')?;
    let (start, _end) = range.split_once('-')?;
    let start = start.trim().parse().ok()?;
    let total = total.trim();
    let total = if total == "*" {
        None
    } else {
        Some(total.parse().ok()?)
    };
    Some((start, total))
}

/// 基于 HTTP Range 的可定位字节源；服务器不支持 Range 时退化为不可定位。
struct RangeSource {
    client: HttpClient,
    url: String,
    headers: BTreeMap<String, String>,
    state: Mutex<RangeState>,
}

struct RangeState {
    stream: HttpStream,
    pos: u64,
    len: Option<u64>,
    seekable: bool,
}

impl RangeSource {
    fn open(
        client: HttpClient,
        url: String,
        headers: BTreeMap<String, String>,
    ) -> Result<Self, String> {
        let stream = open_http(&client, &url, &headers, Some(0))?;
        let (len, seekable) = if stream.status == 206 {
            match content_range(&stream.headers) {
                Some((0, total)) => (total, total.is_some()),
                _ => (None, false),
            }
        } else {
            (
                header(&stream.headers, "content-length").and_then(|value| value.parse().ok()),
                false,
            )
        };
        Ok(Self {
            client,
            url,
            headers,
            state: Mutex::new(RangeState {
                stream,
                pos: 0,
                len,
                seekable,
            }),
        })
    }

    fn reposition(&mut self, target: u64) -> io::Result<()> {
        let mut state = self.state.lock().unwrap_or_else(PoisonError::into_inner);
        if target == state.pos {
            return Ok(());
        }
        let stream = open_http(&self.client, &self.url, &self.headers, Some(target))
            .map_err(io::Error::other)?;
        if stream.status == 206 {
            match content_range(&stream.headers) {
                Some((start, total)) if start == target => {
                    state.stream = stream;
                    state.pos = target;
                    state.seekable = true;
                    if state.len.is_none() {
                        state.len = total;
                    }
                    return Ok(());
                }
                _ => {
                    return Err(io::Error::other("server returned an unexpected byte range"));
                }
            }
        }
        // 服务器忽略 Range：从头读并丢弃到目标位置。
        state.stream = stream;
        state.pos = 0;
        state.seekable = false;
        let mut skip = target;
        let mut buf = [0_u8; 8192];
        while skip > 0 {
            let read = state
                .stream
                .read(&mut buf)
                .map_err(|error| io::Error::other(error.to_string()))?;
            if read == 0 {
                state.pos = target - skip;
                return Ok(());
            }
            let take = read.min(usize::try_from(skip).unwrap_or(usize::MAX));
            state.pos += take as u64;
            skip -= take as u64;
        }
        Ok(())
    }
}

impl Read for RangeSource {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        let mut state = self.state.lock().unwrap_or_else(PoisonError::into_inner);
        let read = state
            .stream
            .read(buf)
            .map_err(|error| io::Error::other(error.to_string()))?;
        state.pos = state.pos.saturating_add(read as u64);
        Ok(read)
    }
}

impl StreamSource for RangeSource {
    fn is_seekable(&self) -> bool {
        self.state
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .seekable
    }

    fn byte_len(&self) -> Option<u64> {
        self.state
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .len
    }

    fn seek_to(&mut self, pos: u64) -> io::Result<()> {
        self.reposition(pos)
    }
}

/// 直连媒体读取器：HTTP Range 流（或不可定位时的重开流）增量解码。
struct DirectReader {
    client: HttpClient,
    url: String,
    headers: BTreeMap<String, String>,
    mime: Option<String>,
    decoder: StreamDecoder,
    pending: VecDeque<f32>,
    rate: u32,
    channels: u16,
}

impl DirectReader {
    fn open(
        client: HttpClient,
        url: String,
        headers: BTreeMap<String, String>,
        mime: Option<String>,
    ) -> Result<Self, String> {
        let decoder = open_direct_decoder(&client, &url, &headers, mime.as_deref())?;
        Ok(Self {
            client,
            url,
            headers,
            mime,
            decoder,
            pending: VecDeque::new(),
            rate: 0,
            channels: 0,
        })
    }

    fn reopen(&mut self) -> Result<(), String> {
        self.decoder =
            open_direct_decoder(&self.client, &self.url, &self.headers, self.mime.as_deref())?;
        self.pending.clear();
        Ok(())
    }

    fn decode_next(&mut self, max_frames: usize) -> Result<Option<Pcm>, String> {
        let chunk = self
            .decoder
            .next_chunk(max_frames)
            .map_err(|error| error.to_string())?;
        if let Some(pcm) = &chunk {
            if self.rate == 0 {
                self.rate = pcm.sample_rate;
                self.channels = pcm.channels;
            } else if pcm.sample_rate != self.rate || pcm.channels != self.channels {
                return Err("audio format changed mid-stream".to_owned());
            }
        }
        Ok(chunk)
    }

    fn skip_ms(&mut self, mut skip_ms: f64) -> Result<(), String> {
        if skip_ms <= 0.0 {
            return Ok(());
        }
        loop {
            let max_frames = if self.rate == 0 {
                2048
            } else {
                chunk_frames(self.rate)
            };
            let Some(pcm) = self.decode_next(max_frames)? else {
                return Ok(());
            };
            let rate = f64::from(pcm.sample_rate.max(1));
            let channels = usize::from(pcm.channels.max(1));
            let frames = pcm.frames();
            let skip_frames = ((skip_ms * rate / 1000.0).floor() as usize).min(frames);
            if skip_frames < frames {
                let start = skip_frames.saturating_mul(channels);
                self.pending.extend(pcm.samples.iter().skip(start).copied());
                return Ok(());
            }
            skip_ms -= frames as f64 * 1000.0 / rate;
            if skip_ms <= 0.5 {
                return Ok(());
            }
        }
    }
}

fn open_direct_decoder(
    client: &HttpClient,
    url: &str,
    headers: &BTreeMap<String, String>,
    mime: Option<&str>,
) -> Result<StreamDecoder, String> {
    let source = RangeSource::open(client.clone(), url.to_owned(), headers.clone())?;
    StreamDecoder::open(Box::new(source), mime).map_err(|error| error.to_string())
}

impl PcmReader for DirectReader {
    fn seek(&mut self, target_ms: u64) -> Result<(), String> {
        self.pending.clear();
        if self.decoder.is_seekable()
            && let Ok(actual_ms) = self.decoder.seek_ms(target_ms)
        {
            let skip = target_ms.saturating_sub(actual_ms) as f64;
            return self.skip_ms(skip);
        }
        self.reopen()?;
        self.skip_ms(target_ms as f64)
    }

    fn next_chunk(&mut self, max_frames: usize) -> Result<Option<Pcm>, String> {
        if !self.pending.is_empty() {
            let channels = usize::from(self.channels.max(1));
            let available = self.pending.len() / channels;
            let take = available.min(max_frames.max(1));
            let samples = self
                .pending
                .drain(..take.saturating_mul(channels))
                .collect();
            return Ok(Some(Pcm {
                samples,
                sample_rate: self.rate,
                channels: self.channels,
            }));
        }
        self.decode_next(max_frames)
    }
}

/// HLS 分段读取器：按 `EXTINF` 累计时长定位分段，段内按帧丢弃到目标位置。
struct HlsReader {
    client: HttpClient,
    headers: BTreeMap<String, String>,
    init: Option<String>,
    init_bytes: Option<Vec<u8>>,
    segments: Vec<Segment>,
    /// 每段起点的累计时长；任一分段缺时长时整体为 `None`。
    starts: Option<Vec<u64>>,
    index: usize,
    current: Option<Pcm>,
    frame_offset: usize,
    /// 下一次加载分段时要丢弃的毫秒数（跳转后的段内偏移）。
    skip_ms: f64,
    rate: u32,
    channels: u16,
}

impl HlsReader {
    fn new(
        client: HttpClient,
        headers: BTreeMap<String, String>,
        init: Option<String>,
        segments: Vec<Segment>,
    ) -> Self {
        let mut total = 0_u64;
        let mut starts = Vec::with_capacity(segments.len());
        let mut complete = true;
        for segment in &segments {
            starts.push(total);
            match segment.duration_ms {
                Some(ms) => total = total.saturating_add(ms),
                None => complete = false,
            }
        }
        Self {
            client,
            headers,
            init,
            init_bytes: None,
            segments,
            starts: complete.then_some(starts),
            index: 0,
            current: None,
            frame_offset: 0,
            skip_ms: 0.0,
            rate: 0,
            channels: 0,
        }
    }

    fn load_segment(&mut self) -> Result<bool, String> {
        let Some(segment) = self.segments.get(self.index) else {
            return Ok(false);
        };
        let segment_url = segment.url.clone();
        let body = fetch_response(&self.client, &segment_url, &self.headers, MAX_SEGMENT_BYTES)
            .map_err(|error| format!("segment {segment_url}: {error}"))?
            .body;
        let init_body = self.init_body()?;
        let blob = if init_body.is_empty() {
            body
        } else {
            [init_body.as_slice(), body.as_slice()].concat()
        };
        let pcm = decode_media(blob, Some("audio/mp4")).map_err(|error| error.to_string())?;
        if self.rate == 0 {
            self.rate = pcm.sample_rate;
            self.channels = pcm.channels;
        } else if pcm.sample_rate != self.rate || pcm.channels != self.channels {
            return Err("audio format changed between HLS segments".to_owned());
        }
        if self.skip_ms > 0.0 {
            let rate = f64::from(pcm.sample_rate.max(1));
            let frames = ((self.skip_ms * rate / 1000.0).floor() as usize).min(pcm.frames());
            if frames >= pcm.frames() {
                self.skip_ms -= pcm.frames() as f64 * 1000.0 / rate;
                if self.skip_ms <= 0.5 {
                    self.skip_ms = 0.0;
                }
                return Ok(false);
            }
            self.frame_offset = frames;
            self.skip_ms -= frames as f64 * 1000.0 / rate;
            if self.skip_ms <= 0.5 {
                self.skip_ms = 0.0;
            }
        } else {
            self.frame_offset = 0;
        }
        self.current = Some(pcm);
        Ok(true)
    }

    fn init_body(&mut self) -> Result<Vec<u8>, String> {
        let Some(url) = self.init.clone() else {
            return Ok(Vec::new());
        };
        if self.init_bytes.is_none() {
            let response = fetch_response(&self.client, &url, &self.headers, MAX_SEGMENT_BYTES)?;
            self.init_bytes = Some(response.body);
        }
        Ok(self.init_bytes.clone().unwrap_or_default())
    }
}

impl PcmReader for HlsReader {
    fn seek(&mut self, target_ms: u64) -> Result<(), String> {
        self.current = None;
        self.frame_offset = 0;
        if let Some(starts) = &self.starts {
            if starts.is_empty() {
                self.index = 0;
                return Ok(());
            }
            let index = starts
                .partition_point(|&start| start <= target_ms)
                .saturating_sub(1)
                .min(starts.len().saturating_sub(1));
            self.index = index;
            self.skip_ms = target_ms.saturating_sub(starts[index]) as f64;
        } else {
            self.index = 0;
            self.skip_ms = target_ms as f64;
        }
        Ok(())
    }

    fn next_chunk(&mut self, max_frames: usize) -> Result<Option<Pcm>, String> {
        loop {
            if let Some(pcm) = &self.current {
                let channels = usize::from(pcm.channels.max(1));
                let total_frames = pcm.frames();
                if self.frame_offset >= total_frames {
                    self.current = None;
                    self.index = self.index.saturating_add(1);
                    continue;
                }
                let take = (total_frames - self.frame_offset).min(max_frames.max(1));
                let start = self.frame_offset.saturating_mul(channels);
                let samples = pcm.samples[start..start + take.saturating_mul(channels)].to_vec();
                self.frame_offset += take;
                return Ok(Some(Pcm {
                    samples,
                    sample_rate: pcm.sample_rate,
                    channels: pcm.channels,
                }));
            }
            if self.index >= self.segments.len() {
                return Ok(None);
            }
            match self.load_segment() {
                Ok(true) => {}
                Ok(false) => self.index = self.index.saturating_add(1),
                Err(error) => {
                    if self.rate == 0 {
                        return Err(error);
                    }
                    self.index = self.index.saturating_add(1);
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, reason = "测试断言用 unwrap 失败即失败")]

    use super::*;
    use std::io::Write as _;
    use std::net::{SocketAddr, TcpListener};
    use std::sync::mpsc::TryRecvError;
    use std::time::Instant;

    /// 回环 HTTP 站点：按路径返回固定字节；`range` 为真的路由支持 Range 请求。
    struct Site {
        addr: SocketAddr,
        paths: Arc<Mutex<Vec<String>>>,
    }

    impl Site {
        fn start(routes: Vec<(&'static str, &'static str, Vec<u8>, bool)>) -> Self {
            let listener = TcpListener::bind(("127.0.0.1", 0)).unwrap();
            let addr = listener.local_addr().unwrap();
            let paths = Arc::new(Mutex::new(Vec::new()));
            let recorded = Arc::clone(&paths);
            thread::spawn(move || {
                for stream in listener.incoming() {
                    let Ok(mut stream) = stream else { continue };
                    let mut buffer = Vec::new();
                    let mut chunk = [0_u8; 1024];
                    while !buffer.ends_with(b"\r\n\r\n") {
                        match stream.read(&mut chunk) {
                            Ok(0) | Err(_) => break,
                            Ok(count) => buffer.extend_from_slice(&chunk[..count]),
                        }
                    }
                    let head = String::from_utf8_lossy(&buffer).to_string();
                    let path = head.split_whitespace().nth(1).unwrap_or("/").to_owned();
                    recorded.lock().unwrap().push(path.clone());
                    let route = routes.iter().find(|(route, _, _, _)| *route == path);
                    let Some((_, mime, body, range_ok)) = route else {
                        let _ = stream.write_all(
                            b"HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\nConnection: close\r\n\r\n",
                        );
                        continue;
                    };
                    let range_start = if *range_ok {
                        head.lines()
                            .find_map(|line| {
                                let lower = line.to_ascii_lowercase();
                                lower
                                    .strip_prefix("range: bytes=")
                                    .and_then(|value| value.trim_end().strip_suffix('-'))
                                    .and_then(|start| start.parse::<usize>().ok())
                            })
                            .filter(|start| *start < body.len())
                    } else {
                        None
                    };
                    let (status, extra, slice) = match range_start {
                        Some(start) => (
                            "206 Partial Content",
                            format!(
                                "Content-Range: bytes {start}-{}/{}\r\n",
                                body.len() - 1,
                                body.len()
                            ),
                            &body[start..],
                        ),
                        None => ("200 OK", String::new(), body.as_slice()),
                    };
                    let response = format!(
                        "HTTP/1.1 {status}\r\nContent-Type: {mime}\r\nContent-Length: {}\r\n{extra}Accept-Ranges: bytes\r\nConnection: close\r\n\r\n",
                        slice.len()
                    );
                    let _ = stream.write_all(response.as_bytes());
                    let _ = stream.write_all(slice);
                }
            });
            Self { addr, paths }
        }

        fn url(&self, path: &str) -> String {
            format!("http://{}{path}", self.addr)
        }

        fn requests(&self) -> Vec<String> {
            self.paths.lock().unwrap().clone()
        }
    }

    fn fixture(name: &str) -> Vec<u8> {
        let path = format!("{}/assets/media/{name}", env!("CARGO_MANIFEST_DIR"));
        std::fs::read(path).unwrap()
    }

    fn client() -> HttpClient {
        HttpClient::new(&ClientConfig::default()).unwrap()
    }

    #[test]
    fn range_source_repositions_when_the_server_honours_range() {
        let body = fixture("silence.m4a");
        let site = Site::start(vec![("/clip.m4a", "audio/mp4", body.clone(), true)]);
        let mut source =
            RangeSource::open(client(), site.url("/clip.m4a"), BTreeMap::new()).unwrap();
        assert!(source.is_seekable());
        assert_eq!(source.byte_len(), Some(body.len() as u64));
        let mut head = [0_u8; 16];
        source.read_exact(&mut head).unwrap();
        assert_eq!(&head[..], &body[..16]);
        source.seek_to(500).unwrap();
        let mut tail = [0_u8; 32];
        source.read_exact(&mut tail).unwrap();
        assert_eq!(&tail[..], &body[500..532]);
    }

    #[test]
    fn range_source_degrades_when_range_is_ignored() {
        let body = fixture("silence.m4a");
        let site = Site::start(vec![("/clip.m4a", "audio/mp4", body.clone(), false)]);
        let source = RangeSource::open(client(), site.url("/clip.m4a"), BTreeMap::new()).unwrap();
        assert!(!source.is_seekable(), "服务器忽略 Range 时不可定位");
        assert_eq!(source.byte_len(), Some(body.len() as u64));
    }

    #[test]
    fn direct_reader_decodes_over_http_and_seeks() {
        let body = fixture("silence.m4a");
        let site = Site::start(vec![("/clip.m4a", "audio/mp4", body.clone(), true)]);
        let mut reader = DirectReader::open(
            client(),
            site.url("/clip.m4a"),
            BTreeMap::new(),
            Some("audio/mp4".to_owned()),
        )
        .unwrap();
        reader.seek(500).unwrap();
        let mut frames = 0usize;
        let mut rate = 0;
        while let Some(pcm) = reader.next_chunk(1024).unwrap() {
            rate = pcm.sample_rate;
            frames += pcm.frames();
        }
        let whole = decode_media(body, Some("audio/mp4")).unwrap();
        assert_eq!(rate, 22_050);
        let expected = whole.frames() - 500 * 22_050 / 1000;
        let diff = frames.abs_diff(expected);
        assert!(diff <= 2048, "跳转后帧数 {frames} 应接近 {expected}");
    }

    #[test]
    fn direct_reader_falls_back_to_reopen_without_range() {
        let body = fixture("silence.m4a");
        let site = Site::start(vec![("/clip.m4a", "audio/mp4", body.clone(), false)]);
        let mut reader = DirectReader::open(
            client(),
            site.url("/clip.m4a"),
            BTreeMap::new(),
            Some("audio/mp4".to_owned()),
        )
        .unwrap();
        reader.seek(500).unwrap();
        let mut frames = 0usize;
        while let Some(pcm) = reader.next_chunk(1024).unwrap() {
            frames += pcm.frames();
        }
        let whole = decode_media(body, Some("audio/mp4")).unwrap();
        let expected = whole.frames() - 500 * 22_050 / 1000;
        assert!(
            frames.abs_diff(expected) <= 2048,
            "实际 {frames}，期望接近 {expected}"
        );
    }

    #[test]
    fn hls_reader_seeks_to_the_segment_covering_the_target() {
        let body = fixture("silence.m4a");
        let duration_ms = decode_media(body.clone(), Some("audio/mp4"))
            .unwrap()
            .duration_ms();
        let playlist = format!(
            "#EXTM3U\n#EXTINF:{},{}\nseg-1.m4s\n#EXTINF:{},{}\nseg-2.m4s\n",
            duration_ms as f64 / 1000.0,
            duration_ms as f64 / 1000.0,
            duration_ms as f64 / 1000.0,
            duration_ms as f64 / 1000.0,
        );
        let site = Site::start(vec![
            (
                "/list.m3u8",
                "application/vnd.apple.mpegurl",
                playlist.clone().into_bytes(),
                false,
            ),
            ("/seg-1.m4s", "audio/mp4", body.clone(), false),
            ("/seg-2.m4s", "audio/mp4", body.clone(), false),
        ]);
        let base = Url::parse(&site.url("/list.m3u8")).unwrap();
        let Playlist::Media(media) = hls::parse(&playlist, &base).unwrap() else {
            panic!("应解析为媒体列表");
        };
        assert_eq!(media.segments.len(), 2);
        let mut reader = HlsReader::new(client(), BTreeMap::new(), media.init, media.segments);
        reader.seek(duration_ms).unwrap();
        let mut frames = 0usize;
        while let Some(pcm) = reader.next_chunk(1024).unwrap() {
            frames += pcm.frames();
        }
        let whole = decode_media(body, Some("audio/mp4")).unwrap();
        assert!(
            frames.abs_diff(whole.frames()) <= 1024,
            "从第二段起播应接近整段"
        );
        assert!(
            !site.requests().iter().any(|path| path == "/seg-1.m4s"),
            "命中第二段时不该再取第一段: {:?}",
            site.requests()
        );
    }

    #[test]
    fn session_reports_ready_and_failure() {
        let body = fixture("silence.m4a");
        let site = Site::start(vec![
            ("/clip.m4a", "audio/mp4", body.clone(), true),
            ("/missing.m4a", "audio/mp4", Vec::new(), false),
        ]);
        let mut session = PcmSession::start(site.url("/clip.m4a"), BTreeMap::new(), 0);
        let deadline = Instant::now() + Duration::from_secs(5);
        let mut ready = false;
        while Instant::now() < deadline {
            match session.try_recv() {
                Ok(PcmEvent::Ready {
                    player,
                    sample_rate,
                    channels,
                }) => {
                    session.adopt(player, sample_rate, channels);
                    ready = true;
                    break;
                }
                Ok(PcmEvent::Failed(message)) => panic!("不应失败: {message}"),
                Ok(PcmEvent::Adjusted(_)) => {}
                Err(TryRecvError::Empty) => thread::sleep(Duration::from_millis(5)),
                Err(TryRecvError::Disconnected) => panic!("worker 提前退出"),
            }
        }
        assert!(ready, "会话应在超时前就绪");
        assert_eq!(session.sample_rate(), 22_050);
        assert_eq!(session.channels(), 1);
        session.close();

        let failed = PcmSession::start(site.url("/missing.m4a"), BTreeMap::new(), 0);
        let deadline = Instant::now() + Duration::from_secs(5);
        let mut failure = None;
        while Instant::now() < deadline {
            match failed.try_recv() {
                Ok(PcmEvent::Failed(reason)) => {
                    failure = Some(reason);
                    break;
                }
                Ok(PcmEvent::Ready { .. }) => panic!("404 不应就绪"),
                Ok(PcmEvent::Adjusted(_)) => panic!("404 不应同步"),
                Err(TryRecvError::Empty) => thread::sleep(Duration::from_millis(5)),
                Err(TryRecvError::Disconnected) => break,
            }
        }
        assert!(failure.is_some(), "404 应回报失败");
    }
}

#[cfg(test)]
mod sync_tests {
    use super::*;

    #[test]
    fn stretch_ratio_is_identity_inside_the_deadband_and_capped_outside() {
        assert_eq!(stretch_ratio(0.0), 1.0);
        assert_eq!(stretch_ratio(29.0), 1.0);
        assert_eq!(stretch_ratio(-29.0), 1.0);
        let behind = stretch_ratio(SYNC_FULL_MS);
        assert!(
            (behind - (1.0 + SYNC_MAX_RATIO)).abs() < 1e-12,
            "落后 → 压缩"
        );
        let ahead = stretch_ratio(-1_000.0);
        assert!(
            (ahead - (1.0 - SYNC_MAX_RATIO)).abs() < 1e-12,
            "超前 → 拉长，且封顶"
        );
        let half = stretch_ratio((SYNC_DEADBAND_MS + SYNC_FULL_MS) / 2.0);
        assert!(
            (half - (1.0 + SYNC_MAX_RATIO / 2.0)).abs() < 1e-12,
            "死区与满比例之间线性"
        );
    }

    #[test]
    fn stretcher_passes_through_at_ratio_one() {
        let mut stretcher = Stretcher::new();
        let input: Vec<f32> = (0..16).map(|i| i as f32).collect();
        assert_eq!(stretcher.process(&input, 2, 1.0), input);
    }

    #[test]
    fn stretcher_changes_length_by_the_ratio_and_stays_continuous() {
        let mut stretcher = Stretcher::new();
        let rate = 48_000.0;
        let input: Vec<f32> = (0..48_000).map(|i| (i as f32 / rate) * 1.0).collect();
        let compressed = stretcher.process(&input, 1, 1.01);
        let expected = 48_000.0 / 1.01;
        assert!(
            (compressed.len() as f64 - expected).abs() < 2.0,
            "{}",
            compressed.len()
        );
        stretcher.reset();
        let stretched = stretcher.process(&input, 1, 0.99);
        assert!(
            (stretched.len() as f64 - 48_000.0 / 0.99).abs() < 2.0,
            "{}",
            stretched.len()
        );
        // 跨块连续：两块拼接与一次处理的输出长度一致（差不超过一帧）。
        stretcher.reset();
        let (a, b) = input.split_at(24_000);
        let mut together = stretcher.process(a, 1, 1.01);
        together.extend(stretcher.process(b, 1, 1.01));
        assert!((together.len() as i64 - compressed.len() as i64).abs() <= 1);
    }
}

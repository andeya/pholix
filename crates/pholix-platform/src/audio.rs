//! 自解码 PCM 的宿主播放器：`AudioOutputSpec::on_render` + `pholix_audio::EqChain`。
//!
//! 解码线程 [`PcmPlayer::push`] 交错 `f32`，音频回调从环形缓冲逐帧取数、跑均衡器链再写回
//! 设备缓冲；缓冲长度决定可接受的抖动，超出部分由 `push` 丢弃（返回实际入队帧数）。

use crate::PlatformError;
use std::collections::VecDeque;

use std::sync::atomic::{AtomicU64, Ordering};

use std::sync::{Arc, Mutex, PoisonError};

use pholix_audio::EqChain;

use rune::{AudioOutput, AudioOutputSpec, SampleFormat};

/// 环形缓冲时长上限：够吸收解码抖动，又不让音画延迟失控。
const BUFFER_MS: u32 = 250;

#[derive(Debug)]
struct AudioShared {
    eq: Mutex<EqChain>,

    ring: Mutex<VecDeque<f32>>,

    channels: u16,

    capacity_samples: usize,

    rendered_frames: AtomicU64,
}

impl AudioShared {
    fn new(sample_rate: u32, channels: u16, eq: EqChain) -> Self {
        let capacity_frames = (u64::from(sample_rate) * u64::from(BUFFER_MS) / 1000) as usize;

        Self {
            eq: Mutex::new(eq),

            ring: Mutex::new(VecDeque::new()),

            channels,

            capacity_samples: capacity_frames * usize::from(channels),

            rendered_frames: AtomicU64::new(0),
        }
    }

    fn lock_eq(&self) -> std::sync::MutexGuard<'_, EqChain> {
        self.eq.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn lock_ring(&self) -> std::sync::MutexGuard<'_, VecDeque<f32>> {
        self.ring.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// 入队交错样本；返回实际接受的帧数（缓冲满时截断）。
    fn push(&self, samples: &[f32]) -> usize {
        let channels = usize::from(self.channels);

        if channels == 0 {
            return 0;
        }

        let usable = samples.len() / channels * channels;

        let mut ring = self.lock_ring();

        let room = self.capacity_samples.saturating_sub(ring.len());

        let accepted = usable.min(room);

        ring.extend(samples[..accepted].iter().copied());

        accepted / channels
    }

    /// 填充一段设备缓冲；返回写入的帧数，剩余样本保持原样。
    fn fill(&self, out: &mut [f32]) -> usize {
        let channels = usize::from(self.channels);

        if channels == 0 {
            return 0;
        }

        let frames = out.len() / channels;

        let mut ring = self.lock_ring();

        let mut eq = self.lock_eq();

        let mut produced = 0;

        for frame in out[..frames * channels].chunks_exact_mut(channels) {
            if ring.len() < channels {
                break;
            }

            for sample in frame.iter_mut() {
                *sample = ring.pop_front().unwrap_or(0.0);
            }

            eq.process(frame);

            produced += 1;
        }

        self.rendered_frames
            .fetch_add(produced as u64, Ordering::Relaxed);

        produced
    }
}

/// 可独立测试的 PCM 环形缓冲 + 均衡器链（不持有音频设备）。
#[derive(Debug, Clone)]
pub struct PcmSink {
    shared: Arc<AudioShared>,
}

impl PcmSink {
    /// 绑定采样率、声道数与初始均衡器链。
    #[must_use]
    pub fn new(sample_rate: u32, channels: u16, eq: EqChain) -> Self {
        Self {
            shared: Arc::new(AudioShared::new(sample_rate, channels, eq)),
        }
    }

    /// 入队交错样本；返回实际接受的帧数。
    pub fn push(&self, samples: &[f32]) -> usize {
        self.shared.push(samples)
    }

    /// 填充一段设备缓冲；返回写入的帧数。
    pub fn fill(&self, out: &mut [f32]) -> usize {
        self.shared.fill(out)
    }

    /// 替换均衡器链（保留环形缓冲内容）。
    pub fn set_eq(&self, eq: EqChain) {
        *self.shared.lock_eq() = eq;
    }

    /// 已入队但还没被取走的帧数。
    #[must_use]
    pub fn latency_frames(&self) -> usize {
        self.shared
            .lock_ring()
            .len()
            .checked_div(usize::from(self.shared.channels))
            .unwrap_or(0)
    }

    /// 环形缓冲容量（帧）。
    #[must_use]
    pub fn capacity_frames(&self) -> usize {
        self.shared
            .capacity_samples
            .checked_div(usize::from(self.shared.channels))
            .unwrap_or(0)
    }

    /// 设备已确认播放的帧数（渲染回调写入量）。
    #[must_use]
    pub fn rendered_frames(&self) -> u64 {
        self.shared.rendered_frames.load(Ordering::Relaxed)
    }

    /// 丢弃未播放的样本（跳转/换集时调用）。
    pub fn clear(&self) {
        self.shared.lock_ring().clear();
    }

    /// 从队头丢弃 `frames` 帧已入队的样本（细同步：音频落后时丢掉一小段）。
    ///
    /// 返回实际丢弃的帧数；不足时有多少丢多少。
    pub fn skip_frames(&self, frames: usize) -> usize {
        let channels = usize::from(self.shared.channels.max(1));
        let mut ring = self.shared.lock_ring();
        let queued = ring.len() / channels;
        let drop = frames.min(queued);
        ring.drain(..drop * channels);
        drop
    }
}

/// 真实音频设备上的 PCM 播放器；`Drop` 即关闭。
#[derive(Debug)]
pub struct PcmPlayer {
    output: AudioOutput,

    sink: PcmSink,
}

impl PcmPlayer {
    /// 打开系统默认输出；设备不可用时返回错误字符串。
    ///
    /// # Errors
    /// 采样率/声道数越界或平台没有音频后端。
    pub fn open(sample_rate: u32, channels: u16, eq: EqChain) -> Result<Self, PlatformError> {
        Self::build(sample_rate, channels, eq, AudioOutput::open)
    }

    /// 打开静音时钟输出（无设备、CI 与 headless 场景）。
    ///
    /// # Errors
    /// 采样率/声道数越界。
    pub fn open_silent(
        sample_rate: u32,
        channels: u16,
        eq: EqChain,
    ) -> Result<Self, PlatformError> {
        Self::build(sample_rate, channels, eq, AudioOutput::open_silent)
    }

    fn build(
        sample_rate: u32,

        channels: u16,

        eq: EqChain,

        open: impl FnOnce(AudioOutputSpec) -> Result<AudioOutput, rune::AudioOutputError>,
    ) -> Result<Self, PlatformError> {
        let sink = PcmSink::new(sample_rate, channels, eq);

        let renderer = sink.clone();

        let spec = AudioOutputSpec::new(SampleFormat::F32, sample_rate, channels)
            .app_name("Pholix")
            .stream_name("Playback")
            .on_render(move |out, _info| renderer.fill(out));

        let output = open(spec).map_err(|error| error.to_string())?;

        output.play();

        Ok(Self { output, sink })
    }

    /// 入队交错样本；返回实际接受的帧数。
    pub fn push(&self, samples: &[f32]) -> usize {
        self.sink.push(samples)
    }

    /// 替换均衡器链。
    pub fn set_eq(&self, eq: EqChain) {
        self.sink.set_eq(eq);
    }

    /// 已入队但还没被取走的帧数。
    #[must_use]
    pub fn latency_frames(&self) -> usize {
        self.sink.latency_frames()
    }

    /// 环形缓冲容量（帧）。
    #[must_use]
    pub fn capacity_frames(&self) -> usize {
        self.sink.capacity_frames()
    }

    /// 设备已确认播放的帧数。
    #[must_use]
    pub fn rendered_frames(&self) -> u64 {
        self.sink.rendered_frames()
    }

    /// 丢弃未播放的样本。
    pub fn clear(&self) {
        self.sink.clear();
    }

    /// 从队头丢弃 `frames` 帧已入队的样本；返回实际丢弃的帧数。
    pub fn skip_frames(&self, frames: usize) -> usize {
        self.sink.skip_frames(frames)
    }

    /// 底层输出（采样率/声道数/状态查询）。
    #[must_use]
    pub fn output(&self) -> &AudioOutput {
        &self.output
    }
}

#[cfg(test)]
mod tests {

    #![allow(clippy::unwrap_used, reason = "测试断言用 unwrap 失败即失败")]

    use super::*;

    use pholix_audio::ChannelMode;

    use pholix_playback::audio_effect::{Bands, PRESET_OFF};

    fn chain(mode: ChannelMode) -> EqChain {
        let mut chain = EqChain::new(48_000, 2, Bands::standard());

        chain.set_from_settings(PRESET_OFF, &[], 0, mode);

        chain
    }

    fn sink(mode: ChannelMode) -> PcmSink {
        PcmSink::new(48_000, 2, chain(mode))
    }

    #[test]
    fn fill_drains_pushed_frames_and_leaves_the_tail() {
        let sink = sink(ChannelMode::Stereo);

        assert_eq!(sink.push(&[0.5, 0.25, 0.5, 0.25, 0.5, 0.25]), 3);

        let mut out = [1.0_f32; 8];

        assert_eq!(sink.fill(&mut out), 3);

        assert_eq!(&out[..6], &[0.5, 0.25, 0.5, 0.25, 0.5, 0.25]);

        assert_eq!(&out[6..], &[1.0, 1.0]);

        assert_eq!(sink.rendered_frames(), 3);

        assert_eq!(sink.latency_frames(), 0);
    }

    #[test]
    fn fill_applies_the_channel_mode() {
        let sink = sink(ChannelMode::Mono);

        assert_eq!(sink.push(&[0.75, 0.25]), 1);

        let mut out = [0.0_f32; 2];

        assert_eq!(sink.fill(&mut out), 1);

        assert!((out[0] - 0.5).abs() < 1e-6, "{out:?}");

        assert!((out[1] - 0.5).abs() < 1e-6, "{out:?}");
    }

    #[test]
    fn push_stops_at_capacity() {
        let sink = sink(ChannelMode::Stereo);

        let capacity = sink.capacity_frames();

        assert_eq!(capacity, 12_000, "250 ms @ 48 kHz");

        let samples = vec![0.1_f32; (capacity + 10) * 2];

        assert_eq!(sink.push(&samples), capacity);

        assert_eq!(sink.latency_frames(), capacity);

        assert_eq!(sink.push(&samples), 0);
    }

    #[test]
    fn partial_frames_are_rejected() {
        let sink = sink(ChannelMode::Stereo);

        assert_eq!(sink.push(&[0.5, 0.5, 0.5]), 1);

        assert_eq!(sink.latency_frames(), 1);
    }

    #[test]
    fn set_eq_swaps_the_chain_without_dropping_audio() {
        let sink = sink(ChannelMode::Stereo);

        sink.push(&[0.75, 0.25]);

        sink.set_eq(chain(ChannelMode::Mono));

        let mut out = [0.0_f32; 2];

        assert_eq!(sink.fill(&mut out), 1);

        assert!((out[0] - 0.5).abs() < 1e-6, "{out:?}");
    }

    #[test]
    fn clear_drops_pending_frames() {
        let sink = sink(ChannelMode::Stereo);

        sink.push(&[0.5, 0.5]);

        sink.clear();

        assert_eq!(sink.latency_frames(), 0);
    }

    #[test]
    fn silent_output_calls_the_render_callback() {
        let player = match PcmPlayer::open_silent(48_000, 2, chain(ChannelMode::Stereo)) {
            Ok(player) => player,

            Err(error) => {
                println!("跳过：静音输出打不开（{error}）");

                return;
            }
        };

        let frames = 4_800_u64;

        assert_eq!(
            player.push(&vec![0.0_f32; frames as usize * 2]),
            frames as usize
        );

        let deadline = std::time::Instant::now() + std::time::Duration::from_millis(1_000);

        while player.rendered_frames() < frames && std::time::Instant::now() < deadline {
            std::thread::sleep(std::time::Duration::from_millis(10));
        }

        assert!(
            player.rendered_frames() >= frames,
            "渲染回调没有取走全部帧：{}",
            player.rendered_frames()
        );

        assert!(player.output().is_pull_mode(), "必须走 on_render 拉模式");
    }
}

//! 媒体解码：把播放地址码流解成交错 `f32` PCM，并折算成语音识别要的 16 kHz 单声道。
//!
//! 对应 TV 的音频抽样点 `TeeAudioProcessor.AudioBufferSink`：Rune 的 `Player` 不暴露
//! 解码后 PCM，所以音频翻译只能用**自解码**路径 —— 本 crate 负责「容器/码流 → PCM」
//! 一段，`pholix-audio` 负责分窗、均衡与字幕累积，`pholix-platform` 负责把 PCM 送进设备。

pub mod adts;
pub mod container;
pub mod hls;
pub mod speech;
pub mod ts;

/// 语音识别（转写/翻译）要求的采样率；TV `SpeechAudioWindows` 同样固定 16 kHz。
pub const SPEECH_RATE: u32 = 16_000;

/// 交错 `f32` PCM。
#[derive(Debug, Clone, PartialEq)]
pub struct Pcm {
    /// 交错样本，范围 [-1.0, 1.0]。
    pub samples: Vec<f32>,
    /// 每秒帧数。
    pub sample_rate: u32,
    /// 每帧样本数，恒 ≥ 1。
    pub channels: u16,
}

impl Pcm {
    /// 总帧数（每帧含 [`Self::channels`] 个样本）。
    #[must_use]
    pub fn frames(&self) -> usize {
        self.samples.len() / usize::from(self.channels.max(1))
    }

    /// 时长（毫秒）；采样率为 0 时返回 0。
    #[must_use]
    pub fn duration_ms(&self) -> u64 {
        if self.sample_rate == 0 {
            return 0;
        }
        u64::try_from(self.frames())
            .unwrap_or(u64::MAX)
            .saturating_mul(1000)
            / u64::from(self.sample_rate)
    }
}

/// 解码失败原因。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DecodeError {
    /// 认不出容器，或没有可用的编解码器。
    Unsupported,
    /// 容器里没有音轨（例如纯视频的 MP4）。
    NoAudioTrack,
    /// 码流损坏，或整个码流没有可解帧。
    Decode,
}

impl std::fmt::Display for DecodeError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Self::Unsupported => "unsupported audio container",
            Self::NoAudioTrack => "no audio track",
            Self::Decode => "corrupt audio stream",
        })
    }
}

impl std::error::Error for DecodeError {}

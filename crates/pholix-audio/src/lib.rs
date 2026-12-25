//! TV `player/effect/audio/` 的宿主侧落地：均衡器 + 声道模式。
//!
//! 频段数学全部来自 [`pholix_playback::audio_effect`]（`Bands`、`applied_levels`、
//! `effective_preamp`），本 crate 只负责把毫贝换算成逐频段 peaking biquad 并逐帧处理
//! 交错 PCM。采样率在 [`EqChain::new`] 时固定，宿主换采样率时重建链。
//!
//! 中置增益（6/8 声道的 `center_gain_available`）留给多声道宿主路径：本链对任意声道数
//! 逐声道过滤，但不额外抬中置。

pub mod caption;
#[cfg(not(target_arch = "wasm32"))]
pub mod realtime;
pub mod vad;
pub mod windows;

use pholix_playback::audio_effect::{Bands, applied_levels, effective_preamp};

/// 声道模式（TV `AudioSetting` 的「立体声/单声道/左/右」）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ChannelMode {
    /// 原样输出。
    Stereo,
    /// 所有声道取平均后写回每个声道。
    Mono,
    /// 左声道复制到所有声道。
    LeftOnly,
    /// 右声道复制到所有声道。
    RightOnly,
}

impl ChannelMode {
    /// TV 设置项的稳定名字，用于持久化。
    #[must_use]
    pub fn name(self) -> &'static str {
        match self {
            Self::Stereo => "stereo",
            Self::Mono => "mono",
            Self::LeftOnly => "left",
            Self::RightOnly => "right",
        }
    }

    /// 解析持久化值；未知值返回 `None`。
    #[must_use]
    pub fn from_name(value: &str) -> Option<Self> {
        match value.trim().to_ascii_lowercase().as_str() {
            "stereo" => Some(Self::Stereo),
            "mono" => Some(Self::Mono),
            "left" => Some(Self::LeftOnly),
            "right" => Some(Self::RightOnly),
            _ => None,
        }
    }
}

/// 单个 peaking biquad 的系数（已按 `a0` 归一化）。
#[derive(Debug, Clone, Copy, Default)]
struct Biquad {
    b0: f32,
    b1: f32,
    b2: f32,
    a1: f32,
    a2: f32,
}

/// 直二型转置状态；每个（频段，声道）一份。
#[derive(Debug, Clone, Copy, Default)]
struct State {
    z1: f32,
    z2: f32,
}

impl Biquad {
    /// RBJ peaking EQ 系数；`gain_db` 为 0 时退化为直通。
    fn peaking(center_hz: f32, gain_db: f32, sample_rate: u32) -> Self {
        const Q: f32 = 1.41;
        let a = 10.0_f32.powf(gain_db / 40.0);
        let w0 = std::f32::consts::TAU * center_hz / sample_rate as f32;
        let (sin, cos) = w0.sin_cos();
        let alpha = sin / (2.0 * Q);
        let a0 = 1.0 + alpha / a;
        Self {
            b0: (1.0 + alpha * a) / a0,
            b1: (-2.0 * cos) / a0,
            b2: (1.0 - alpha * a) / a0,
            a1: (-2.0 * cos) / a0,
            a2: (1.0 - alpha / a) / a0,
        }
    }

    fn run(&self, state: &mut State, input: f32) -> f32 {
        let output = self.b0 * input + state.z1;
        state.z1 = self.b1 * input - self.a1 * output + state.z2;
        state.z2 = self.b2 * input - self.a2 * output;
        output
    }
}

/// 均衡器 + 声道模式链；逐帧处理交错 PCM。
#[derive(Debug, Clone)]
pub struct EqChain {
    bands: Bands,
    preset: i32,
    custom: Vec<i16>,
    dialogue: i32,
    requested_preamp: i32,
    preamp: i32,
    mode: ChannelMode,
    sample_rate: u32,
    channels: u16,
    levels: Vec<i16>,
    gain: f32,
    filters: Vec<Biquad>,
    states: Vec<State>,
}

impl EqChain {
    /// 绑定采样率、声道数与频段表；采样率为 0 时按 48 kHz 处理。
    #[must_use]
    pub fn new(sample_rate: u32, channels: u16, bands: Bands) -> Self {
        let mut chain = Self {
            bands,
            preset: 0,
            custom: Vec::new(),
            dialogue: 0,
            requested_preamp: 0,
            preamp: 0,
            mode: ChannelMode::Stereo,
            sample_rate: sample_rate.max(1),
            channels,
            levels: Vec::new(),
            gain: 1.0,
            filters: Vec::new(),
            states: Vec::new(),
        };
        chain.rebuild();
        chain
    }

    /// TV `AudioEffectConfig`：预设、自定义频段、预放与声道模式。
    ///
    /// `levels` 只在预设为自定义（`PRESET_CUSTOM`）且长度等于频段数时采用。
    pub fn set_from_settings(
        &mut self,
        preset: i32,
        levels: &[i16],
        preamp: i32,
        mode: ChannelMode,
    ) {
        self.preset = preset;
        self.custom = levels.to_vec();
        self.requested_preamp = preamp;
        self.mode = mode;
        self.rebuild();
    }

    /// 对话增强（0..=100）；改变后重新计算频段电平。
    pub fn set_dialogue(&mut self, dialogue: i32) {
        self.dialogue = dialogue;
        self.rebuild();
    }

    /// 当前生效的逐频段电平（毫贝），已叠加对话增强并夹到频段范围。
    #[must_use]
    pub fn levels(&self) -> &[i16] {
        &self.levels
    }

    /// 当前生效的预放（毫贝），已减去最大频段增益。
    #[must_use]
    pub fn preamp(&self) -> i32 {
        self.preamp
    }

    /// 当前声道模式。
    #[must_use]
    pub fn channel_mode(&self) -> ChannelMode {
        self.mode
    }

    /// 原地处理交错 PCM；不足一帧的尾部样本保持原样。
    pub fn process(&mut self, samples: &mut [f32]) {
        let channels = usize::from(self.channels);
        if channels == 0 || samples.len() < channels {
            return;
        }
        let frames = samples.len() / channels;
        for frame in samples[..frames * channels].chunks_exact_mut(channels) {
            self.process_frame(frame);
        }
    }

    fn process_frame(&mut self, frame: &mut [f32]) {
        let channels = frame.len();
        for (band, filter) in self.filters.iter().enumerate() {
            for (channel, sample) in frame.iter_mut().enumerate() {
                let state = &mut self.states[band * channels + channel];
                *sample = filter.run(state, *sample);
            }
        }
        if self.gain != 1.0 {
            for sample in frame.iter_mut() {
                *sample *= self.gain;
            }
        }
        apply_mode(self.mode, frame);
        for sample in frame.iter_mut() {
            *sample = sample.clamp(-1.0, 1.0);
        }
    }

    fn rebuild(&mut self) {
        let custom = (!self.custom.is_empty()).then_some(self.custom.as_slice());
        self.levels = applied_levels(
            self.preset,
            custom,
            &self.bands,
            self.preset != pholix_playback::audio_effect::PRESET_OFF,
            self.dialogue,
        );
        self.preamp = effective_preamp(&self.levels, self.requested_preamp);
        self.gain = 10.0_f32.powf(self.preamp as f32 / 2000.0);
        self.filters = self
            .levels
            .iter()
            .enumerate()
            .filter_map(|(index, level)| {
                let center = self.bands.center_frequency(index)? as f32 / 1000.0;
                (center > 0.0 && center < self.sample_rate as f32 / 2.0)
                    .then(|| Biquad::peaking(center, f32::from(*level) / 100.0, self.sample_rate))
            })
            .collect();
        let states = usize::from(self.channels) * self.filters.len();
        self.states = vec![State::default(); states];
    }
}

/// 声道模式：单声道取平均，左右模式复制指定声道。
fn apply_mode(mode: ChannelMode, frame: &mut [f32]) {
    match mode {
        ChannelMode::Stereo => {}
        ChannelMode::Mono => {
            let mean = frame.iter().sum::<f32>() / frame.len() as f32;
            frame.fill(mean);
        }
        ChannelMode::LeftOnly => {
            if let Some(left) = frame.first().copied() {
                frame.fill(left);
            }
        }
        ChannelMode::RightOnly => {
            let right = frame.get(1).or_else(|| frame.first()).copied();
            if let Some(right) = right {
                frame.fill(right);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, reason = "测试断言用 unwrap 失败即失败")]

    use super::*;
    use pholix_playback::audio_effect::{Bands, PRESET_BASS, PRESET_OFF, effective_preamp};

    const RATE: u32 = 48_000;
    const CHANNELS: usize = 2;

    fn chain(preset: i32, mode: ChannelMode) -> EqChain {
        let mut chain = EqChain::new(RATE, CHANNELS as u16, Bands::standard());
        chain.set_from_settings(preset, &[], 0, mode);
        chain
    }

    fn stereo_sine(hz: f32, seconds: f32, amplitude: f32) -> Vec<f32> {
        let frames = (RATE as f32 * seconds) as usize;
        let mut samples = Vec::with_capacity(frames * CHANNELS);
        for frame in 0..frames {
            let phase = std::f32::consts::TAU * hz * frame as f32 / RATE as f32;
            let value = amplitude * phase.sin();
            for _ in 0..CHANNELS {
                samples.push(value);
            }
        }
        samples
    }

    fn rms(samples: &[f32]) -> f32 {
        let sum: f32 = samples.iter().map(|value| value * value).sum();
        (sum / samples.len() as f32).sqrt()
    }

    #[test]
    fn mono_mixes_both_channels() {
        let mut chain = chain(PRESET_OFF, ChannelMode::Mono);
        let mut samples = Vec::new();
        for _ in 0..256 {
            samples.push(0.75);
            samples.push(0.25);
        }
        chain.process(&mut samples);
        for frame in samples.as_chunks::<CHANNELS>().0 {
            assert!((frame[0] - 0.5).abs() < 1e-6, "{frame:?}");
            assert!((frame[0] - frame[1]).abs() < 1e-6, "{frame:?}");
        }
    }

    #[test]
    fn left_only_copies_the_left_channel() {
        let mut chain = chain(PRESET_OFF, ChannelMode::LeftOnly);
        let mut samples = Vec::new();
        for _ in 0..256 {
            samples.push(0.5);
            samples.push(-0.25);
        }
        chain.process(&mut samples);
        for frame in samples.as_chunks::<CHANNELS>().0 {
            assert!((frame[0] - 0.5).abs() < 1e-6, "{frame:?}");
            assert!((frame[1] - 0.5).abs() < 1e-6, "{frame:?}");
        }
    }

    #[test]
    fn right_only_copies_the_right_channel() {
        let mut chain = chain(PRESET_OFF, ChannelMode::RightOnly);
        let mut samples = vec![0.5, -0.25];
        chain.process(&mut samples);
        assert!((samples[0] + 0.25).abs() < 1e-6, "{samples:?}");
        assert!((samples[1] + 0.25).abs() < 1e-6, "{samples:?}");
    }

    #[test]
    fn single_band_gain_matches_its_level() {
        let bands = Bands::standard();
        let mut custom = vec![0_i16; bands.count()];
        custom[5] = 600;
        let mut shaped = EqChain::new(RATE, CHANNELS as u16, bands.clone());
        shaped.set_from_settings(
            pholix_playback::audio_effect::PRESET_CUSTOM,
            &custom,
            0,
            ChannelMode::Stereo,
        );
        assert_eq!(shaped.preamp(), -600, "预放要吃掉最大频段增益");
        let mut output = stereo_sine(1_000.0, 1.0, 0.5);
        let mut baseline = output.clone();
        shaped.process(&mut output);
        let mut flat = chain(PRESET_OFF, ChannelMode::Stereo);
        flat.process(&mut baseline);
        let measured = 20.0 * (rms(&output) / rms(&baseline)).log10();
        let expected = f32::from(shaped.levels()[5] + shaped.preamp() as i16) / 100.0;
        assert!(
            (measured - expected).abs() <= 1.0,
            "1 kHz: measured {measured} dB vs expected {expected} dB"
        );
    }

    #[test]
    fn dialogue_recomputes_without_double_counting_preamp() {
        let mut chain = EqChain::new(RATE, CHANNELS as u16, Bands::standard());
        chain.set_from_settings(PRESET_BASS, &[], 0, ChannelMode::Stereo);
        assert_eq!(chain.preamp(), -600);
        chain.set_dialogue(100);
        assert_eq!(chain.preamp(), effective_preamp(chain.levels(), 0));
    }

    #[test]
    fn preamp_keeps_headroom() {
        let mut chain = chain(PRESET_BASS, ChannelMode::Stereo);
        let mut samples = stereo_sine(64.0, 2.0, 1.0);
        chain.process(&mut samples);
        let peak = samples
            .iter()
            .fold(0.0_f32, |peak, value| peak.max(value.abs()));
        assert!(peak <= 1.0, "peak {peak} exceeds full scale");
    }

    #[test]
    fn tail_shorter_than_a_frame_is_untouched() {
        let mut chain = chain(PRESET_BASS, ChannelMode::Stereo);
        let mut samples = vec![0.5, 0.25, 0.125];
        chain.process(&mut samples);
        assert!((samples[2] - 0.125).abs() < 1e-6, "{samples:?}");
    }

    #[test]
    fn channel_mode_names_round_trip() {
        for mode in [
            ChannelMode::Stereo,
            ChannelMode::Mono,
            ChannelMode::LeftOnly,
            ChannelMode::RightOnly,
        ] {
            assert_eq!(ChannelMode::from_name(mode.name()), Some(mode));
        }
        assert_eq!(ChannelMode::from_name("surround"), None);
    }

    #[test]
    fn off_preset_with_flat_bands_is_unity() {
        let mut chain = chain(PRESET_OFF, ChannelMode::Stereo);
        let mut samples = stereo_sine(1_000.0, 0.25, 0.25);
        let expected = samples.clone();
        chain.process(&mut samples);
        for (actual, expected) in samples.iter().zip(&expected) {
            assert!((actual - expected).abs() < 1e-6, "{actual} vs {expected}");
        }
    }
}

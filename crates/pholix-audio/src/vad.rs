//! 语音分帧与概率打分。
//!
//! TV 用 Silero ONNX 模型给出逐帧语音概率（`SpeechDetector`）；这里把「打分」抽象成
//! [`Scorer`]，默认实现是零依赖的能量 VAD，模型版（`tract` 加载 ONNX）作为另一种
//! `Scorer` 接入，不改变分窗逻辑。

/// 分帧样本数：32 ms @ 16 kHz，与 TV `SileroRuntime.FRAME_SAMPLES` 一致。
pub const FRAME_SAMPLES: usize = 512;

/// 采样率（单声道 16 bit）。
pub const SAMPLE_RATE: u32 = 16_000;

/// 语音概率打分器：每帧返回 0..=1 的置信度。
pub trait Scorer {
    /// 给一帧样本打分；`frame` 长度可能不足 [`FRAME_SAMPLES`]（仅最后一帧）。
    fn score(&mut self, frame: &[i16]) -> f32;
}

/// 能量 VAD：把帧的 RMS 映射成 0..=1 的伪概率。
///
/// `floor` 是静音底噪阈值（RMS），低于它直接判 0；`ceiling` 是满幅语音，高于它判 1。
#[derive(Debug, Clone, Copy)]
pub struct EnergyVad {
    floor: f32,
    ceiling: f32,
}

impl Default for EnergyVad {
    fn default() -> Self {
        Self {
            floor: 120.0,
            ceiling: 4_000.0,
        }
    }
}

impl EnergyVad {
    /// 用明确的底噪/满幅阈值构造；`ceiling <= floor` 视为配置错误并夹紧。
    pub fn new(floor: f32, ceiling: f32) -> Self {
        Self {
            floor,
            ceiling: ceiling.max(floor + 1.0),
        }
    }
}

impl Scorer for EnergyVad {
    fn score(&mut self, frame: &[i16]) -> f32 {
        if frame.is_empty() {
            return 0.0;
        }
        let sum = frame
            .iter()
            .map(|sample| f64::from(*sample).powi(2))
            .sum::<f64>();
        let rms = (sum / frame.len() as f64).sqrt() as f32;
        if rms <= self.floor {
            return 0.0;
        }
        ((rms - self.floor) / (self.ceiling - self.floor)).clamp(0.0, 1.0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tone(amplitude: i16, len: usize) -> Vec<i16> {
        (0..len)
            .map(|index| {
                let phase = (index % 32) as f32 / 32.0 * std::f32::consts::TAU;
                (phase.sin() * f32::from(amplitude)) as i16
            })
            .collect()
    }

    #[test]
    fn silent_frames_score_zero() {
        let mut vad = EnergyVad::default();
        assert_eq!(vad.score(&[0; FRAME_SAMPLES]), 0.0);
    }

    #[test]
    fn loud_frames_score_one() {
        let mut vad = EnergyVad::default();
        let frame = tone(20_000, FRAME_SAMPLES);
        assert_eq!(vad.score(&frame), 1.0, "满幅语音应判 1");
    }

    #[test]
    fn scaled_energy_lands_in_between() {
        let mut vad = EnergyVad::default();
        let frame = tone(400, FRAME_SAMPLES);
        let score = vad.score(&frame);
        assert!(
            (0.01..0.9).contains(&score),
            "中等音量应落在开区间：{score}"
        );
    }

    #[test]
    fn inverted_thresholds_are_clamped() {
        let mut vad = EnergyVad::new(500.0, 100.0);
        let quiet = vad.score(&tone(600, FRAME_SAMPLES));
        assert_eq!(quiet, 0.0, "夹紧后底噪以下的帧仍是 0");
        assert_eq!(vad.score(&tone(30_000, FRAME_SAMPLES)), 1.0);
    }
}

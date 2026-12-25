//! 语音 PCM 折算：多声道混单、线性插值重采样到 16 kHz、转 i16。

use crate::{Pcm, SPEECH_RATE};

/// 混成单声道（各声道取算术均值）。
#[must_use]
pub fn mono(pcm: &Pcm) -> Vec<f32> {
    let channels = usize::from(pcm.channels.max(1));
    if channels == 1 {
        return pcm.samples.clone();
    }
    let divisor = channels as f32;
    pcm.samples
        .chunks_exact(channels)
        .map(|frame| frame.iter().sum::<f32>() / divisor)
        .collect()
}

/// 线性插值重采样；`from == to` 时原样返回。
///
/// 语音识别只关心 8 kHz 带宽内的音素，线性插值足够；音乐场景不经过这里。
#[must_use]
pub fn resample(samples: &[f32], from: u32, to: u32) -> Vec<f32> {
    if from == 0 || to == 0 || from == to || samples.is_empty() {
        return samples.to_vec();
    }
    let ratio = f64::from(from) / f64::from(to);
    let out_len = ((samples.len() as f64) / ratio).round() as usize;
    let last = samples.len() - 1;
    let mut out = Vec::with_capacity(out_len);
    for index in 0..out_len {
        let position = index as f64 * ratio;
        let left = position.floor() as usize;
        if left >= last {
            out.push(samples[last]);
            continue;
        }
        let weight = (position - left as f64) as f32;
        out.push(samples[left] * (1.0 - weight) + samples[left + 1] * weight);
    }
    out
}

/// 把解码后的 PCM 折算成语音识别要的 16 kHz 单声道 `i16`。
#[must_use]
pub fn to_speech_pcm(pcm: &Pcm) -> Vec<i16> {
    to_pcm16(pcm, SPEECH_RATE)
}

/// 折算成指定采样率的单声道 `i16`；实时翻译要 24 kHz，故不写死 16 kHz。
///
/// 采样率为 0（码流缺信息）时按原样处理：单声道混音后不做重采样。
#[must_use]
pub fn to_pcm16(pcm: &Pcm, rate: u32) -> Vec<i16> {
    let mono = mono(pcm);
    let samples = if pcm.sample_rate == 0 {
        mono
    } else {
        resample(&mono, pcm.sample_rate, rate)
    };
    samples.into_iter().map(to_i16).collect()
}

/// 满量程乘加后夹到 `i16` 范围；超出 [-1, 1] 的输入按满量程截断（解码器的越界残差）。
fn to_i16(sample: f32) -> i16 {
    let scaled = (sample * f32::from(i16::MAX)).round();
    scaled.clamp(f32::from(i16::MIN), f32::from(i16::MAX)) as i16
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, reason = "测试断言用 unwrap 失败即失败")]

    use super::*;

    fn pcm(samples: Vec<f32>, sample_rate: u32, channels: u16) -> Pcm {
        Pcm {
            samples,
            sample_rate,
            channels,
        }
    }

    #[test]
    fn resample_keeps_duration_within_one_frame() {
        let input = vec![0.25_f32; 22_050];
        let out = resample(&input, 22_050, SPEECH_RATE);
        let expected = 16_000;
        assert!(
            out.len().abs_diff(expected) <= 1,
            "重采样长度 {} 应接近 {expected}",
            out.len()
        );
        assert!(out.iter().all(|sample| (sample - 0.25).abs() < 1e-4));
    }

    #[test]
    fn resample_is_identity_at_the_same_rate() {
        let input: Vec<f32> = (0..100).map(|index| index as f32 / 100.0).collect();
        assert_eq!(resample(&input, 16_000, 16_000), input);
    }

    #[test]
    fn mono_averages_channels() {
        let stereo = pcm(vec![1.0, -1.0, 0.4, 0.2], 48_000, 2);
        let folded = mono(&stereo);
        assert_eq!(folded.len(), 2, "每帧应折成一个样本");
        assert!((folded[0]).abs() < 1e-6, "反相声道抵消为 0");
        assert!((folded[1] - 0.3).abs() < 1e-6, "(0.4+0.2)/2 应约为 0.3");
        let single = pcm(vec![0.1, 0.2], 48_000, 1);
        assert_eq!(mono(&single), single.samples, "单声道不该被改写");
    }

    #[test]
    fn speech_pcm_is_16k_mono_i16_with_full_scale_mapping() {
        let input = pcm(vec![0.5, -0.5, 2.0, -2.0], SPEECH_RATE, 1);
        let speech = to_speech_pcm(&input);
        assert_eq!(speech.len(), 4, "同采样率时长度不变");
        assert_eq!(speech[0], 16_384, "0.5 应为满量程一半");
        assert_eq!(speech[1], -16_384);
        assert_eq!(speech[2], i16::MAX, "超界按满量程截断");
        assert_eq!(speech[3], i16::MIN);
    }

    #[test]
    fn speech_pcm_folds_stereo_and_resamples() {
        let input = pcm(vec![0.0; 96_000], 48_000, 2);
        let speech = to_speech_pcm(&input);
        // 96 000 个交错样本 = 48 000 帧 = 1 秒 → 16 kHz 下 16 000 个样本。
        let expected = 16_000;
        assert!(
            speech.len().abs_diff(expected) <= 1,
            "{} != {expected}",
            speech.len()
        );
        assert!(speech.iter().all(|&sample| sample == 0));
    }
}

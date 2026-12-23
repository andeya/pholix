//! TV `player/effect/audio/` 与 `setting/AudioSetting.java` 的纯参数计算。
//!
//! 复刻 `AudioEffectPreset`、`AudioEffectBands`、`AudioPresetLevels` 以及
//! `AudioSetting` 的对话增强/增益/预放计算；实际音频处理与通道模式由平台层负责。

/// TV `AudioEffectPreset` 常量。
pub const PRESET_OFF: i32 = 0;
pub const PRESET_NATURAL: i32 = 1;
pub const PRESET_VOCAL: i32 = 2;
pub const PRESET_CINEMA: i32 = 3;
pub const PRESET_BASS: i32 = 4;
pub const PRESET_TREBLE: i32 = 5;
pub const PRESET_POP: i32 = 6;
pub const PRESET_ROCK: i32 = 7;
pub const PRESET_DANCE: i32 = 8;
pub const PRESET_ELECTRONIC: i32 = 9;
pub const PRESET_HIPHOP: i32 = 10;
pub const PRESET_JAZZ: i32 = 11;
pub const PRESET_CLASSICAL: i32 = 12;
pub const PRESET_CUSTOM: i32 = 13;

/// TV `AudioSetting` 的滑块边界。
pub const MIN_STABILITY: i32 = 0;
pub const MAX_STABILITY: i32 = 100;
pub const MIN_DIALOGUE: i32 = 0;
pub const MAX_DIALOGUE: i32 = 100;
pub const MIN_BOOST: i32 = 0;
pub const MAX_BOOST: i32 = 2000;
pub const MIN_PREAMP: i32 = -1200;
pub const MAX_PREAMP: i32 = 0;
pub const MIN_CENTER_GAIN: i32 = 0;
pub const MAX_CENTER_GAIN: i32 = 1200;
pub const MIN_BALANCE: i32 = -100;
pub const MAX_BALANCE: i32 = 100;

/// TV `AudioEffectPreset.clamp`。
#[must_use]
pub fn clamp_preset(preset: i32) -> i32 {
    preset.clamp(PRESET_OFF, PRESET_CUSTOM)
}

/// TV `AudioEffectBands`：均衡器频段与电平范围。
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Bands {
    min_level: i16,
    max_level: i16,
    center_frequencies: Vec<i32>,
}

impl Bands {
    /// TV `AudioEffectBands.EMPTY`。
    #[must_use]
    pub fn empty() -> Self {
        Self {
            min_level: 0,
            max_level: 0,
            center_frequencies: Vec::new(),
        }
    }

    /// TV `AudioEffectBands.STANDARD`（10 段，-1200..1200 毫贝）。
    #[must_use]
    pub fn standard() -> Self {
        Self {
            min_level: -1200,
            max_level: 1200,
            center_frequencies: vec![
                32_000, 64_000, 125_000, 250_000, 500_000, 1_000_000, 2_000_000, 4_000_000,
                8_000_000, 16_000_000,
            ],
        }
    }

    #[must_use]
    pub fn new(min_level: i16, max_level: i16, center_frequencies: Vec<i32>) -> Self {
        Self {
            min_level,
            max_level,
            center_frequencies,
        }
    }

    /// 无频段或范围非法（`min >= max`）时视为空。
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.center_frequencies.is_empty() || self.min_level >= self.max_level
    }

    #[must_use]
    pub fn count(&self) -> usize {
        self.center_frequencies.len()
    }

    #[must_use]
    pub fn min_level(&self) -> i16 {
        self.min_level
    }

    #[must_use]
    pub fn max_level(&self) -> i16 {
        self.max_level
    }

    /// 中心频率（毫赫兹）；越界返回 `None`。
    #[must_use]
    pub fn center_frequency(&self, index: usize) -> Option<i32> {
        self.center_frequencies.get(index).copied()
    }

    /// 夹到 `[min_level, max_level]`。
    #[must_use]
    pub fn clamp(&self, level: i32) -> i16 {
        level.clamp(i32::from(self.min_level), i32::from(self.max_level)) as i16
    }

    /// 夹到范围后按 `step_size` 取整（`step_size <= 0` 只夹取）。
    #[must_use]
    pub fn snap_to_step(&self, level: i32, step_size: i32) -> i16 {
        let clamped = i32::from(self.clamp(level));
        if step_size <= 0 {
            return clamped as i16;
        }
        let steps =
            ((clamped - i32::from(self.min_level)) as f32 / step_size as f32).round() as i32;
        self.clamp(i32::from(self.min_level) + steps * step_size)
    }
}

/// TV `AudioPresetLevels.gainFor`：按频率（Hz）取预设增益（毫贝）。
#[must_use]
pub fn gain_for(preset: i32, hz: i32) -> i32 {
    match clamp_preset(preset) {
        PRESET_NATURAL => natural(hz),
        PRESET_VOCAL => vocal(hz),
        PRESET_CINEMA => cinema(hz),
        PRESET_BASS => bass(hz),
        PRESET_TREBLE => treble(hz),
        PRESET_POP => pop(hz),
        PRESET_ROCK => rock(hz),
        PRESET_DANCE => dance(hz),
        PRESET_ELECTRONIC => electronic(hz),
        PRESET_HIPHOP => hiphop(hz),
        PRESET_JAZZ => jazz(hz),
        PRESET_CLASSICAL => classical(hz),
        _ => 0,
    }
}

/// TV `AudioPresetLevels.of`：逐频段生成预设电平并夹到频段范围。
#[must_use]
pub fn preset_levels(preset: i32, bands: &Bands) -> Vec<i16> {
    bands
        .center_frequencies
        .iter()
        .map(|frequency| bands.clamp(gain_for(preset, frequency / 1000)))
        .collect()
}

/// TV `AudioSetting.getDialogueLevel`：按频段频率计算对话增强（毫贝）。
///
/// `dialogue` 先夹到 `[MIN_DIALOGUE, MAX_DIALOGUE]`；频率 `<= 0` 或增强为 0 时返回 0。
#[must_use]
pub fn dialogue_level(milli_hz: i32, dialogue: i32) -> f32 {
    let dialogue = dialogue.clamp(MIN_DIALOGUE, MAX_DIALOGUE);
    if dialogue == 0 {
        return 0.0;
    }
    let hz = milli_hz / 1000;
    if hz <= 0 {
        return 0.0;
    }
    if hz < 180 {
        return -180.0 * dialogue as f32 / MAX_DIALOGUE as f32;
    }
    if hz < 500 {
        return -80.0 * dialogue as f32 / MAX_DIALOGUE as f32;
    }
    let octaves = (hz as f64 / 2500.0).ln().abs() / 2.0_f64.ln();
    let weight = (1.0 - octaves / 2.0).max(0.0);
    (weight * 650.0 * dialogue as f64 / f64::from(MAX_DIALOGUE)) as f32
}

/// TV `AudioSetting.getAppliedLevels`：按预设/自定义电平叠加对话增强并夹取。
///
/// `enabled` 为假时从 OFF（全零）开始；`preset == CUSTOM` 时仅在 `custom`
/// 长度等于频段数时采用其值（否则保持 OFF 电平）。自定义值逐项夹到频段范围。
#[must_use]
pub fn applied_levels(
    preset: i32,
    custom: Option<&[i16]>,
    bands: &Bands,
    enabled: bool,
    dialogue: i32,
) -> Vec<i16> {
    let mut levels = if enabled {
        if clamp_preset(preset) == PRESET_CUSTOM {
            let mut levels = preset_levels(PRESET_OFF, bands);
            if let Some(custom) = custom.filter(|values| values.len() == bands.count()) {
                for (level, value) in levels.iter_mut().zip(custom) {
                    *level = bands.clamp(i32::from(*value));
                }
            }
            levels
        } else {
            preset_levels(preset, bands)
        }
    } else {
        preset_levels(PRESET_OFF, bands)
    };
    for (index, level) in levels.iter_mut().enumerate() {
        let frequency = bands.center_frequency(index).unwrap_or(0);
        let value = f32::from(*level) + dialogue_level(frequency, dialogue);
        *level = bands.clamp(java_round(value));
    }
    levels
}

/// TV `AudioEffectConfig.getEffectivePreamp`：预放夹取后减去最大频段增益。
#[must_use]
pub fn effective_preamp(levels: &[i16], preamp: i32) -> i32 {
    let preamp = preamp.clamp(MIN_PREAMP, MAX_PREAMP);
    let max_level = levels.iter().copied().max().unwrap_or(0).max(0);
    preamp - i32::from(max_level)
}

/// TV `AudioEffectConfig.isCenterGainAvailable`（6/8 声道）。
#[must_use]
pub fn center_gain_available(channel_count: i32) -> bool {
    matches!(channel_count, 6 | 8)
}

/// Java `Math.round(float)`：`floor(value + 0.5)`。
fn java_round(value: f32) -> i32 {
    (value + 0.5).floor() as i32
}

fn natural(hz: i32) -> i32 {
    if hz < 160 {
        80
    } else if hz < 500 {
        40
    } else if hz < 2000 {
        0
    } else if hz < 6000 {
        80
    } else {
        60
    }
}

fn pop(hz: i32) -> i32 {
    if hz < 160 {
        260
    } else if hz < 500 {
        100
    } else if hz < 2000 {
        80
    } else if hz < 6000 {
        280
    } else {
        220
    }
}

fn rock(hz: i32) -> i32 {
    if hz < 160 {
        380
    } else if hz < 600 {
        140
    } else if hz < 2500 {
        60
    } else if hz < 7000 {
        340
    } else {
        260
    }
}

fn classical(hz: i32) -> i32 {
    if hz < 160 {
        40
    } else if hz < 800 {
        100
    } else if hz < 3000 {
        140
    } else if hz < 9000 {
        220
    } else {
        100
    }
}

fn cinema(hz: i32) -> i32 {
    if hz < 120 {
        460
    } else if hz < 500 {
        220
    } else if hz < 2500 {
        -80
    } else if hz < 7000 {
        180
    } else {
        300
    }
}

fn vocal(hz: i32) -> i32 {
    if hz < 160 {
        -180
    } else if hz < 600 {
        -80
    } else if hz < 1500 {
        140
    } else if hz < 5000 {
        340
    } else {
        100
    }
}

fn bass(hz: i32) -> i32 {
    if hz < 120 {
        600
    } else if hz < 300 {
        460
    } else if hz < 700 {
        180
    } else if hz < 2500 {
        -120
    } else {
        -40
    }
}

fn jazz(hz: i32) -> i32 {
    if hz < 120 {
        140
    } else if hz < 500 {
        160
    } else if hz < 1800 {
        120
    } else if hz < 6000 {
        260
    } else {
        140
    }
}

fn dance(hz: i32) -> i32 {
    if hz < 120 {
        560
    } else if hz < 300 {
        400
    } else if hz < 1200 {
        -160
    } else if hz < 5000 {
        220
    } else {
        400
    }
}

fn electronic(hz: i32) -> i32 {
    if hz < 120 {
        440
    } else if hz < 500 {
        140
    } else if hz < 2200 {
        -120
    } else if hz < 7000 {
        280
    } else {
        520
    }
}

fn hiphop(hz: i32) -> i32 {
    if hz < 120 {
        600
    } else if hz < 500 {
        340
    } else if hz < 2000 {
        -100
    } else if hz < 6000 {
        120
    } else {
        220
    }
}

fn treble(hz: i32) -> i32 {
    if hz < 160 {
        -180
    } else if hz < 700 {
        -80
    } else if hz < 2200 {
        60
    } else if hz < 7000 {
        340
    } else {
        520
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, reason = "测试断言用 unwrap 失败即失败")]

    use super::*;

    #[test]
    fn bands_clamp_snap_and_presets_match_tv() {
        let standard = Bands::standard();
        assert!(!standard.is_empty());
        assert_eq!(standard.count(), 10);
        assert_eq!(standard.min_level(), -1200);
        assert_eq!(standard.max_level(), 1200);
        assert_eq!(standard.center_frequency(0), Some(32_000));
        assert_eq!(standard.center_frequency(9), Some(16_000_000));
        assert_eq!(standard.center_frequency(10), None);
        assert!(Bands::empty().is_empty());
        assert_eq!(Bands::empty().count(), 0);
        assert!(Bands::new(0, 0, vec![1_000]).is_empty());
        assert!(Bands::new(10, 5, vec![1_000]).is_empty());

        assert_eq!(standard.clamp(-2_000), -1200);
        assert_eq!(standard.clamp(2_000), 1200);
        assert_eq!(standard.clamp(300), 300);
        assert_eq!(standard.snap_to_step(250, 50), 250);
        assert_eq!(standard.snap_to_step(260, 50), 250);
        assert_eq!(standard.snap_to_step(275, 50), 300);
        assert_eq!(standard.snap_to_step(9_999, 50), 1200);
        assert_eq!(standard.snap_to_step(-9_999, 50), -1200);
        assert_eq!(standard.snap_to_step(260, 0), 260);

        assert_eq!(clamp_preset(-1), PRESET_OFF);
        assert_eq!(clamp_preset(14), PRESET_CUSTOM);
        assert_eq!(clamp_preset(5), PRESET_TREBLE);

        let expected: [&[i16]; 14] = [
            &[0, 0, 0, 0, 0, 0, 0, 0, 0, 0],
            &[80, 80, 80, 40, 0, 0, 80, 80, 60, 60],
            &[-180, -180, -180, -80, -80, 140, 340, 340, 100, 100],
            &[460, 460, 220, 220, -80, -80, -80, 180, 300, 300],
            &[600, 600, 460, 460, 180, -120, -120, -40, -40, -40],
            &[-180, -180, -180, -80, -80, 60, 60, 340, 520, 520],
            &[260, 260, 260, 100, 80, 80, 280, 280, 220, 220],
            &[380, 380, 380, 140, 140, 60, 60, 340, 260, 260],
            &[560, 560, 400, 400, -160, -160, 220, 220, 400, 400],
            &[440, 440, 140, 140, -120, -120, -120, 280, 520, 520],
            &[600, 600, 340, 340, -100, -100, 120, 120, 220, 220],
            &[140, 140, 160, 160, 120, 120, 260, 260, 140, 140],
            &[40, 40, 40, 100, 100, 140, 140, 220, 220, 100],
            &[0, 0, 0, 0, 0, 0, 0, 0, 0, 0],
        ];
        for (preset, levels) in expected.iter().enumerate() {
            assert_eq!(preset_levels(preset as i32, &standard), *levels);
        }
        assert!(preset_levels(PRESET_BASS, &Bands::empty()).is_empty());
        let narrow = Bands::new(-300, 300, vec![100_000]);
        assert_eq!(preset_levels(PRESET_BASS, &narrow), [300]);
        assert_eq!(preset_levels(PRESET_VOCAL, &narrow), [-180]);
        assert_eq!(gain_for(PRESET_BASS, 100), 600);
        assert_eq!(gain_for(PRESET_BASS, 2_500), -40);
    }

    #[test]
    fn dialogue_and_applied_levels_match_tv() {
        assert_eq!(dialogue_level(0, 50), 0.0);
        assert_eq!(dialogue_level(179_000, 100), -180.0);
        assert_eq!(dialogue_level(499_000, 50), -40.0);
        assert_eq!(dialogue_level(2_500_000, 100), 650.0);
        assert_eq!(dialogue_level(1_250_000, 100), 325.0);
        assert_eq!(dialogue_level(10_000_000, 100), 0.0);
        assert_eq!(dialogue_level(179_000, 0), 0.0);
        assert_eq!(dialogue_level(179_000, -5), 0.0);
        assert_eq!(dialogue_level(179_000, 500), -180.0);

        let standard = Bands::standard();
        assert_eq!(
            applied_levels(PRESET_NATURAL, None, &standard, true, 0),
            [80, 80, 80, 40, 0, 0, 80, 80, 60, 60]
        );
        assert_eq!(
            applied_levels(PRESET_BASS, None, &standard, false, 0),
            [0; 10]
        );

        let bands = Bands::new(-1200, 1200, vec![100_000, 2_500_000, 10_000_000]);
        assert_eq!(
            applied_levels(PRESET_OFF, None, &bands, false, 100),
            [-180, 650, 0]
        );
        assert_eq!(
            applied_levels(PRESET_OFF, None, &bands, false, 50),
            [-90, 325, 0]
        );

        let custom = [-2_000, 300, 0, 0, 0, 0, 0, 0, 0, 0];
        assert_eq!(
            applied_levels(PRESET_CUSTOM, Some(&custom), &standard, true, 0),
            [-1200, 300, 0, 0, 0, 0, 0, 0, 0, 0]
        );
        assert_eq!(
            applied_levels(PRESET_CUSTOM, Some(&[100, 100]), &standard, true, 0),
            [0; 10]
        );
        assert_eq!(
            applied_levels(PRESET_CUSTOM, Some(&custom), &standard, false, 0),
            [0; 10]
        );

        assert_eq!(effective_preamp(&[100, 200, -50], -600), -800);
        assert_eq!(effective_preamp(&[-100, -200], -600), -600);
        assert_eq!(effective_preamp(&[], 100), 0);
        assert_eq!(effective_preamp(&[], -2_000), -1200);

        assert!(!center_gain_available(2));
        assert!(!center_gain_available(1));
        assert!(center_gain_available(6));
        assert!(center_gain_available(8));
    }
}

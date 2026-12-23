//! 视频画面特效预设与参数（TV `player/effect/video/{VideoEffectPreset,VideoEffectProfile}`）。
//!
//! TV 通过 Media3 `VideoAdjustment` 把参数交给播放器；这里只移植纯参数计算，
//! 应用层是否能把参数应用到 Rune `Player` 由平台能力决定。

/// 预设编号；与 TV `VideoEffectPreset` 常量一致。
pub const PRESET_OFF: i32 = 0;
pub const PRESET_NATURAL: i32 = 1;
pub const PRESET_VIVID: i32 = 2;
pub const PRESET_CLEAR: i32 = 3;
pub const PRESET_BRIGHT: i32 = 4;
pub const PRESET_CINEMA: i32 = 5;
pub const PRESET_SOFT: i32 = 6;
pub const PRESET_WARM: i32 = 7;
pub const PRESET_COOL: i32 = 8;
pub const PRESET_COMFORT: i32 = 9;
pub const PRESET_ANIME: i32 = 10;
pub const PRESET_SPORT: i32 = 11;
pub const PRESET_GAME: i32 = 12;
pub const PRESET_CUSTOM: i32 = 13;

const DEFAULT_THRESHOLD: f32 = 0.03;

/// TV `VideoEffectPreset.clamp`：夹到 `[OFF, CUSTOM]`。
#[must_use]
pub fn clamp_preset(preset: i32) -> i32 {
    preset.clamp(PRESET_OFF, PRESET_CUSTOM)
}

/// 一组画面调整参数；字段与 TV `VideoEffectProfile` 一致。
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct VideoEffectProfile {
    pub saturation: f32,
    pub contrast: f32,
    pub brightness: f32,
    pub gamma: f32,
    pub hue: f32,
    pub temperature: f32,
    pub sharpness: f32,
    pub threshold: f32,
    pub shadow_lift: f32,
}

/// 交给播放器的完整调整值（对应 Media3 `VideoAdjustment`）。
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct VideoAdjustment {
    pub saturation: f32,
    pub contrast: f32,
    pub brightness: f32,
    pub gamma: f32,
    pub hue: f32,
    pub red_gain: f32,
    pub blue_gain: f32,
    pub sharpness: f32,
    pub threshold: f32,
    pub shadow_lift: f32,
}

impl VideoEffectProfile {
    #[must_use]
    pub fn off() -> Self {
        Self::custom(1.0, 1.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0)
    }

    #[must_use]
    #[allow(
        clippy::too_many_arguments,
        reason = "对齐 TV VideoEffectProfile.custom 的 8 参数签名"
    )]
    pub fn custom(
        saturation: f32,
        contrast: f32,
        brightness: f32,
        sharpness: f32,
        shadow_lift: f32,
        gamma: f32,
        hue: f32,
        temperature: f32,
    ) -> Self {
        Self {
            saturation,
            contrast,
            brightness,
            gamma,
            hue,
            temperature,
            sharpness,
            threshold: DEFAULT_THRESHOLD,
            shadow_lift,
        }
    }

    /// 按预设编号取参数；越界编号先夹到 `[OFF, CUSTOM]`，`OFF`/`CUSTOM` 返回中性参数。
    #[must_use]
    pub fn of(preset: i32) -> Self {
        match clamp_preset(preset) {
            PRESET_NATURAL => Self::basic(1.02, 1.02, 0.0, 0.04, 0.035, 0.0),
            PRESET_VIVID => Self::basic(1.26, 1.12, 0.01, 0.14, 0.035, 0.0),
            PRESET_CLEAR => Self::basic(1.04, 1.12, 0.0, 0.36, 0.025, 0.02),
            PRESET_BRIGHT => Self::style(1.04, 1.05, 0.01, 0.04, 0.06, 1.01, 0.0),
            PRESET_CINEMA => Self::style(1.04, 1.14, -0.03, 0.03, 0.03, 0.97, 26.0),
            PRESET_SOFT => Self::style(0.95, 0.94, 0.005, 0.0, 0.05, 1.03, 14.0),
            PRESET_WARM => Self::style(1.05, 1.04, 0.0, 0.03, 0.02, 1.0, 42.0),
            PRESET_COOL => Self::style(1.04, 1.05, 0.0, 0.03, 0.02, 1.0, -42.0),
            PRESET_COMFORT => Self::style(0.92, 0.93, -0.01, 0.0, 0.06, 1.04, 58.0),
            PRESET_ANIME => Self::basic(1.24, 1.10, 0.02, 0.28, 0.025, 0.02),
            PRESET_SPORT => Self::basic(1.12, 1.14, 0.02, 0.24, DEFAULT_THRESHOLD, 0.04),
            PRESET_GAME => Self::basic(1.08, 1.14, 0.02, 0.30, 0.025, 0.04),
            _ => Self::off(),
        }
    }

    fn basic(
        saturation: f32,
        contrast: f32,
        brightness: f32,
        sharpness: f32,
        threshold: f32,
        shadow_lift: f32,
    ) -> Self {
        Self {
            saturation,
            contrast,
            brightness,
            gamma: 1.0,
            hue: 0.0,
            temperature: 0.0,
            sharpness,
            threshold,
            shadow_lift,
        }
    }

    fn style(
        saturation: f32,
        contrast: f32,
        brightness: f32,
        sharpness: f32,
        shadow_lift: f32,
        gamma: f32,
        temperature: f32,
    ) -> Self {
        Self::custom(
            saturation,
            contrast,
            brightness,
            sharpness,
            shadow_lift,
            gamma,
            0.0,
            temperature,
        )
    }

    #[must_use]
    pub fn red_gain(&self) -> f32 {
        if self.temperature >= 0.0 {
            1.0 + self.temperature * 0.0015
        } else {
            1.0 + self.temperature * 0.0012
        }
    }

    #[must_use]
    pub fn blue_gain(&self) -> f32 {
        if self.temperature >= 0.0 {
            1.0 - self.temperature * 0.0012
        } else {
            1.0 - self.temperature * 0.0015
        }
    }

    #[must_use]
    pub fn to_adjustment(&self) -> VideoAdjustment {
        VideoAdjustment {
            saturation: self.saturation,
            contrast: self.contrast,
            brightness: self.brightness,
            gamma: self.gamma,
            hue: self.hue,
            red_gain: self.red_gain(),
            blue_gain: self.blue_gain(),
            sharpness: self.sharpness,
            threshold: self.threshold,
            shadow_lift: self.shadow_lift,
        }
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, reason = "测试断言用 unwrap 失败即失败")]

    use super::*;

    #[test]
    fn preset_ids_are_clamped_to_known_range() {
        assert_eq!(clamp_preset(-5), PRESET_OFF);
        assert_eq!(clamp_preset(PRESET_CUSTOM + 9), PRESET_CUSTOM);
        assert_eq!(clamp_preset(PRESET_WARM), PRESET_WARM);
        assert_eq!(VideoEffectProfile::of(-1), VideoEffectProfile::off());
        assert_eq!(VideoEffectProfile::of(99), VideoEffectProfile::off());
        assert_eq!(
            VideoEffectProfile::of(PRESET_OFF),
            VideoEffectProfile::off()
        );
        assert_eq!(
            VideoEffectProfile::of(PRESET_CUSTOM),
            VideoEffectProfile::off()
        );
    }

    #[test]
    fn presets_match_tv_profiles() {
        let cases = [
            (
                PRESET_NATURAL,
                1.02,
                1.02,
                0.0,
                1.0,
                0.0,
                0.0,
                0.04,
                0.035,
                0.0,
            ),
            (
                PRESET_VIVID,
                1.26,
                1.12,
                0.01,
                1.0,
                0.0,
                0.0,
                0.14,
                0.035,
                0.0,
            ),
            (
                PRESET_CLEAR,
                1.04,
                1.12,
                0.0,
                1.0,
                0.0,
                0.0,
                0.36,
                0.025,
                0.02,
            ),
            (
                PRESET_BRIGHT,
                1.04,
                1.05,
                0.01,
                1.01,
                0.0,
                0.0,
                0.04,
                0.03,
                0.06,
            ),
            (
                PRESET_CINEMA,
                1.04,
                1.14,
                -0.03,
                0.97,
                0.0,
                26.0,
                0.03,
                0.03,
                0.03,
            ),
            (
                PRESET_SOFT,
                0.95,
                0.94,
                0.005,
                1.03,
                0.0,
                14.0,
                0.0,
                0.03,
                0.05,
            ),
            (
                PRESET_WARM,
                1.05,
                1.04,
                0.0,
                1.0,
                0.0,
                42.0,
                0.03,
                0.03,
                0.02,
            ),
            (
                PRESET_COOL,
                1.04,
                1.05,
                0.0,
                1.0,
                0.0,
                -42.0,
                0.03,
                0.03,
                0.02,
            ),
            (
                PRESET_COMFORT,
                0.92,
                0.93,
                -0.01,
                1.04,
                0.0,
                58.0,
                0.0,
                0.03,
                0.06,
            ),
            (
                PRESET_ANIME,
                1.24,
                1.10,
                0.02,
                1.0,
                0.0,
                0.0,
                0.28,
                0.025,
                0.02,
            ),
            (
                PRESET_SPORT,
                1.12,
                1.14,
                0.02,
                1.0,
                0.0,
                0.0,
                0.24,
                0.03,
                0.04,
            ),
            (
                PRESET_GAME,
                1.08,
                1.14,
                0.02,
                1.0,
                0.0,
                0.0,
                0.30,
                0.025,
                0.04,
            ),
        ];
        for (
            preset,
            saturation,
            contrast,
            brightness,
            gamma,
            hue,
            temperature,
            sharpness,
            threshold,
            shadow_lift,
        ) in cases
        {
            let profile = VideoEffectProfile::of(preset);
            assert_eq!(
                (
                    profile.saturation,
                    profile.contrast,
                    profile.brightness,
                    profile.gamma,
                    profile.hue,
                    profile.temperature,
                    profile.sharpness,
                    profile.threshold,
                    profile.shadow_lift
                ),
                (
                    saturation,
                    contrast,
                    brightness,
                    gamma,
                    hue,
                    temperature,
                    sharpness,
                    threshold,
                    shadow_lift
                ),
                "preset {preset}"
            );
        }
    }

    #[test]
    fn custom_profile_gains_and_adjustment_follow_temperature_sign() {
        let warm = VideoEffectProfile::custom(1.1, 1.2, 0.05, 0.4, 0.1, 1.05, 15.0, 42.0);
        assert_eq!(warm.threshold, DEFAULT_THRESHOLD);
        assert_eq!(warm.red_gain(), 1.0 + 42.0 * 0.0015);
        assert_eq!(warm.blue_gain(), 1.0 - 42.0 * 0.0012);
        let cool = VideoEffectProfile::custom(1.1, 1.2, 0.05, 0.4, 0.1, 1.05, 15.0, -42.0);
        assert_eq!(cool.red_gain(), 1.0 - 42.0 * 0.0012);
        assert_eq!(cool.blue_gain(), 1.0 + 42.0 * 0.0015);
        let adjustment = warm.to_adjustment();
        assert_eq!(
            adjustment,
            VideoAdjustment {
                saturation: 1.1,
                contrast: 1.2,
                brightness: 0.05,
                gamma: 1.05,
                hue: 15.0,
                red_gain: warm.red_gain(),
                blue_gain: warm.blue_gain(),
                sharpness: 0.4,
                threshold: DEFAULT_THRESHOLD,
                shadow_lift: 0.1,
            }
        );
    }
}

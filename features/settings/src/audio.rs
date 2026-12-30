//! 播放页「音效」面板：预设、对白增强、前级、声道模式与自定义频段。
//!
//! 只有播放走 [`pholix_audio`] 的自解码 PCM 时才可用；平台解码路径没有 PCM 抽样点，
//! 面板因此整体禁用并显示 [`pholix_ui::t!("settings.audio_effect_unsupported")`]。

use pholix_playback::audio_effect::{Bands, PRESET_CUSTOM};
use pholix_ui::{ListCursor, Tap};
use rune::{El, col, text};

use crate::SettingsState;

/// 固定行：预设、对白增强、前级增益、声道模式。
const FIXED_ROWS: usize = 4;
const PRESET_STEP: i32 = 1;
const DIALOGUE_STEP: i32 = 10;
const PREAMP_STEP: i32 = 100;
const BAND_STEP: i16 = 100;

/// 音效面板状态。
#[derive(Debug)]
pub struct AudioEffectPanel {
    cursor: ListCursor,
    available: bool,
}

impl Default for AudioEffectPanel {
    fn default() -> Self {
        Self::new()
    }
}

impl AudioEffectPanel {
    #[must_use]
    pub fn new() -> Self {
        Self {
            cursor: ListCursor::new(FIXED_ROWS),
            available: false,
        }
    }

    /// 播放内核是否提供自解码 PCM；关闭时面板只显示不支持提示。
    pub fn set_available(&mut self, available: bool) {
        self.available = available;
    }

    #[must_use]
    pub fn available(&self) -> bool {
        self.available
    }

    /// 当前行数：自定义预设时追加 10 个频段行。
    #[must_use]
    pub fn rows(&self, state: &SettingsState) -> usize {
        if state.audio_preset() == PRESET_CUSTOM {
            FIXED_ROWS + state.audio_band_count()
        } else {
            FIXED_ROWS
        }
    }

    #[must_use]
    pub fn cursor(&self) -> usize {
        self.cursor.index()
    }

    /// 选中某一行；禁用时只允许第 0 行（提示页没有可选项，统一回落 0）。
    pub fn select(&mut self, index: usize, state: &SettingsState) -> bool {
        if !self.available {
            return false;
        }
        self.cursor.reset(self.rows(state));
        self.cursor.select(index)
    }

    /// 上下移动；禁用时不动。
    pub fn move_by(&mut self, step: i32, state: &SettingsState) -> bool {
        if !self.available {
            return false;
        }
        self.cursor.reset(self.rows(state));
        let index = self.cursor.index() as i32 + step;
        self.cursor
            .select(index.clamp(0, self.rows(state).saturating_sub(1) as i32) as usize)
    }

    /// 左右键：调整当前行；返回设置是否变化。
    pub fn cycle(&mut self, state: &mut SettingsState, step: i32) -> bool {
        if !self.available {
            return false;
        }
        let bands = Bands::standard();
        match self.cursor.index() {
            0 => state.cycle_audio_preset(step * PRESET_STEP),
            1 => state.cycle_audio_dialogue(step * DIALOGUE_STEP),
            2 => state.cycle_audio_preamp(step * PREAMP_STEP),
            3 => state.cycle_audio_channel(step),
            index => {
                let band = index - FIXED_ROWS;
                if band >= bands.count() {
                    return false;
                }
                state.cycle_audio_band(band, BAND_STEP * step as i16)
            }
        }
    }

    /// 确认键：按右方向调整一格。
    pub fn activate(&mut self, state: &mut SettingsState) -> bool {
        self.cycle(state, 1)
    }

    /// 面板视图。
    #[must_use]
    pub fn view(&self, state: &SettingsState, theme: &pholix_ui::Theme) -> El {
        let pal = theme.tv();
        let title = pholix_ui::t!("settings.audio_effect_title");
        let mut body = col().w_full().max_w(760.0).gap(16.0);
        if !self.available {
            return pholix_ui::page(
                title,
                theme,
                body.child(
                    text(pholix_ui::t!("settings.audio_effect_unsupported").to_owned())
                        .key("audio-effect-unsupported")
                        .w_full()
                        .wrap()
                        .font(pholix_ui::tv::caption_style())
                        .color(pal.ink_muted),
                ),
            );
        }
        let bands = Bands::standard();
        let rows = self.rows(state);
        let mut group_rows = Vec::new();
        for index in 0..rows {
            let (label, value) = if index < FIXED_ROWS {
                self.fixed_row(state, index)
            } else {
                band_row(state, &bands, index - FIXED_ROWS)
            };
            group_rows.push(pholix_ui::setting_row_toned(
                &label,
                &value,
                index == self.cursor.index(),
                pholix_ui::RowTone::Normal,
                format!("audio-effect-{index}"),
                theme,
                Tap::AudioEffectRow(index),
            ));
        }
        body = body.child(pholix_ui::card_group(
            "audio-effect-list",
            group_rows,
            theme,
        ));
        pholix_ui::page(title, theme, body)
    }

    fn fixed_row(&self, state: &SettingsState, index: usize) -> (String, String) {
        match index {
            0 => (
                pholix_ui::t!("settings.audio_preset").to_owned(),
                preset_name(state.audio_preset()).to_owned(),
            ),
            1 => (
                pholix_ui::t!("settings.audio_dialogue").to_owned(),
                format!("{}%", state.audio_dialogue()),
            ),
            2 => (
                pholix_ui::t!("settings.audio_preamp").to_owned(),
                format!("{:+.1} dB", f64::from(state.audio_preamp()) / 100.0),
            ),
            _ => (
                pholix_ui::t!("settings.audio_channel").to_owned(),
                channel_name(state.audio_channel_mode()).to_owned(),
            ),
        }
    }
}

/// 预设名。
#[must_use]
pub fn preset_name(preset: i32) -> &'static str {
    match preset {
        1 => pholix_ui::t!("audio.preset.natural"),
        2 => pholix_ui::t!("audio.preset.vocal"),
        3 => pholix_ui::t!("audio.preset.cinema"),
        4 => pholix_ui::t!("audio.preset.bass"),
        5 => pholix_ui::t!("audio.preset.treble"),
        6 => pholix_ui::t!("audio.preset.pop"),
        7 => pholix_ui::t!("audio.preset.rock"),
        8 => pholix_ui::t!("audio.preset.dance"),
        9 => pholix_ui::t!("audio.preset.electronic"),
        10 => pholix_ui::t!("audio.preset.hiphop"),
        11 => pholix_ui::t!("audio.preset.jazz"),
        12 => pholix_ui::t!("audio.preset.classical"),
        PRESET_CUSTOM => pholix_ui::t!("audio.preset.custom"),
        _ => pholix_ui::t!("audio.preset.off"),
    }
}

/// 声道模式名。
#[must_use]
pub fn channel_name(mode: pholix_audio::ChannelMode) -> &'static str {
    match mode {
        pholix_audio::ChannelMode::Stereo => pholix_ui::t!("audio.channel.stereo"),
        pholix_audio::ChannelMode::Mono => pholix_ui::t!("audio.channel.mono"),
        pholix_audio::ChannelMode::LeftOnly => pholix_ui::t!("audio.channel.left"),
        pholix_audio::ChannelMode::RightOnly => pholix_ui::t!("audio.channel.right"),
    }
}

fn band_row(state: &SettingsState, bands: &Bands, band: usize) -> (String, String) {
    let hz = bands.center_frequency(band).unwrap_or(0) / 1000;
    let level = state.audio_levels().get(band).copied().unwrap_or(0);
    (
        pholix_ui::tf!("settings.audio_band", ("hz", &hz)),
        format!("{:+.1} dB", f64::from(level) / 100.0),
    )
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, reason = "测试断言用 unwrap 失败即失败")]

    use super::*;
    use crate::Settings;

    fn state() -> SettingsState {
        SettingsState::new(Settings::default())
    }

    #[test]
    fn locked_panel_ignores_input_and_shows_the_unsupported_message() {
        let mut panel = AudioEffectPanel::new();
        let mut settings = state();
        assert!(!panel.available());
        assert!(!panel.cycle(&mut settings, 1));
        assert!(!panel.activate(&mut settings));
        assert!(!panel.select(0, &settings));
        assert_eq!(panel.rows(&settings), FIXED_ROWS);
        assert_eq!(settings.audio_preset(), 0);
        assert!(!pholix_ui::t!("settings.audio_effect_unsupported").is_empty());
    }

    #[test]
    fn rows_grow_only_for_the_custom_preset() {
        let mut panel = AudioEffectPanel::new();
        let mut settings = state();
        panel.set_available(true);
        assert_eq!(panel.rows(&settings), FIXED_ROWS);
        settings.set_audio_preset(PRESET_CUSTOM);
        assert_eq!(panel.rows(&settings), FIXED_ROWS + 10);
        assert!(panel.select(13, &settings));
        assert!(!panel.select(14, &settings), "越界选择被拒绝");
        assert_eq!(panel.cursor(), 13);
    }

    #[test]
    fn cycling_adjusts_preset_dialogue_preamp_and_channel() {
        let mut panel = AudioEffectPanel::new();
        let mut settings = state();
        panel.set_available(true);

        assert!(panel.select(0, &settings));
        assert!(panel.activate(&mut settings));
        assert_eq!(settings.audio_preset(), 1);
        for _ in 0..30 {
            panel.cycle(&mut settings, 1);
        }
        assert_eq!(settings.audio_preset(), PRESET_CUSTOM, "预设夹在自定义档");

        assert!(panel.select(1, &settings));
        assert!(panel.cycle(&mut settings, 1));
        assert_eq!(settings.audio_dialogue(), 10);
        for _ in 0..20 {
            panel.cycle(&mut settings, -1);
        }
        assert_eq!(settings.audio_dialogue(), 0);

        assert!(panel.select(2, &settings));
        assert!(panel.cycle(&mut settings, -1));
        assert_eq!(settings.audio_preamp(), -100);
        for _ in 0..20 {
            panel.cycle(&mut settings, -1);
        }
        assert_eq!(settings.audio_preamp(), -1200);

        assert!(panel.select(3, &settings));
        assert!(panel.cycle(&mut settings, 1));
        assert_eq!(
            settings.audio_channel_mode(),
            pholix_audio::ChannelMode::Mono
        );
        assert!(panel.cycle(&mut settings, 3));
        assert_eq!(
            settings.audio_channel_mode(),
            pholix_audio::ChannelMode::Stereo,
            "四种模式循环"
        );
    }

    #[test]
    fn band_rows_edit_the_custom_levels() {
        let mut panel = AudioEffectPanel::new();
        let mut settings = state();
        panel.set_available(true);
        settings.set_audio_preset(PRESET_CUSTOM);

        assert!(panel.select(FIXED_ROWS, &settings));
        assert!(panel.activate(&mut settings));
        assert_eq!(settings.audio_levels()[0], 100);
        for _ in 0..20 {
            panel.cycle(&mut settings, -1);
        }
        assert_eq!(settings.audio_levels()[0], -1200);
        assert_eq!(settings.audio_levels()[1], 0, "只改当前频段");

        let chain = settings.eq_chain(48_000, 2);
        assert_eq!(chain.levels().len(), 10);
    }

    #[test]
    fn names_cover_every_preset_and_channel_mode() {
        // 语言是进程级全局：用 with_locale 并保持到断言结束，避免与其它测试互改。
        pholix_ui::i18n::with_locale("zh-Hans", || {
            assert_eq!(preset_name(0), "关闭");
            assert_eq!(preset_name(13), "自定义");
            assert_eq!(preset_name(99), "关闭", "越界回退关闭");
            assert_eq!(
                channel_name(pholix_audio::ChannelMode::RightOnly),
                "仅右声道"
            );
        });
    }
}

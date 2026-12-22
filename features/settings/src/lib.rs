//! `settings` 页面：播放偏好开关与本地数据清理；状态落盘由宿主负责。

use pholix_ui::ListCursor;
use rune::tok::type_;
use rune::{El, col, text};
use serde::{Deserialize, Serialize};

/// 跨会话保留的播放偏好。
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    pub danmaku: bool,
    pub subtitle: bool,
    pub speed: f32,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            danmaku: true,
            subtitle: true,
            speed: 1.0,
        }
    }
}

/// 设置页动作；宿主负责落盘与数据清理。
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum SettingsAction {
    /// 偏好变化，需要保存并应用到当前播放。
    Changed,
    ReloadConfig,
    ClearHistory,
    ClearFavorites,
    /// 投屏到局域网内的 DLNA 渲染器。
    Cast,
}

const SPEEDS: [f32; 10] = [0.25, 0.5, 0.75, 1.0, 1.25, 1.5, 1.75, 2.0, 3.0, 4.0];
const ROWS: usize = 7;

/// 设置页状态。
#[derive(Debug)]
pub struct SettingsState {
    settings: Settings,
    cursor: ListCursor,
    action: Option<SettingsAction>,
}

impl SettingsState {
    #[must_use]
    pub fn new(settings: Settings) -> Self {
        Self {
            settings,
            cursor: ListCursor::new(ROWS),
            action: None,
        }
    }

    #[must_use]
    pub fn settings(&self) -> Settings {
        self.settings
    }

    pub fn set_playing(&mut self, danmaku: bool, subtitle: bool) {
        self.settings.danmaku = danmaku;
        self.settings.subtitle = subtitle;
    }

    pub fn set_speed(&mut self, speed: f32) {
        self.settings.speed = speed;
    }

    pub fn move_down(&mut self) -> bool {
        self.cursor.move_next()
    }

    pub fn move_up(&mut self) -> bool {
        self.cursor.move_prev()
    }

    pub fn select(&mut self, index: usize) -> bool {
        self.cursor.select(index)
    }

    #[must_use]
    pub fn take_action(&mut self) -> Option<SettingsAction> {
        self.action.take()
    }

    /// Enter：开关当前项或执行动作。
    pub fn activate(&mut self) -> bool {
        match self.cursor.index() {
            0 => self.toggle_danmaku(),
            1 => self.toggle_subtitle(),
            2 => self.cycle_speed(1),
            3 => {
                self.action = Some(SettingsAction::ReloadConfig);
                true
            }
            4 => {
                self.action = Some(SettingsAction::ClearHistory);
                true
            }
            5 => {
                self.action = Some(SettingsAction::ClearFavorites);
                true
            }
            6 => {
                self.action = Some(SettingsAction::Cast);
                true
            }
            _ => false,
        }
    }

    /// 左右键：开关或倍速档位。
    pub fn cycle(&mut self, step: i32) -> bool {
        match self.cursor.index() {
            0 | 1 => self.activate(),
            2 => self.cycle_speed(step),
            _ => false,
        }
    }

    fn toggle_danmaku(&mut self) -> bool {
        self.settings.danmaku = !self.settings.danmaku;
        self.action = Some(SettingsAction::Changed);
        true
    }

    fn toggle_subtitle(&mut self) -> bool {
        self.settings.subtitle = !self.settings.subtitle;
        self.action = Some(SettingsAction::Changed);
        true
    }

    fn cycle_speed(&mut self, step: i32) -> bool {
        let current = SPEEDS
            .iter()
            .position(|speed| (speed - self.settings.speed).abs() < f32::EPSILON)
            .unwrap_or(2);
        let next = (current as i32 + step).rem_euclid(SPEEDS.len() as i32) as usize;
        self.settings.speed = SPEEDS[next];
        self.action = Some(SettingsAction::Changed);
        true
    }

    #[must_use]
    pub fn view(&self, dark: bool, taps: &pholix_ui::Taps) -> El {
        let t = rune::tok::theme(dark);
        let index = self.cursor.index();
        let rows = [
            ("弹幕", on_off(self.settings.danmaku)),
            ("字幕", on_off(self.settings.subtitle)),
            ("默认倍速", format!("{:.2}x", self.settings.speed)),
            ("重新加载配置", String::new()),
            ("清空观看历史", String::new()),
            ("清空收藏", String::new()),
            ("投屏到设备", String::new()),
        ];
        let mut body = col().w_full().gap(4.0);
        for (row, (name, value)) in rows.into_iter().enumerate() {
            let label = if value.is_empty() {
                name.to_owned()
            } else {
                format!("{name}    {value}")
            };
            body = body.child(pholix_ui::tap_row(
                &label,
                row == index,
                format!("setting-{row}"),
                dark,
                taps,
                pholix_ui::Tap::Settings(row),
            ));
        }
        body = body.child(
            text("↑↓ 选择 · ←→/Enter 切换 · Esc 返回")
                .key("settings-help")
                .font(type_::LABEL)
                .color(t.text_secondary),
        );
        pholix_ui::page("设置", dark, body)
    }
}

fn on_off(value: bool) -> String {
    if value {
        "开".to_owned()
    } else {
        "关".to_owned()
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, reason = "测试断言用 unwrap 失败即失败")]

    use super::*;

    #[test]
    fn toggles_preferences_and_reports_changes() {
        let mut state = SettingsState::new(Settings::default());
        assert!(state.activate());
        assert_eq!(state.take_action(), Some(SettingsAction::Changed));
        assert!(!state.settings().danmaku);
        assert!(state.move_down());
        assert!(state.activate());
        assert_eq!(state.take_action(), Some(SettingsAction::Changed));
        assert!(!state.settings().subtitle);
    }

    #[test]
    fn cycles_speed_in_both_directions() {
        let mut state = SettingsState::new(Settings::default());
        assert!(state.move_down());
        assert!(state.move_down());
        assert!(state.cycle(1));
        assert!((state.settings().speed - 1.25).abs() < f32::EPSILON);
        assert!(state.cycle(-1));
        assert!((state.settings().speed - 1.0).abs() < f32::EPSILON);
        assert!(state.cycle(-1));
        assert!((state.settings().speed - 0.75).abs() < f32::EPSILON);
    }

    #[test]
    fn last_row_starts_casting() {
        let mut state = SettingsState::new(Settings::default());
        for _ in 0..6 {
            assert!(state.move_down());
        }
        assert!(state.activate());
        assert_eq!(state.take_action(), Some(SettingsAction::Cast));
    }

    #[test]
    fn reports_maintenance_actions() {
        let mut state = SettingsState::new(Settings::default());
        for _ in 0..3 {
            assert!(state.move_down());
        }
        assert!(state.activate());
        assert_eq!(state.take_action(), Some(SettingsAction::ReloadConfig));
        assert!(state.move_down());
        assert!(state.activate());
        assert_eq!(state.take_action(), Some(SettingsAction::ClearHistory));
        assert!(state.move_down());
        assert!(state.activate());
        assert_eq!(state.take_action(), Some(SettingsAction::ClearFavorites));
    }
}

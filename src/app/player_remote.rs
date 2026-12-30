//! 电视遥控器在播放页的菜单：按焦点组（播放 / 字幕与弹幕 / 画面与声音 / 其他）分区。
//!
//! 电视没有鼠标与实体键盘，播放页首屏按钮点不到；这里把常用动作收成
//! 方向键可达的分组菜单：上下在当前组内选择，左右切换焦点组，Enter 执行，
//! Esc 关闭。标签随当前状态变化，动作复用现有 `Tap` 分派。

use super::*;

/// 遥控菜单的焦点组：左右键在组间切换，上下键在组内移动。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum PlayerRemoteGroup {
    Playback,
    Subtitle,
    Picture,
    Other,
}

impl PlayerRemoteGroup {
    /// 固定展示顺序；空组在视图里隐藏。
    pub(crate) const ALL: [Self; 4] = [Self::Playback, Self::Subtitle, Self::Picture, Self::Other];

    /// 遥控菜单分组标签的短文案（三语），保证一行放得下四组。
    pub(crate) fn tab_label(self) -> &'static str {
        match self {
            Self::Playback => pholix_ui::t!("player.remote_group_playback"),
            Self::Subtitle => pholix_ui::t!("player.remote_group_subtitle"),
            Self::Picture => pholix_ui::t!("player.remote_group_picture"),
            Self::Other => pholix_ui::t!("player.remote_group_other"),
        }
    }

    /// 稳定键名，用于视图节点的 `player-remote-group-{slug}`。
    pub(crate) const fn slug(self) -> &'static str {
        match self {
            Self::Playback => "playback",
            Self::Subtitle => "subtitle",
            Self::Picture => "picture",
            Self::Other => "other",
        }
    }
}

/// 菜单项：展示文案 + 触发后走既有 `Tap` + 所属焦点组。
#[derive(Debug, Clone)]
pub(crate) struct PlayerRemoteItem {
    pub(crate) label: String,
    pub(crate) tap: pholix_ui::Tap,
    pub(crate) group: PlayerRemoteGroup,
}

impl PlayerRemoteItem {
    fn new(label: String, tap: pholix_ui::Tap, group: PlayerRemoteGroup) -> Self {
        Self { label, tap, group }
    }
}

/// 当前光标所在的焦点组；光标越界时回落到第一项所在组。
pub(crate) fn player_remote_active_group(
    items: &[PlayerRemoteItem],
    cursor: usize,
) -> PlayerRemoteGroup {
    items
        .get(cursor)
        .or_else(|| items.first())
        .map_or(PlayerRemoteGroup::Playback, |item| item.group)
}

/// 某个焦点组在扁平列表中的下标范围 `[start, end)`；组内条目必须连续。
pub(crate) fn player_remote_group_range(
    items: &[PlayerRemoteItem],
    group: PlayerRemoteGroup,
) -> Option<(usize, usize)> {
    let start = items.iter().position(|item| item.group == group)?;
    let end = start
        + items[start..]
            .iter()
            .take_while(|item| item.group == group)
            .count();
    Some((start, end))
}

/// 播放页遥控菜单条目：出错时只给重试/换源/返回；正常时按焦点组排列，
/// 电视上能一路按到所有关键控制。
pub(crate) fn player_remote_items(state: &AppState) -> Vec<PlayerRemoteItem> {
    if state.error.is_some() {
        return player_remote_error_items(state);
    }
    let mut items = Vec::new();
    items.push(PlayerRemoteItem::new(
        if state.media.as_ref().is_some_and(rune::Player::muted) {
            pholix_ui::t!("player.unmute").to_owned()
        } else {
            pholix_ui::t!("player.mute").to_owned()
        },
        pholix_ui::Tap::PlayerMute,
        PlayerRemoteGroup::Playback,
    ));
    if !state.player_from_live {
        if state.detail.is_some() && state.player_back == Screen::Detail {
            items.push(PlayerRemoteItem::new(
                pholix_ui::t!("detail.picker_episode").to_owned(),
                pholix_ui::Tap::PlayerEpisodes,
                PlayerRemoteGroup::Playback,
            ));
            items.push(PlayerRemoteItem::new(
                pholix_ui::t!("player.lines").to_owned(),
                pholix_ui::Tap::PlayerLines,
                PlayerRemoteGroup::Playback,
            ));
        }
        if state.detail.is_some() {
            items.push(PlayerRemoteItem::new(
                pholix_ui::t!("player.prev_episode").to_owned(),
                pholix_ui::Tap::PlayerPrev,
                PlayerRemoteGroup::Playback,
            ));
            items.push(PlayerRemoteItem::new(
                pholix_ui::t!("player.next_episode").to_owned(),
                pholix_ui::Tap::PlayerNext,
                PlayerRemoteGroup::Playback,
            ));
        }
        items.push(PlayerRemoteItem::new(
            pholix_ui::tf!("player.mode_changed", ("mode", &state.play_mode.label())),
            pholix_ui::Tap::PlayerPlayModeNext,
            PlayerRemoteGroup::Playback,
        ));
        items.push(PlayerRemoteItem::new(
            pholix_ui::t!("player.opening").to_owned(),
            pholix_ui::Tap::PlayerOpening,
            PlayerRemoteGroup::Playback,
        ));
        items.push(PlayerRemoteItem::new(
            pholix_ui::t!("player.ending").to_owned(),
            pholix_ui::Tap::PlayerEnding,
            PlayerRemoteGroup::Playback,
        ));
        items.push(PlayerRemoteItem::new(
            if state.subtitle_on {
                pholix_ui::t!("player.subtitle_on").to_owned()
            } else {
                pholix_ui::t!("player.subtitle_off").to_owned()
            },
            pholix_ui::Tap::PlayerSubtitle,
            PlayerRemoteGroup::Subtitle,
        ));
        items.push(PlayerRemoteItem::new(
            state
                .subtitle_track_label()
                .unwrap_or_else(|| pholix_ui::t!("player.subtitle_tracks").to_owned()),
            pholix_ui::Tap::PlayerSubtitleTrack,
            PlayerRemoteGroup::Subtitle,
        ));
        items.push(PlayerRemoteItem::new(
            pholix_ui::t!("player.subtitle_earlier").to_owned(),
            pholix_ui::Tap::PlayerSubtitleEarlier,
            PlayerRemoteGroup::Subtitle,
        ));
        items.push(PlayerRemoteItem::new(
            pholix_ui::t!("player.subtitle_later").to_owned(),
            pholix_ui::Tap::PlayerSubtitleLater,
            PlayerRemoteGroup::Subtitle,
        ));
        items.push(PlayerRemoteItem::new(
            pholix_ui::t!("player.local_subtitle").to_owned(),
            pholix_ui::Tap::PlayerLocalSubtitle,
            PlayerRemoteGroup::Subtitle,
        ));
        items.push(PlayerRemoteItem::new(
            pholix_ui::t!("player.translate_subtitle").to_owned(),
            pholix_ui::Tap::PlayerSubtitleTranslate,
            PlayerRemoteGroup::Subtitle,
        ));
        items.push(PlayerRemoteItem::new(
            if state.danmaku_on {
                pholix_ui::t!("player.danmaku_on").to_owned()
            } else {
                pholix_ui::t!("player.danmaku_off").to_owned()
            },
            pholix_ui::Tap::PlayerDanmaku,
            PlayerRemoteGroup::Subtitle,
        ));
        if let Some(label) = state.danmaku_track_label() {
            items.push(PlayerRemoteItem::new(
                label,
                pholix_ui::Tap::PlayerDanmakuTrack,
                PlayerRemoteGroup::Subtitle,
            ));
        }
        items.push(PlayerRemoteItem::new(
            pholix_ui::t!("danmaku_search.title").to_owned(),
            pholix_ui::Tap::PlayerDanmakuSearch,
            PlayerRemoteGroup::Subtitle,
        ));
        items.push(PlayerRemoteItem::new(
            pholix_ui::t!("player.slower").to_owned(),
            pholix_ui::Tap::PlayerSlower,
            PlayerRemoteGroup::Picture,
        ));
        items.push(PlayerRemoteItem::new(
            pholix_ui::t!("player.faster").to_owned(),
            pholix_ui::Tap::PlayerFaster,
            PlayerRemoteGroup::Picture,
        ));
        items.push(PlayerRemoteItem::new(
            view::scale_label(state.scale_mode()).to_owned(),
            pholix_ui::Tap::PlayerScale,
            PlayerRemoteGroup::Picture,
        ));
        if let Some(label) = state.audio_track_label() {
            items.push(PlayerRemoteItem::new(
                label,
                pholix_ui::Tap::PlayerAudioTrack,
                PlayerRemoteGroup::Picture,
            ));
        }
        items.push(PlayerRemoteItem::new(
            pholix_ui::t!("player.audio_effect").to_owned(),
            pholix_ui::Tap::PlayerAudioEffect,
            PlayerRemoteGroup::Picture,
        ));
        // 音轨翻译与「更多设置」面板同一口径：PCM 出声能力可用时才给入口。
        if state.audio_pcm_available() {
            items.push(PlayerRemoteItem::new(
                pholix_ui::t!("player.voice_subtitle").to_owned(),
                pholix_ui::Tap::PlayerVoiceSubtitle,
                PlayerRemoteGroup::Picture,
            ));
        }
        items.push(PlayerRemoteItem::new(
            pholix_ui::t!("player.share").to_owned(),
            pholix_ui::Tap::PlayerShare,
            PlayerRemoteGroup::Picture,
        ));
        if state
            .media
            .as_ref()
            .is_some_and(|clip| clip.can_enter_picture_in_picture() || clip.is_picture_in_picture())
        {
            items.push(PlayerRemoteItem::new(
                if state
                    .media
                    .as_ref()
                    .is_some_and(rune::Player::is_picture_in_picture)
                {
                    pholix_ui::t!("player.exit_pip").to_owned()
                } else {
                    pholix_ui::t!("player.pip").to_owned()
                },
                pholix_ui::Tap::PlayerPip,
                PlayerRemoteGroup::Picture,
            ));
        }
    }
    items.push(PlayerRemoteItem::new(
        pholix_ui::t!("app.back").to_owned(),
        pholix_ui::Tap::Back,
        PlayerRemoteGroup::Other,
    ));
    items
}

/// 播放失败时的遥控菜单：重试 / 换源 / 返回；换源进行中只剩返回。
fn player_remote_error_items(state: &AppState) -> Vec<PlayerRemoteItem> {
    if state.fallback_stage.is_some() {
        return vec![PlayerRemoteItem::new(
            pholix_ui::t!("app.back").to_owned(),
            pholix_ui::Tap::Back,
            PlayerRemoteGroup::Other,
        )];
    }
    let mut items = vec![PlayerRemoteItem::new(
        pholix_ui::t!("app.retry").to_owned(),
        pholix_ui::Tap::PlayerRetry,
        PlayerRemoteGroup::Playback,
    )];
    if !state.player_from_live && state.detail.is_some() && !state.fallback_exhausted {
        items.push(PlayerRemoteItem::new(
            pholix_ui::t!("player.switch_source").to_owned(),
            pholix_ui::Tap::PlayerSwitchSource,
            PlayerRemoteGroup::Playback,
        ));
    }
    items.push(PlayerRemoteItem::new(
        pholix_ui::t!("app.back").to_owned(),
        pholix_ui::Tap::Back,
        PlayerRemoteGroup::Other,
    ));
    items
}

impl AppState {
    /// 电视遥控：打开播放页菜单，光标落在第一项。
    pub(crate) fn open_player_remote_menu(&mut self) -> bool {
        if self.screen != Screen::Player || player_remote_items(self).is_empty() {
            return false;
        }
        self.player_remote_menu = Some(0);
        true
    }

    /// 遥控菜单上下移动：只在当前焦点组内移动；到组边界保持不动，仍算已处理。
    pub(crate) fn move_player_remote_menu(&mut self, down: bool) -> bool {
        let Some(cursor) = self.player_remote_menu else {
            return false;
        };
        let items = player_remote_items(self);
        if items.is_empty() {
            self.player_remote_menu = None;
            return true;
        }
        let cursor = cursor.min(items.len() - 1);
        let group = items[cursor].group;
        let Some((start, end)) = player_remote_group_range(&items, group) else {
            self.player_remote_menu = Some(cursor);
            return true;
        };
        let next = if down {
            (cursor + 1).min(end - 1)
        } else {
            cursor.saturating_sub(1).max(start)
        };
        self.player_remote_menu = Some(next);
        true
    }

    /// 遥控菜单左右移动：切到相邻的非空焦点组，光标落在该组第一项；到首尾时环绕。
    pub(crate) fn switch_player_remote_group(&mut self, next: bool) -> bool {
        let Some(cursor) = self.player_remote_menu else {
            return false;
        };
        let items = player_remote_items(self);
        if items.is_empty() {
            self.player_remote_menu = None;
            return true;
        }
        let current = player_remote_active_group(&items, cursor);
        let Some(current_pos) = PlayerRemoteGroup::ALL
            .iter()
            .position(|group| *group == current)
        else {
            return false;
        };
        let total = PlayerRemoteGroup::ALL.len();
        for step in 1..=total {
            let offset = if next { step } else { total - step };
            let candidate = PlayerRemoteGroup::ALL[(current_pos + offset) % total];
            if let Some((start, _)) = player_remote_group_range(&items, candidate) {
                self.player_remote_menu = Some(start);
                return true;
            }
        }
        false
    }

    /// Enter：执行当前项；动作切走屏幕（选集/线路/音效/返回）时收起菜单。
    pub(crate) fn activate_player_remote_menu(&mut self) -> bool {
        let Some(cursor) = self.player_remote_menu else {
            return false;
        };
        let Some(item) = player_remote_items(self).get(cursor).cloned() else {
            self.player_remote_menu = None;
            return true;
        };
        let handled = self.apply_tap(item.tap);
        if self.screen != Screen::Player {
            self.player_remote_menu = None;
        }
        handled
    }

    /// 收起遥控菜单；没打开时返回 `false`。
    pub(crate) fn close_player_remote_menu(&mut self) -> bool {
        self.player_remote_menu.take().is_some()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn player_state() -> AppState {
        AppState {
            screen: Screen::Player,
            detail: Some(pholix_feature_detail::DetailState::default()),
            detail_back: Screen::Detail,
            player_back: Screen::Detail,
            subtitle_on: true,
            danmaku_on: true,
            ..AppState::default()
        }
    }

    fn taps(items: &[PlayerRemoteItem]) -> Vec<pholix_ui::Tap> {
        items.iter().map(|item| item.tap).collect()
    }

    #[test]
    fn remote_menu_lists_episodes_lines_subtitle_and_danmaku() {
        let state = player_state();
        let taps = taps(&player_remote_items(&state));
        for wanted in [
            pholix_ui::Tap::PlayerEpisodes,
            pholix_ui::Tap::PlayerLines,
            pholix_ui::Tap::PlayerSubtitle,
            pholix_ui::Tap::PlayerSubtitleTrack,
            pholix_ui::Tap::PlayerSubtitleEarlier,
            pholix_ui::Tap::PlayerSubtitleLater,
            pholix_ui::Tap::PlayerLocalSubtitle,
            pholix_ui::Tap::PlayerSubtitleTranslate,
            pholix_ui::Tap::PlayerDanmaku,
            pholix_ui::Tap::PlayerDanmakuSearch,
            pholix_ui::Tap::PlayerSlower,
            pholix_ui::Tap::PlayerFaster,
            pholix_ui::Tap::PlayerScale,
            pholix_ui::Tap::PlayerAudioEffect,
            pholix_ui::Tap::PlayerShare,
            pholix_ui::Tap::PlayerOpening,
            pholix_ui::Tap::PlayerEnding,
            pholix_ui::Tap::PlayerPrev,
            pholix_ui::Tap::PlayerNext,
            pholix_ui::Tap::PlayerMute,
            pholix_ui::Tap::Back,
        ] {
            assert!(taps.contains(&wanted), "遥控菜单缺少 {wanted:?}");
        }
    }

    #[test]
    fn remote_menu_moves_clamps_and_executes() {
        let mut state = player_state();
        assert!(state.open_player_remote_menu());
        assert_eq!(state.player_remote_menu, Some(0));
        assert!(
            state.move_player_remote_menu(false),
            "第一项再上移也返回已处理"
        );
        assert_eq!(state.player_remote_menu, Some(0));
        assert!(state.move_player_remote_menu(true));
        assert_eq!(state.player_remote_menu, Some(1));
        // 选中「线路」执行：进入线路选择页并收起菜单。
        let items = player_remote_items(&state);
        let lines = items
            .iter()
            .position(|item| item.tap == pholix_ui::Tap::PlayerLines)
            .expect("菜单里应有线路项");
        state.player_remote_menu = Some(lines);
        assert!(state.activate_player_remote_menu());
        assert_eq!(state.screen, Screen::Picker);
        assert_eq!(state.picker, Some(PickerKind::Flag));
        assert_eq!(state.player_remote_menu, None);
    }

    #[test]
    fn remote_menu_groups_switch_and_stay_within_the_focus_group() {
        let mut state = player_state();
        assert!(state.open_player_remote_menu());
        let items = player_remote_items(&state);
        let (_, playback_end) =
            player_remote_group_range(&items, PlayerRemoteGroup::Playback).expect("播放组");
        // 上下移动不跨组：到播放组末项后继续下移停在组尾。
        for _ in 0..items.len() {
            assert!(state.move_player_remote_menu(true));
        }
        assert_eq!(state.player_remote_menu, Some(playback_end - 1));
        assert_eq!(
            player_remote_active_group(&items, playback_end - 1),
            PlayerRemoteGroup::Playback
        );
        // 右键进入字幕与弹幕组，光标落在该组第一项。
        assert!(state.switch_player_remote_group(true));
        let (subtitle_start, subtitle_end) =
            player_remote_group_range(&items, PlayerRemoteGroup::Subtitle).expect("字幕组");
        assert_eq!(state.player_remote_menu, Some(subtitle_start));
        assert!(state.move_player_remote_menu(true));
        assert_eq!(state.player_remote_menu, Some(subtitle_start + 1));
        assert!(state.move_player_remote_menu(false));
        assert!(state.move_player_remote_menu(false));
        assert_eq!(
            state.player_remote_menu,
            Some(subtitle_start),
            "上移到字幕组首项后停在组首"
        );
        assert!(subtitle_end > subtitle_start + 1);
        // 左键回到播放组；第一组再左移环绕到最后一组（其他/返回）。
        assert!(state.switch_player_remote_group(false));
        assert_eq!(state.player_remote_menu, Some(0));
        assert!(state.switch_player_remote_group(false));
        let (other_start, _) =
            player_remote_group_range(&items, PlayerRemoteGroup::Other).expect("其他组");
        assert_eq!(state.player_remote_menu, Some(other_start));
        // 右键从最后一组环绕回播放组。
        assert!(state.switch_player_remote_group(true));
        assert_eq!(state.player_remote_menu, Some(0));
    }

    #[test]
    fn remote_menu_error_state_offers_retry_switch_and_back() {
        let mut state = player_state();
        state.error = Some("播放失败".to_owned());
        let items = player_remote_items(&state);
        assert_eq!(
            taps(&items),
            vec![
                pholix_ui::Tap::PlayerRetry,
                pholix_ui::Tap::PlayerSwitchSource,
                pholix_ui::Tap::Back
            ]
        );
        assert_eq!(items[0].group, PlayerRemoteGroup::Playback);
        assert_eq!(items[1].group, PlayerRemoteGroup::Playback);
        assert_eq!(items[2].group, PlayerRemoteGroup::Other);
    }

    #[test]
    fn closing_the_menu_keeps_the_play_screen() {
        let mut state = player_state();
        assert!(!state.close_player_remote_menu(), "未打开时返回 false");
        assert!(state.open_player_remote_menu());
        assert!(state.close_player_remote_menu());
        assert_eq!(state.player_remote_menu, None);
        assert_eq!(state.screen, Screen::Player);
    }
}

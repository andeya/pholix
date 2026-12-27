//! 电视遥控器在播放页的菜单：方向键上下打开/选择，Enter 执行，Esc 关闭。
//!
//! 电视没有鼠标与实体键盘，播放页首屏按钮点不到；这里把常用动作收成一个
//! 方向键可达的纵向菜单，标签随当前状态变化，动作复用现有 `Tap` 分派。

use super::*;

/// 一组菜单项：展示文案 + 触发后走既有 `Tap`。
pub(crate) type PlayerRemoteItem = (String, pholix_ui::Tap);

/// 播放页遥控菜单条目：出错时只给重试/换源/返回；正常时按线路 → 字幕 →
/// 弹幕 → 画面 → 选集排列，电视上能一路按到所有关键控制。
pub(crate) fn player_remote_items(state: &AppState) -> Vec<PlayerRemoteItem> {
    if state.error.is_some() {
        return player_remote_error_items(state);
    }
    let mut items = Vec::new();
    items.push((
        if state.media.as_ref().is_some_and(rune::Player::muted) {
            pholix_ui::t!("player.unmute").to_owned()
        } else {
            pholix_ui::t!("player.mute").to_owned()
        },
        pholix_ui::Tap::PlayerMute,
    ));
    if !state.player_from_live {
        if state.detail.is_some() && state.player_back == Screen::Detail {
            items.push((
                pholix_ui::t!("detail.picker_episode").to_owned(),
                pholix_ui::Tap::PlayerEpisodes,
            ));
            items.push((
                pholix_ui::t!("player.lines").to_owned(),
                pholix_ui::Tap::PlayerLines,
            ));
        }
        items.push((
            if state.subtitle_on {
                pholix_ui::t!("player.subtitle_on").to_owned()
            } else {
                pholix_ui::t!("player.subtitle_off").to_owned()
            },
            pholix_ui::Tap::PlayerSubtitle,
        ));
        items.push((
            state
                .subtitle_track_label()
                .unwrap_or_else(|| pholix_ui::t!("player.subtitle_tracks").to_owned()),
            pholix_ui::Tap::PlayerSubtitleTrack,
        ));
        items.push((
            pholix_ui::t!("player.subtitle_earlier").to_owned(),
            pholix_ui::Tap::PlayerSubtitleEarlier,
        ));
        items.push((
            pholix_ui::t!("player.subtitle_later").to_owned(),
            pholix_ui::Tap::PlayerSubtitleLater,
        ));
        items.push((
            pholix_ui::t!("player.local_subtitle").to_owned(),
            pholix_ui::Tap::PlayerLocalSubtitle,
        ));
        items.push((
            pholix_ui::t!("player.translate_subtitle").to_owned(),
            pholix_ui::Tap::PlayerSubtitleTranslate,
        ));
        items.push((
            if state.danmaku_on {
                pholix_ui::t!("player.danmaku_on").to_owned()
            } else {
                pholix_ui::t!("player.danmaku_off").to_owned()
            },
            pholix_ui::Tap::PlayerDanmaku,
        ));
        if let Some(label) = state.danmaku_track_label() {
            items.push((label, pholix_ui::Tap::PlayerDanmakuTrack));
        }
        items.push((
            pholix_ui::t!("danmaku_search.title").to_owned(),
            pholix_ui::Tap::PlayerDanmakuSearch,
        ));
        items.push((
            pholix_ui::t!("player.slower").to_owned(),
            pholix_ui::Tap::PlayerSlower,
        ));
        items.push((
            pholix_ui::t!("player.faster").to_owned(),
            pholix_ui::Tap::PlayerFaster,
        ));
        items.push((
            view::scale_label(state.scale_mode()).to_owned(),
            pholix_ui::Tap::PlayerScale,
        ));
        items.push((
            pholix_ui::t!("player.audio_effect").to_owned(),
            pholix_ui::Tap::PlayerAudioEffect,
        ));
        // 音轨翻译与「更多设置」面板同一口径：PCM 出声能力可用时才给入口。
        if state.audio_pcm_available() {
            items.push((
                pholix_ui::t!("player.voice_subtitle").to_owned(),
                pholix_ui::Tap::PlayerVoiceSubtitle,
            ));
        }
        items.push((
            pholix_ui::t!("player.share").to_owned(),
            pholix_ui::Tap::PlayerShare,
        ));
        if state
            .media
            .as_ref()
            .is_some_and(|clip| clip.can_enter_picture_in_picture() || clip.is_picture_in_picture())
        {
            items.push((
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
            ));
        }
        items.push((
            pholix_ui::t!("player.opening").to_owned(),
            pholix_ui::Tap::PlayerOpening,
        ));
        items.push((
            pholix_ui::t!("player.ending").to_owned(),
            pholix_ui::Tap::PlayerEnding,
        ));
        if state.detail.is_some() {
            items.push((
                pholix_ui::t!("player.prev_episode").to_owned(),
                pholix_ui::Tap::PlayerPrev,
            ));
            items.push((
                pholix_ui::t!("player.next_episode").to_owned(),
                pholix_ui::Tap::PlayerNext,
            ));
        }
    }
    items.push((pholix_ui::t!("app.back").to_owned(), pholix_ui::Tap::Back));
    items
}

/// 播放失败时的遥控菜单：重试 / 换源 / 返回；换源进行中只剩返回。
fn player_remote_error_items(state: &AppState) -> Vec<PlayerRemoteItem> {
    if state.fallback_stage.is_some() {
        return vec![(pholix_ui::t!("app.back").to_owned(), pholix_ui::Tap::Back)];
    }
    let mut items = vec![(
        pholix_ui::t!("app.retry").to_owned(),
        pholix_ui::Tap::PlayerRetry,
    )];
    if !state.player_from_live && state.detail.is_some() && !state.fallback_exhausted {
        items.push((
            pholix_ui::t!("player.switch_source").to_owned(),
            pholix_ui::Tap::PlayerSwitchSource,
        ));
    }
    items.push((pholix_ui::t!("app.back").to_owned(), pholix_ui::Tap::Back));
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

    /// 遥控菜单上下移动；到边界保持不动，仍算已处理。
    pub(crate) fn move_player_remote_menu(&mut self, down: bool) -> bool {
        let Some(cursor) = self.player_remote_menu else {
            return false;
        };
        let len = player_remote_items(self).len();
        if len == 0 {
            self.player_remote_menu = None;
            return true;
        }
        let cursor = cursor.min(len - 1);
        let next = if down {
            (cursor + 1).min(len - 1)
        } else {
            cursor.saturating_sub(1)
        };
        self.player_remote_menu = Some(next);
        true
    }

    /// Enter：执行当前项；动作切走屏幕（选集/线路/音效/返回）时收起菜单。
    pub(crate) fn activate_player_remote_menu(&mut self) -> bool {
        let Some(cursor) = self.player_remote_menu else {
            return false;
        };
        let Some((_, tap)) = player_remote_items(self).get(cursor).cloned() else {
            self.player_remote_menu = None;
            return true;
        };
        let handled = self.apply_tap(tap);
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

    #[test]
    fn remote_menu_lists_episodes_lines_subtitle_and_danmaku() {
        let state = player_state();
        let taps: Vec<pholix_ui::Tap> = player_remote_items(&state)
            .into_iter()
            .map(|(_, tap)| tap)
            .collect();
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
        let lines = player_remote_items(&state)
            .iter()
            .position(|(_, tap)| *tap == pholix_ui::Tap::PlayerLines)
            .expect("菜单里应有线路项");
        state.player_remote_menu = Some(lines);
        assert!(state.activate_player_remote_menu());
        assert_eq!(state.screen, Screen::Picker);
        assert_eq!(state.picker, Some(PickerKind::Flag));
        assert_eq!(state.player_remote_menu, None);
    }

    #[test]
    fn remote_menu_error_state_offers_retry_switch_and_back() {
        let mut state = player_state();
        state.error = Some("播放失败".to_owned());
        let taps: Vec<pholix_ui::Tap> = player_remote_items(&state)
            .into_iter()
            .map(|(_, tap)| tap)
            .collect();
        assert_eq!(
            taps,
            vec![
                pholix_ui::Tap::PlayerRetry,
                pholix_ui::Tap::PlayerSwitchSource,
                pholix_ui::Tap::Back
            ]
        );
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

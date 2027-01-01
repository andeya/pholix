//! 点击与激活：把 Tap/Enter 落到具体页面动作。

use super::*;

impl AppState {
    /// 只创建一次播放器：场景可重复进入，重复 `play` 不会叠加解码线程。
    pub(crate) fn ensure_media(&mut self) {
        if self.media.is_some() {
            return;
        }
        let bytes: Arc<[u8]> = Arc::from(DEMO_CLIP);
        let clip = Player::stream(MediaStream::from_bytes(bytes, "video/mp4", "mp4"));
        clip.set_volume(f32::from(self.settings.volume()) / 100.0);
        clip.set_looping(true);
        clip.play();
        self.media = Some(clip);
    }
    /// 从系统剪贴板读取配置地址并立即导入；非法内容在首页空态给出提示。
    pub(crate) fn paste_config_url(&mut self, tx: &mut Tx) -> bool {
        tx.read_clipboard(|state: &mut AppState, content, tx| {
            let url = content.text().trim();
            if !is_config_url(url) {
                state
                    .home
                    .set_config_error(Some(pholix_ui::t!("home.empty_paste_invalid").to_owned()));
                tx.request_poll();
                return;
            }
            state.settings.set_config_url(url.to_owned());
            save_settings(state.settings.settings());
            state.reload_config();
            tx.request_poll();
        });
        true
    }

    /// 从详情页当前剧集起播；解析/JX 留给后续引擎选择。
    /// 当前页选中项的默认动作（Enter 或点击）。
    pub(crate) fn activate(&mut self) -> bool {
        match self.screen {
            Screen::Home | Screen::Browse | Screen::List => self.activate_browse(),
            Screen::Player
            | Screen::Detail
            | Screen::Picker
            | Screen::Live
            | Screen::Epg
            | Screen::VoiceSubtitle => self.activate_playback(),
            Screen::Settings
            | Screen::SubtitleServices
            | Screen::TranslationServices
            | Screen::TranslationServiceEdit
            | Screen::ChatGptAccount
            | Screen::Keys => self.activate_services(),
            _ => self.activate_modal(),
        }
    }
    pub(crate) fn activate_browse(&mut self) -> bool {
        match self.screen {
            Screen::Home => {
                if let Some(index) = self.home_menu {
                    return self.open_home_menu(index);
                }
                if self.home.tab_focus() {
                    return self.home_tab_activate();
                }
                if self.home.active_tab() > 0 {
                    return self.open_selected_vod();
                }
                match self.home.selected_poster() {
                    Some(index) => self.home.select(index) && self.open_home_poster(index),
                    None => false,
                }
            }
            Screen::Browse => {
                if self.browse_site_cursor.is_some() {
                    return self.activate_browse_site();
                }
                self.selected_category();
                self.open_selected_category()
            }
            _ => self.open_selected_vod(),
        }
    }
    pub(crate) fn activate_playback(&mut self) -> bool {
        match self.screen {
            Screen::Player => {
                if self.player_remote_menu.is_some() {
                    return self.activate_player_remote_menu();
                }
                let Some(clip) = self.media.as_ref() else {
                    return false;
                };
                if clip.state() == rune::PlayerState::Playing {
                    clip.pause();
                } else {
                    clip.play();
                }
                true
            }
            Screen::Detail | Screen::Picker => self.play_selected(),
            Screen::Live => self.play_channel(),
            Screen::Epg => self.play_epg_selected(),
            Screen::VoiceSubtitle => self.voice_toggle(),
            _ => false,
        }
    }
    pub(crate) fn activate_services(&mut self) -> bool {
        match self.screen {
            // 进分组/改开关不一定产生 action；只要设置页消费了这次 Enter 就算已处理。
            Screen::Settings => {
                if !self.settings.activate() {
                    return false;
                }
                self.handle_settings_action();
                true
            }
            Screen::Keys => false,
            Screen::SubtitleServices => self.toggle_subtitle_service(),
            Screen::TranslationServices => self.activate_translation_service(),
            Screen::TranslationServiceEdit => self
                .translation_edit
                .as_mut()
                .is_some_and(TranslationServiceEditState::activate),
            _ => self.activate_chatgpt_account(),
        }
    }
    pub(crate) fn activate_modal(&mut self) -> bool {
        match self.screen {
            // 焦点不在输入框时的确认键（电视遥控器）：有结果就打开选中的那条，没有就搜索。
            Screen::Search => self.search.as_mut().is_some_and(SearchState::activate),
            Screen::Me => self.activate_me(),
            Screen::History => self.play_history(),
            Screen::Favorites => self.open_favorite(),
            Screen::Cast => self.cast_selected(),
            Screen::Dialog => self.dialog_activate(),
            Screen::DanmakuSearch => self
                .danmaku_search_page
                .as_mut()
                .is_some_and(DanmakuSearchState::submit),
            _ => false,
        }
    }
    /// 消费一次点击：按屏幕族分派，落到具体行。
    pub(crate) fn apply_tap(&mut self, tap: pholix_ui::Tap) -> bool {
        self.note_player_interaction();
        match tap {
            pholix_ui::Tap::Nav(target) => return self.navigate_nav(target),
            pholix_ui::Tap::Back => return self.back(),
            pholix_ui::Tap::ErrorRetry => return self.retry_failed(),
            pholix_ui::Tap::OpenSources => return self.open_sources(),
            pholix_ui::Tap::SourceToggle(index) => return self.toggle_source(index),
            pholix_ui::Tap::SourceOpen(index) => return self.open_directory_source(index),
            pholix_ui::Tap::OpenSettings => return self.open_settings(),
            pholix_ui::Tap::ReloadConfig => return self.reload_config(),
            pholix_ui::Tap::OpenConfigUrl => return self.open_config_url(),
            pholix_ui::Tap::OpenSearch => return self.open_search(),
            pholix_ui::Tap::OpenFavorites => return self.open_favorites(),
            pholix_ui::Tap::OpenHistory => return self.open_history(),
            pholix_ui::Tap::OpenBrowse => return self.open_browse(),
            pholix_ui::Tap::BrowseSite(index) => return self.browse_site(index),
            pholix_ui::Tap::LiveRetry => {
                self.live_error = None;
                return self.start_live_load();
            }
            pholix_ui::Tap::SaveEdit => return self.save_active_edit(),
            _ => {}
        }
        if self.screen == Screen::Settings && self.plugins.is_some() {
            match tap {
                pholix_ui::Tap::Plugin(index) => {
                    return self
                        .plugins
                        .as_mut()
                        .is_some_and(|plugins| plugins.select(index));
                }
                pholix_ui::Tap::PluginDetail => {
                    return self
                        .plugins
                        .as_mut()
                        .is_some_and(PluginsState::toggle_detail);
                }
                pholix_ui::Tap::PluginClear => return self.clear_selected_plugin(),
                _ => {}
            }
        }
        match self.screen {
            Screen::Home | Screen::Browse | Screen::List | Screen::Detail => self.tap_catalog(tap),
            Screen::Player | Screen::Picker => self.tap_playback(tap),
            Screen::Live | Screen::Epg => self.tap_guide(tap),
            Screen::Search | Screen::DanmakuSearch => self.tap_find(tap),
            Screen::Me => match tap {
                pholix_ui::Tap::MeRow(index) => self.me.select(index) && self.activate_me(),
                _ => false,
            },
            Screen::History | Screen::Favorites => self.tap_library(tap),
            Screen::Settings
            | Screen::SubtitleServices
            | Screen::TranslationServices
            | Screen::TranslationServiceEdit
            | Screen::ChatGptAccount => self.tap_services(tap),
            Screen::Cast | Screen::Dialog | Screen::Web => self.tap_modal(tap),
            _ => false,
        }
    }
    pub(crate) fn tap_catalog(&mut self, tap: pholix_ui::Tap) -> bool {
        match self.screen {
            Screen::Home => self.tap_home(tap),
            Screen::Browse => self.tap_browse(tap),
            Screen::List => self.tap_list(tap),
            Screen::Detail => self.tap_detail(tap),
            _ => false,
        }
    }
    pub(crate) fn tap_home(&mut self, tap: pholix_ui::Tap) -> bool {
        match tap {
            pholix_ui::Tap::Depot(index) => {
                self.depot.as_mut().is_some_and(|depot| depot.select(index)) && self.open_depot()
            }
            pholix_ui::Tap::HomePoster(index) => self.open_home_poster(index),
            pholix_ui::Tap::CardPlay(index) => self.open_card_play(index),
            pholix_ui::Tap::HomeHistory(index) => self.open_home_history_detail(index),
            pholix_ui::Tap::HomeHistoryResume(index) => self.play_home_history(index),
            pholix_ui::Tap::HomeMenu(index) => self.open_home_menu(index),
            pholix_ui::Tap::HomeTab(index) => self.home_select_tab(index),
            pholix_ui::Tap::CardFavorite(index) => self.toggle_card_favorite(index),
            pholix_ui::Tap::GlobalSearch(index) => self.global_search_card(index),
            pholix_ui::Tap::List(index) => self.open_vod_at(index),
            pholix_ui::Tap::ListMore => self.load_more(),
            _ => false,
        }
    }
    pub(crate) fn tap_browse(&mut self, tap: pholix_ui::Tap) -> bool {
        match tap {
            pholix_ui::Tap::Category(index) => {
                let _ = self.browse.select(index);
                self.activate()
            }
            pholix_ui::Tap::Filter(category, filter) => {
                let _ = self.browse.select(category);
                self.browse.cycle_filter(filter)
            }
            _ => false,
        }
    }
    pub(crate) fn tap_list(&mut self, tap: pholix_ui::Tap) -> bool {
        match tap {
            pholix_ui::Tap::CardPlay(index) => self.open_card_play(index),
            pholix_ui::Tap::CardFavorite(index) => self.toggle_card_favorite(index),
            pholix_ui::Tap::GlobalSearch(index) => self.global_search_card(index),
            pholix_ui::Tap::List(index) => self.open_vod_at(index),
            pholix_ui::Tap::ListMore => self.load_more(),
            _ => false,
        }
    }
    pub(crate) fn tap_detail(&mut self, tap: pholix_ui::Tap) -> bool {
        match tap {
            pholix_ui::Tap::DetailFavorite => self.toggle_favorite(),
            pholix_ui::Tap::DetailPlotToggle => {
                self.detail.as_mut().is_some_and(DetailState::toggle_plot)
            }
            pholix_ui::Tap::DetailLineMenu => self
                .detail
                .as_mut()
                .is_some_and(DetailState::toggle_line_menu),
            pholix_ui::Tap::Flag(index) => {
                if !self
                    .detail
                    .as_mut()
                    .is_some_and(|detail| detail.select_flag(index))
                {
                    return false;
                }
                self.sync_detail_line_site();
                true
            }
            pholix_ui::Tap::LineGroup(index) => self
                .detail
                .as_mut()
                .is_some_and(|detail| detail.toggle_line_group(index)),
            pholix_ui::Tap::EpisodeRange(range) => self
                .detail
                .as_mut()
                .is_some_and(|detail| detail.select_episode_range(range)),
            pholix_ui::Tap::Episode(index) => {
                self.detail
                    .as_mut()
                    .is_some_and(|detail| detail.select_episode(index))
                    && self.activate()
            }
            _ => false,
        }
    }
    pub(crate) fn tap_playback(&mut self, tap: pholix_ui::Tap) -> bool {
        match self.screen {
            Screen::Picker => self.tap_picker(tap),
            _ => self.tap_player(tap),
        }
    }
    pub(crate) fn tap_player(&mut self, tap: pholix_ui::Tap) -> bool {
        match tap {
            pholix_ui::Tap::PlayerToggle
            | pholix_ui::Tap::PlayerPrev
            | pholix_ui::Tap::PlayerNext
            | pholix_ui::Tap::PlayerStep(_)
            | pholix_ui::Tap::PlayerSeekBy(_)
            | pholix_ui::Tap::PlayerSpeed
            | pholix_ui::Tap::PlayerFaster
            | pholix_ui::Tap::PlayerSlower => self.tap_transport(tap),
            pholix_ui::Tap::PlayerSubtitle
            | pholix_ui::Tap::PlayerSubtitleTrack
            | pholix_ui::Tap::PlayerSubtitleTranslate
            | pholix_ui::Tap::PlayerSubtitleEarlier
            | pholix_ui::Tap::PlayerSubtitleLater => self.tap_subtitle_row(tap),
            pholix_ui::Tap::PlayerDanmaku
            | pholix_ui::Tap::PlayerDanmakuTrack
            | pholix_ui::Tap::PlayerDanmakuSearch => self.tap_danmaku_row(tap),
            pholix_ui::Tap::PlayerOpening
            | pholix_ui::Tap::PlayerOpeningReset
            | pholix_ui::Tap::PlayerEnding
            | pholix_ui::Tap::PlayerEndingReset
            | pholix_ui::Tap::PlayerSkipSheet
            | pholix_ui::Tap::PlayerOpeningDuration(_)
            | pholix_ui::Tap::PlayerEndingDuration(_)
            | pholix_ui::Tap::PlayerOpeningApply
            | pholix_ui::Tap::PlayerEndingApply => self.tap_marks(tap),
            pholix_ui::Tap::PlayerRetry => self.player_retry(),
            pholix_ui::Tap::PlayerSwitchSource => self.retry_source_fallback(),
            _ => self.tap_player_options(tap),
        }
    }
    pub(crate) fn tap_transport(&mut self, tap: pholix_ui::Tap) -> bool {
        match tap {
            pholix_ui::Tap::PlayerToggle => {
                toggle_playback(self);
                true
            }
            pholix_ui::Tap::PlayerPrev => self.step_episode(false),
            pholix_ui::Tap::PlayerNext => self.step_episode(true),
            pholix_ui::Tap::PlayerStep(frames) => {
                let Some(clip) = self.media.as_ref() else {
                    return false;
                };
                clip.step(frames);
                true
            }
            pholix_ui::Tap::PlayerSeekBy(seconds) => self.seek_by(f64::from(seconds)),
            pholix_ui::Tap::PlayerSpeed => self.cycle_rate(),
            pholix_ui::Tap::PlayerFaster => self.change_rate(0.25),
            pholix_ui::Tap::PlayerSlower => self.change_rate(-0.25),
            _ => false,
        }
    }
    pub(crate) fn tap_subtitle_row(&mut self, tap: pholix_ui::Tap) -> bool {
        match tap {
            pholix_ui::Tap::PlayerSubtitle => toggle_play_pref(self, PlayPref::Subtitle),
            pholix_ui::Tap::PlayerSubtitleTrack => self.cycle_subtitle(),
            pholix_ui::Tap::PlayerSubtitleTranslate => {
                self.translate_subtitles();
                true
            }
            pholix_ui::Tap::PlayerSubtitleEarlier => {
                self.adjust_subtitle_delay(-0.5);
                true
            }
            pholix_ui::Tap::PlayerSubtitleLater => {
                self.adjust_subtitle_delay(0.5);
                true
            }
            _ => false,
        }
    }
    pub(crate) fn tap_danmaku_row(&mut self, tap: pholix_ui::Tap) -> bool {
        match tap {
            pholix_ui::Tap::PlayerDanmaku => toggle_play_pref(self, PlayPref::Danmaku),
            pholix_ui::Tap::PlayerDanmakuTrack => self.cycle_danmaku(),
            pholix_ui::Tap::PlayerDanmakuSearch => self.open_danmaku_search(),
            _ => false,
        }
    }
    pub(crate) fn tap_marks(&mut self, tap: pholix_ui::Tap) -> bool {
        match tap {
            pholix_ui::Tap::PlayerOpening => self.mark_opening(),
            pholix_ui::Tap::PlayerOpeningReset => self.reset_skip(SkipSide::Opening),
            pholix_ui::Tap::PlayerEnding => self.mark_ending(),
            pholix_ui::Tap::PlayerEndingReset => self.reset_skip(SkipSide::Ending),
            pholix_ui::Tap::PlayerSkipSheet => self.toggle_player_skip_sheet(),
            pholix_ui::Tap::PlayerOpeningDuration(seconds) => {
                self.set_skip_duration(SkipSide::Opening, seconds)
            }
            pholix_ui::Tap::PlayerEndingDuration(seconds) => {
                self.set_skip_duration(SkipSide::Ending, seconds)
            }
            pholix_ui::Tap::PlayerOpeningApply => self.apply_skip_input(SkipSide::Opening),
            pholix_ui::Tap::PlayerEndingApply => self.apply_skip_input(SkipSide::Ending),
            _ => false,
        }
    }
    pub(crate) fn tap_player_options(&mut self, tap: pholix_ui::Tap) -> bool {
        match tap {
            pholix_ui::Tap::PlayerScale => self.cycle_scale(),
            pholix_ui::Tap::PlayerAudioTrack => self.cycle_audio_track(),
            pholix_ui::Tap::PlayerVoiceSubtitle => self.open_voice_subtitle(),
            pholix_ui::Tap::VoiceToggle => self.voice_toggle(),
            pholix_ui::Tap::VoiceLanguage => self.voice.cycle_language(1),
            pholix_ui::Tap::PlayerMute => self.toggle_player_mute(),
            pholix_ui::Tap::PlayerPip => self.toggle_picture_in_picture(),
            pholix_ui::Tap::PlayerEpisodes => self.open_picker(PickerKind::Episode),
            pholix_ui::Tap::PlayerLines => self.open_picker(PickerKind::Flag),
            pholix_ui::Tap::PlayerRevSort => self.toggle_rev_sort(),
            pholix_ui::Tap::PlayerRevPlay => self.toggle_rev_play(),
            pholix_ui::Tap::PlayerMore => {
                self.player_more = !self.player_more;
                true
            }
            pholix_ui::Tap::PlayerFavorite => self.toggle_player_favorite(),
            pholix_ui::Tap::PlayerCast => {
                self.open_cast();
                true
            }
            pholix_ui::Tap::PlayerInfo => self.toggle_player_info(),
            pholix_ui::Tap::PlayerScaleMode(mode) => self.set_scale(mode),
            pholix_ui::Tap::PlayerSleep(minutes) => self.set_player_sleep(minutes),
            pholix_ui::Tap::PlayerRate(rate) => self.set_player_rate(f32::from(rate) / 10.0),
            pholix_ui::Tap::PlayerHoldSpeed(rate) => {
                self.set_player_hold_speed(f32::from(rate) / 10.0)
            }
            pholix_ui::Tap::PlayerSkipSilence => self.toggle_skip_silence(),
            pholix_ui::Tap::PlayerReplay => self.replay_player(),
            pholix_ui::Tap::PlayerPlayMode(index) => {
                PlayMode::from_index(index).is_some_and(|mode| self.select_play_mode(mode))
            }
            pholix_ui::Tap::PlayerPlayModeNext => self.cycle_play_mode(),
            pholix_ui::Tap::PlayerSubtitleStyle => self.toggle_player_subtitle_style(),
            pholix_ui::Tap::GradeOpen => self.toggle_player_grade_sheet(),
            pholix_ui::Tap::Grade(index, level) => {
                self.set_player_grade(super::player::GradeChange::Level(index, level))
            }
            pholix_ui::Tap::GradeReset => self.set_player_grade(super::player::GradeChange::Reset),
            pholix_ui::Tap::SubtitleStyleSize(size) => {
                self.set_player_subtitle_style(super::player::SubtitleStyleChange::Size(size))
            }
            pholix_ui::Tap::SubtitleStyleBottom(bottom) => {
                self.set_player_subtitle_style(super::player::SubtitleStyleChange::Bottom(bottom))
            }
            pholix_ui::Tap::SubtitleStyleColor(color) => {
                self.set_player_subtitle_style(super::player::SubtitleStyleChange::Color(color))
            }
            pholix_ui::Tap::SubtitleStyleBackground(on) => {
                self.set_player_subtitle_style(super::player::SubtitleStyleChange::Background(on))
            }
            pholix_ui::Tap::SubtitleStyleEdge(edge) => {
                self.set_player_subtitle_style(super::player::SubtitleStyleChange::Edge(edge))
            }
            pholix_ui::Tap::SubtitleStyleFontPick => {
                self.set_player_subtitle_style(super::player::SubtitleStyleChange::FontPick)
            }
            pholix_ui::Tap::SubtitleStyleFontReset => {
                self.set_player_subtitle_style(super::player::SubtitleStyleChange::FontReset)
            }
            pholix_ui::Tap::SubtitleStyleReset => {
                self.set_player_subtitle_style(super::player::SubtitleStyleChange::Reset)
            }
            pholix_ui::Tap::PlayerDanmakuStyle => self.toggle_player_danmaku_style(),
            pholix_ui::Tap::DanmakuStyleScale(scale) => {
                self.set_player_danmaku_style(super::player::DanmakuStyleChange::Scale(scale))
            }
            pholix_ui::Tap::DanmakuStyleAlpha(alpha) => {
                self.set_player_danmaku_style(super::player::DanmakuStyleChange::Alpha(alpha))
            }
            pholix_ui::Tap::DanmakuStyleSeconds(seconds) => {
                self.set_player_danmaku_style(super::player::DanmakuStyleChange::Seconds(seconds))
            }
            pholix_ui::Tap::DanmakuStyleShow(which, on) => {
                self.set_player_danmaku_style(super::player::DanmakuStyleChange::Show(which, on))
            }
            pholix_ui::Tap::DanmakuStyleEdge(edge) => {
                self.set_player_danmaku_style(super::player::DanmakuStyleChange::Edge(edge))
            }
            pholix_ui::Tap::DanmakuStyleBold(on) => {
                self.set_player_danmaku_style(super::player::DanmakuStyleChange::Bold(on))
            }
            pholix_ui::Tap::DanmakuStyleReset => {
                self.set_player_danmaku_style(super::player::DanmakuStyleChange::Reset)
            }
            _ => false,
        }
    }
    pub(crate) fn tap_picker(&mut self, tap: pholix_ui::Tap) -> bool {
        match tap {
            pholix_ui::Tap::Flag(index) => {
                let Some(detail) = self.detail.as_mut() else {
                    return false;
                };
                let _ = detail.select_flag(index);
                self.sync_detail_line_site();
                // 选集浮层里的线路标签只切换线路，留在浮层里继续挑剧集。
                if self.picker == Some(PickerKind::Episode) {
                    return true;
                }
            }
            pholix_ui::Tap::LineGroup(index) => {
                return self
                    .detail
                    .as_mut()
                    .is_some_and(|detail| detail.toggle_line_group(index));
            }
            pholix_ui::Tap::Episode(index) => {
                let Some(detail) = self.detail.as_mut() else {
                    return false;
                };
                let _ = detail.select_episode(index);
            }
            pholix_ui::Tap::EpisodeRange(range) => {
                return self
                    .detail
                    .as_mut()
                    .is_some_and(|detail| detail.select_episode_range(range));
            }
            _ => return false,
        }
        self.play_selected()
    }
    pub(crate) fn tap_guide(&mut self, tap: pholix_ui::Tap) -> bool {
        match self.screen {
            Screen::Epg => self.tap_epg(tap),
            _ => self.tap_live(tap),
        }
    }
    pub(crate) fn tap_live(&mut self, tap: pholix_ui::Tap) -> bool {
        match tap {
            pholix_ui::Tap::LiveSource => self.switch_live_source(1),
            pholix_ui::Tap::LiveGroup => {
                let moved = self
                    .live
                    .as_mut()
                    .is_some_and(LiveState::move_group_forward);
                if moved {
                    self.reset_covers();
                    self.queue_live_covers();
                    self.refresh_live_programs();
                }
                moved
            }
            pholix_ui::Tap::LiveGroupAt(index) => {
                let changed = self
                    .live
                    .as_mut()
                    .is_some_and(|live| live.select_group(index));
                if changed {
                    self.reset_covers();
                    self.queue_live_covers();
                    self.refresh_live_programs();
                }
                changed
            }
            pholix_ui::Tap::Live(index) => {
                let selected = self
                    .live
                    .as_mut()
                    .is_some_and(|live| live.select_channel(index));
                if selected {
                    self.refresh_live_programs();
                }
                selected && self.activate()
            }
            _ => false,
        }
    }
    pub(crate) fn tap_epg(&mut self, tap: pholix_ui::Tap) -> bool {
        match tap {
            pholix_ui::Tap::Epg(index) => {
                self.epg_state.as_mut().is_some_and(|epg| epg.select(index))
                    && self.play_epg_selected()
            }
            _ => false,
        }
    }
    pub(crate) fn tap_find(&mut self, tap: pholix_ui::Tap) -> bool {
        match self.screen {
            Screen::DanmakuSearch => self.tap_danmaku_search(tap),
            _ => self.tap_search(tap),
        }
    }
    pub(crate) fn tap_search(&mut self, tap: pholix_ui::Tap) -> bool {
        match tap {
            pholix_ui::Tap::CardPlay(index) => self.open_card_play(index),
            pholix_ui::Tap::CardFavorite(index) => self.toggle_card_favorite(index),
            pholix_ui::Tap::GlobalSearch(index) => self.global_search_card(index),
            pholix_ui::Tap::Search(index) => self.handle_search_action(SearchAction::Open(index)),
            _ => false,
        }
    }
    pub(crate) fn tap_danmaku_search(&mut self, tap: pholix_ui::Tap) -> bool {
        match tap {
            pholix_ui::Tap::DanmakuSearchSubmit => self
                .danmaku_search_page
                .as_mut()
                .is_some_and(DanmakuSearchState::submit),
            pholix_ui::Tap::DanmakuSearchSettings => self.open_danmaku_api_setting(),
            pholix_ui::Tap::DanmakuResult(index) => {
                let selected = self.danmaku_search_page.as_mut().and_then(|page| {
                    if page.select(index) {
                        page.selected().cloned()
                    } else {
                        None
                    }
                });
                selected.is_some_and(|item| self.select_manual_danmaku(&item))
            }
            _ => false,
        }
    }
    pub(crate) fn tap_library(&mut self, tap: pholix_ui::Tap) -> bool {
        match tap {
            pholix_ui::Tap::LibraryUndo => return self.undo_library_delete(),
            pholix_ui::Tap::LibrarySort => return self.toggle_library_sort(),
            pholix_ui::Tap::LibraryGroup => return self.toggle_library_group(),
            pholix_ui::Tap::LibraryClearQuery => return self.clear_library_query(),
            _ => {}
        }
        match self.screen {
            Screen::Favorites => self.tap_favorites(tap),
            _ => self.tap_history(tap),
        }
    }
    pub(crate) fn tap_history(&mut self, tap: pholix_ui::Tap) -> bool {
        match tap {
            pholix_ui::Tap::HistoryClear => self.clear_library(),
            pholix_ui::Tap::HistoryDeleteAt(index) => self.delete_history_at(index),
            pholix_ui::Tap::HistoryDetail(index) => {
                self.history_state
                    .as_mut()
                    .is_some_and(|history| history.select(index))
                    && self.open_history_detail()
            }
            pholix_ui::Tap::History(index) => {
                self.history_state
                    .as_mut()
                    .is_some_and(|history| history.select(index))
                    && self.activate()
            }
            _ => false,
        }
    }
    pub(crate) fn tap_favorites(&mut self, tap: pholix_ui::Tap) -> bool {
        match tap {
            pholix_ui::Tap::CardPlay(index) => self.open_card_play(index),
            pholix_ui::Tap::FavoriteClear => self.clear_library(),
            pholix_ui::Tap::FavoriteDeleteAt(index) => self.delete_favorite_at(index),
            pholix_ui::Tap::Favorite(index) => {
                self.favorites_state
                    .as_mut()
                    .is_some_and(|favorites| favorites.select(index))
                    && self.activate()
            }
            _ => false,
        }
    }
    pub(crate) fn tap_services(&mut self, tap: pholix_ui::Tap) -> bool {
        match self.screen {
            Screen::Settings => self.tap_settings(tap),
            Screen::SubtitleServices => self.tap_subtitle_services(tap),
            Screen::ChatGptAccount => self.tap_chatgpt(tap),
            _ => self.tap_translation(tap),
        }
    }
    pub(crate) fn tap_settings(&mut self, tap: pholix_ui::Tap) -> bool {
        match tap {
            pholix_ui::Tap::Settings(index) => self.settings.select(index) && self.activate(),
            pholix_ui::Tap::SettingsGroup(index) => {
                if !self.settings.open_group(index) {
                    return false;
                }
                self.handle_settings_action();
                true
            }
            _ => false,
        }
    }
    pub(crate) fn tap_subtitle_services(&mut self, tap: pholix_ui::Tap) -> bool {
        match tap {
            pholix_ui::Tap::SubtitleService(index) => {
                if let Some(page) = self.subtitle_services.as_mut() {
                    page.select(index);
                }
                self.toggle_subtitle_service()
            }
            _ => false,
        }
    }
    pub(crate) fn tap_translation(&mut self, tap: pholix_ui::Tap) -> bool {
        match tap {
            pholix_ui::Tap::TranslationService(index) => {
                if let Some(page) = self.translation_services.as_mut() {
                    page.select(index);
                }
                self.activate_translation_service()
            }
            pholix_ui::Tap::TranslationModel(index) => self
                .translation_edit
                .as_mut()
                .is_some_and(|edit| edit.select_model(index)),
            pholix_ui::Tap::TranslationTest => self.test_translation_service(),
            pholix_ui::Tap::TranslationAutoSort => self.start_translation_sort(),
            pholix_ui::Tap::TranslationMoveUp => self.move_translation_service(-1),
            pholix_ui::Tap::TranslationMoveDown => self.move_translation_service(1),
            _ => false,
        }
    }
    pub(crate) fn tap_chatgpt(&mut self, tap: pholix_ui::Tap) -> bool {
        match tap {
            pholix_ui::Tap::ChatGptProfile(index) => {
                self.chatgpt_page
                    .as_mut()
                    .is_some_and(|page| page.sign_in_profile(index))
                    && self.handle_chatgpt_action()
            }
            pholix_ui::Tap::ChatGptSignIn => {
                self.chatgpt_page
                    .as_mut()
                    .is_some_and(ChatGptAccountState::sign_in_new)
                    && self.handle_chatgpt_action()
            }
            pholix_ui::Tap::ChatGptCancel => {
                self.chatgpt_page
                    .as_mut()
                    .is_some_and(ChatGptAccountState::cancel)
                    && self.handle_chatgpt_action()
            }
            pholix_ui::Tap::ChatGptSignOut => {
                self.chatgpt_page
                    .as_mut()
                    .is_some_and(ChatGptAccountState::sign_out)
                    && self.handle_chatgpt_action()
            }
            pholix_ui::Tap::ChatGptUsage => {
                self.chatgpt_page
                    .as_mut()
                    .is_some_and(ChatGptAccountState::open_usage)
                    && self.handle_chatgpt_action()
            }
            _ => false,
        }
    }
    pub(crate) fn tap_modal(&mut self, tap: pholix_ui::Tap) -> bool {
        match self.screen {
            Screen::Cast => self.tap_cast(tap),
            Screen::Web => self.tap_web(tap),
            _ => self.tap_dialog(tap),
        }
    }
    pub(crate) fn tap_cast(&mut self, tap: pholix_ui::Tap) -> bool {
        match tap {
            pholix_ui::Tap::Cast(index) => self.cast.select(index) && self.cast_selected(),
            pholix_ui::Tap::CastVolumeDown => self.cast_volume(-10),
            pholix_ui::Tap::CastVolumeUp => self.cast_volume(10),
            pholix_ui::Tap::CastMute => self.cast_mute(),
            pholix_ui::Tap::CastSeekBack => self.cast_seek(-10),
            pholix_ui::Tap::CastSeekForward => self.cast_seek(10),
            pholix_ui::Tap::CastStop => self.cast_stop(),
            _ => false,
        }
    }
    pub(crate) fn tap_dialog(&mut self, tap: pholix_ui::Tap) -> bool {
        match tap {
            pholix_ui::Tap::DialogField(index) => self.dialog_select(index),
            pholix_ui::Tap::DialogButton(index) => {
                self.dialog_select(
                    self.dialog
                        .as_ref()
                        .map_or(index, |dialog| dialog.fields.len())
                        + index,
                ) && self.dialog_activate()
            }
            _ => false,
        }
    }
    pub(crate) fn tap_web(&mut self, tap: pholix_ui::Tap) -> bool {
        match tap {
            pholix_ui::Tap::WebClose => self.close_web(),
            pholix_ui::Tap::WebComplete => self.complete_web_login(),
            _ => false,
        }
    }
}

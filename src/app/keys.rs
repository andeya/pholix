//! 键盘与遥控输入：独占屏幕、播放叠加、方向与字符快捷键的分派。
//!
//! 所有函数只读写 `AppState` 的字段，不持有额外状态；`on_key` 是唯一入口。

use super::*;

/// 方向与动作键；`None` 表示不是这类命令。
#[cfg(not(target_arch = "wasm32"))]
pub(super) fn remote_nav_key(command: &pholix_remote::Command) -> Option<Key> {
    use pholix_remote::Command;
    Some(match command {
        Command::Up => Key::Up,
        Command::Down => Key::Down,
        Command::Left => Key::Left,
        Command::Right => Key::Right,
        Command::Enter => Key::Enter,
        Command::Back => Key::Escape,
        Command::Menu => Key::ContextMenu,
        Command::Digit(digit) => Key::Text(digit.to_string()),
        _ => return None,
    })
}
/// 媒体键；`None` 表示不是这类命令。
#[cfg(not(target_arch = "wasm32"))]
pub(super) fn remote_media_key(command: &pholix_remote::Command) -> Option<Key> {
    use pholix_remote::Command;
    Some(match command {
        Command::PlayPause => Key::Media(MediaKey::PlayPause),
        Command::Next => Key::Media(MediaKey::Next),
        Command::Previous => Key::Media(MediaKey::Previous),
        Command::FastForward => Key::Media(MediaKey::FastForward),
        Command::Rewind => Key::Media(MediaKey::Rewind),
        _ => return None,
    })
}
pub(super) fn on_key(state: &mut AppState, event: &KeyEvent, tx: &mut Tx) -> bool {
    let handled = on_key_inner(state, event, tx);
    if handled {
        state.note_player_interaction();
        reveal_selection(state, tx);
    }
    handled
}
/// 遥控器移动选中项后把它滚进视口；列表超过一屏时仍能看到焦点。
pub(super) fn reveal_selection(state: &AppState, tx: &mut Tx) {
    let key = match state.screen {
        Screen::Me
        | Screen::Home
        | Screen::Browse
        | Screen::List
        | Screen::Detail
        | Screen::Live
        | Screen::Epg => selection_key_pages(state),
        Screen::History | Screen::Favorites | Screen::Search => selection_key_library(state),
        Screen::Settings
        | Screen::SubtitleServices
        | Screen::TranslationServices
        | Screen::Cast => selection_key_services(state),
        _ => selection_key_overlay(state),
    };
    if let Some(key) = key {
        tx.scroll_into_view(key);
    }
}
fn selection_key_pages(state: &AppState) -> Option<String> {
    match state.screen {
        Screen::Home => match state.home_menu {
            Some(index) => Some(format!("home-menu-{index}")),
            None if state.home.active_tab() > 0 && !state.home.tab_focus() => {
                state.list.as_ref().and_then(ListState::selection_key)
            }
            None => state.home.selection_key(),
        },
        Screen::Me => state.me.selection_key(),
        Screen::Browse => state
            .browse_site_cursor
            .map(|index| format!("browse-site-{index}"))
            .or_else(|| state.browse.selection_key()),
        Screen::List => state.list.as_ref().and_then(ListState::selection_key),
        Screen::Detail => state.detail.as_ref().and_then(DetailState::selection_key),
        Screen::Live => state.live.as_ref().and_then(LiveState::selection_key),
        _ => state.epg_state.as_ref().and_then(EpgState::selection_key),
    }
}
fn selection_key_library(state: &AppState) -> Option<String> {
    match state.screen {
        Screen::History => state
            .history_state
            .as_ref()
            .and_then(HistoryState::selection_key),
        Screen::Favorites => state
            .favorites_state
            .as_ref()
            .and_then(FavoritesState::selection_key),
        _ => state.search.as_ref().and_then(SearchState::selection_key),
    }
}
fn selection_key_services(state: &AppState) -> Option<String> {
    match state.screen {
        Screen::Settings => state
            .plugins
            .as_ref()
            .and_then(PluginsState::selection_key)
            .or_else(|| state.settings.selection_key()),
        Screen::SubtitleServices => state
            .subtitle_services
            .as_ref()
            .and_then(SubtitleServicesState::selection_key),
        Screen::TranslationServices => state
            .translation_services
            .as_ref()
            .and_then(TranslationServicesState::selection_key),
        _ => state.cast.selection_key(),
    }
}
fn selection_key_overlay(state: &AppState) -> Option<String> {
    match state.screen {
        Screen::Player => state
            .player_remote_menu
            .map(|index| format!("player-remote-{index}")),
        Screen::Picker => match (state.picker, state.detail.as_ref()) {
            (Some(PickerKind::Flag), Some(detail)) => detail
                .selected_flag_index()
                .map(|index| format!("flag-{index}")),
            (Some(PickerKind::Episode), Some(detail)) => detail
                .selected_episode_index()
                .map(|index| format!("episode-{index}")),
            _ => None,
        },
        _ => state
            .danmaku_search_page
            .as_ref()
            .and_then(DanmakuSearchState::selection_key),
    }
}
/// 翻译服务列表的 Shift+↑/↓ 手动排序步长。
pub(super) fn translation_reorder_delta(event: &KeyEvent) -> Option<isize> {
    if !event.mods.shift {
        return None;
    }
    match event.key {
        Key::Up => Some(-1),
        Key::Down => Some(1),
        _ => None,
    }
}
/// Key::Down 在各屏幕上的移动。
fn key_down(state: &mut AppState) -> bool {
    match state.screen {
        Screen::Me
        | Screen::Home
        | Screen::Browse
        | Screen::List
        | Screen::Detail
        | Screen::Live
        | Screen::Epg
        | Screen::Picker => key_down_pages(state),
        Screen::History | Screen::Favorites | Screen::Search | Screen::DanmakuSearch => {
            key_down_library(state)
        }
        Screen::Settings | Screen::AudioEffect | Screen::VoiceSubtitle | Screen::Dialog => {
            key_down_settings(state)
        }
        _ => key_down_rest(state),
    }
}
fn key_down_pages(state: &mut AppState) -> bool {
    match state.screen {
        Screen::Me => state.me.move_down(),
        Screen::Home => state.home_down(),
        Screen::Browse => {
            if state.browse_site_cursor.take().is_some() {
                return true;
            }
            state.browse.move_down()
        }
        Screen::List => state.list.as_mut().is_some_and(ListState::move_down),
        Screen::Detail => state
            .detail
            .as_mut()
            .is_some_and(|detail| detail.move_episode(true)),
        Screen::Live => move_live_channel(state, true),
        Screen::Epg => state.epg_state.as_mut().is_some_and(EpgState::move_down),
        _ => match state.picker {
            Some(PickerKind::Episode) => state
                .detail
                .as_mut()
                .is_some_and(|detail| detail.move_episode_vertical(true)),
            Some(PickerKind::Flag) => move_detail_flag(state, true),
            None => false,
        },
    }
}
fn key_down_library(state: &mut AppState) -> bool {
    match state.screen {
        Screen::History => state
            .history_state
            .as_mut()
            .is_some_and(HistoryState::move_down),
        Screen::Favorites => state
            .favorites_state
            .as_mut()
            .is_some_and(FavoritesState::move_down),
        Screen::Search => state.search.as_mut().is_some_and(SearchState::move_down),
        _ => state
            .danmaku_search_page
            .as_mut()
            .is_some_and(DanmakuSearchState::move_down),
    }
}
fn key_down_settings(state: &mut AppState) -> bool {
    match state.screen {
        Screen::Settings => state.settings.move_down(),
        Screen::AudioEffect => state.audio_effect_move(1),
        Screen::VoiceSubtitle => state.voice_move(1),
        _ => state
            .dialog
            .as_mut()
            .is_some_and(|dialog| dialog.move_focus(1)),
    }
}
fn key_down_rest(state: &mut AppState) -> bool {
    match state.screen {
        Screen::SubtitleServices => state
            .subtitle_services
            .as_mut()
            .is_some_and(SubtitleServicesState::move_down),
        Screen::TranslationServices => state
            .translation_services
            .as_mut()
            .is_some_and(TranslationServicesState::move_down),
        Screen::Cast => state.cast.move_down(),
        Screen::Player => key_vertical_player(state, true),
        _ => false,
    }
}
/// Key::Up 在各屏幕上的移动。
fn key_up(state: &mut AppState) -> bool {
    match state.screen {
        Screen::Me
        | Screen::Home
        | Screen::Browse
        | Screen::List
        | Screen::Detail
        | Screen::Live
        | Screen::Epg
        | Screen::Picker => key_up_pages(state),
        Screen::History | Screen::Favorites | Screen::Search | Screen::DanmakuSearch => {
            key_up_library(state)
        }
        Screen::Settings | Screen::AudioEffect | Screen::VoiceSubtitle | Screen::Dialog => {
            key_up_settings(state)
        }
        _ => key_up_rest(state),
    }
}
fn key_up_pages(state: &mut AppState) -> bool {
    match state.screen {
        Screen::Me => state.me.move_up(),
        Screen::Home => state.home_up(),
        Screen::Browse => {
            if state.browse_site_cursor.is_some() {
                return false;
            }
            state.browse.move_up() || state.enter_browse_sites()
        }
        Screen::List => state.list.as_mut().is_some_and(ListState::move_up),
        Screen::Detail => state
            .detail
            .as_mut()
            .is_some_and(|detail| detail.move_episode(false)),
        Screen::Live => move_live_channel(state, false),
        Screen::Epg => state.epg_state.as_mut().is_some_and(EpgState::move_up),
        _ => match state.picker {
            Some(PickerKind::Episode) => state
                .detail
                .as_mut()
                .is_some_and(|detail| detail.move_episode_vertical(false)),
            Some(PickerKind::Flag) => move_detail_flag(state, false),
            None => false,
        },
    }
}
fn key_up_library(state: &mut AppState) -> bool {
    match state.screen {
        Screen::History => state
            .history_state
            .as_mut()
            .is_some_and(HistoryState::move_up),
        Screen::Favorites => state
            .favorites_state
            .as_mut()
            .is_some_and(FavoritesState::move_up),
        Screen::Search => state.search.as_mut().is_some_and(SearchState::move_up),
        _ => state
            .danmaku_search_page
            .as_mut()
            .is_some_and(DanmakuSearchState::move_up),
    }
}
fn key_up_settings(state: &mut AppState) -> bool {
    match state.screen {
        Screen::Settings => state.settings.move_up(),
        Screen::AudioEffect => state.audio_effect_move(-1),
        Screen::VoiceSubtitle => state.voice_move(-1),
        _ => state
            .dialog
            .as_mut()
            .is_some_and(|dialog| dialog.move_focus(-1)),
    }
}
fn key_up_rest(state: &mut AppState) -> bool {
    match state.screen {
        Screen::SubtitleServices => state
            .subtitle_services
            .as_mut()
            .is_some_and(SubtitleServicesState::move_up),
        Screen::TranslationServices => state
            .translation_services
            .as_mut()
            .is_some_and(TranslationServicesState::move_up),
        Screen::Cast => state.cast.move_up(),
        Screen::Player => key_vertical_player(state, false),
        _ => false,
    }
}
/// Key::Right 在各屏幕上的移动。
fn key_right(state: &mut AppState) -> bool {
    key_horizontal(state, Dir::Next)
}
/// Key::Left 在各屏幕上的移动。
fn key_left(state: &mut AppState) -> bool {
    key_horizontal(state, Dir::Prev)
}
/// 左右方向；符号与命名只在这里定死，调用处只给方向。
#[derive(Clone, Copy, PartialEq, Eq)]
enum Dir {
    Next,
    Prev,
}
impl Dir {
    const fn is_next(self) -> bool {
        matches!(self, Dir::Next)
    }

    const fn step(self) -> i32 {
        match self {
            Dir::Next => 1,
            Dir::Prev => -1,
        }
    }

    const fn offset(self) -> isize {
        match self {
            Dir::Next => 1,
            Dir::Prev => -1,
        }
    }
}

fn key_horizontal(state: &mut AppState, dir: Dir) -> bool {
    match state.screen {
        Screen::Home => {
            if dir.is_next() {
                state.home_right()
            } else {
                state.home_left()
            }
        }
        Screen::Browse => key_horizontal_browse(state, dir),
        Screen::Detail => key_horizontal_flag(state, dir),
        Screen::Picker => key_horizontal_picker(state, dir),
        Screen::Live => key_horizontal_live(state, dir),
        Screen::Settings
        | Screen::AudioEffect
        | Screen::VoiceSubtitle
        | Screen::TranslationServices
        | Screen::Dialog => key_horizontal_settings(state, dir),
        Screen::Player => key_horizontal_player(state, dir),
        _ => false,
    }
}
/// 分类页：片源条里左右切换片源；分类里左键在筛选取值之间移动。
fn key_horizontal_browse(state: &mut AppState, dir: Dir) -> bool {
    if state.browse_site_cursor.is_some() {
        return state.move_browse_site(dir.is_next());
    }
    if dir.is_next() {
        return false;
    }
    state.browse.move_value(false)
}
/// 换线路后同步当前片源站点（多来源线路时起播、请求头与历史跟着走）。
fn move_detail_flag(state: &mut AppState, forward: bool) -> bool {
    if !state
        .detail
        .as_mut()
        .is_some_and(|detail| detail.move_flag(forward))
    {
        return false;
    }
    state.sync_detail_line_site();
    true
}
/// 详情页的线路切换。
fn key_horizontal_flag(state: &mut AppState, dir: Dir) -> bool {
    move_detail_flag(state, dir.is_next())
}
/// 选集浮层：线路页左右换线路；选集页按网格左右移动一集。
fn key_horizontal_picker(state: &mut AppState, dir: Dir) -> bool {
    match state.picker {
        Some(PickerKind::Flag) => move_detail_flag(state, dir.is_next()),
        Some(PickerKind::Episode) => state
            .detail
            .as_mut()
            .is_some_and(|detail| detail.move_episode_horizontal(dir.is_next())),
        None => false,
    }
}
/// 直播页上下移动频道：移动后刷新右侧节目单列。
fn move_live_channel(state: &mut AppState, forward: bool) -> bool {
    let moved = state
        .live
        .as_mut()
        .is_some_and(|live| live.move_channel(forward));
    if moved {
        state.refresh_live_programs();
    }
    moved
}
/// 直播分组切换后要重排封面。
fn key_horizontal_live(state: &mut AppState, dir: Dir) -> bool {
    let moved = state
        .live
        .as_mut()
        .is_some_and(|live| live.move_group(dir.is_next()));
    if moved {
        state.reset_covers();
        state.queue_live_covers();
        state.refresh_live_programs();
    }
    moved
}
/// 设置族的取值循环。
fn key_horizontal_settings(state: &mut AppState, dir: Dir) -> bool {
    match state.screen {
        Screen::Settings => state.settings.cycle(dir.step()) && state.handle_settings_action(),
        Screen::AudioEffect => state.audio_effect_step(dir.step()),
        Screen::VoiceSubtitle => state.voice_step(dir.step()),
        Screen::TranslationServices => {
            state
                .translation_services
                .as_mut()
                .is_some_and(|page| page.cycle(dir.step()))
                && state.sync_translation_services_settings()
        }
        _ => state
            .dialog
            .as_mut()
            .is_some_and(|dialog| dialog.cycle_focused(dir.offset())),
    }
}
/// 播放页上下键：遥控菜单已打开时移动光标；电视遥控未打开时打开菜单；
/// 桌面按音量 +/-。
fn key_vertical_player(state: &mut AppState, down: bool) -> bool {
    if state.player_remote_menu.is_some() {
        return state.move_player_remote_menu(down);
    }
    if pholix_ui::responsive::uses_leanback_nav() {
        return state.open_player_remote_menu();
    }
    state.adjust_player_volume(if down { -0.1 } else { 0.1 })
}
/// 暂停时逐帧步进，播放时前后跳一分钟；遥控菜单打开时左右切换焦点组。
fn key_horizontal_player(state: &mut AppState, dir: Dir) -> bool {
    if state.player_remote_menu.is_some() {
        return state.switch_player_remote_group(dir.is_next());
    }
    state.media.as_ref().is_some_and(|clip| {
        if !clip.is_playing() && !clip.is_audio() {
            clip.step(dir.step());
        } else {
            clip.seek((clip.time() + f64::from(dir.step()) * 60.0).max(0.0));
        }
        true
    })
}
fn on_key_inner(state: &mut AppState, event: &KeyEvent, tx: &mut Tx) -> bool {
    if let Some(handled) = key_exclusive(state, event, tx) {
        return handled;
    }
    if let Some(handled) = key_player_overlay(state, event) {
        return handled;
    }
    match &event.key {
        Key::Down => key_down(state),
        Key::Up => key_up(state),
        Key::Right => key_right(state),
        Key::Left => key_left(state),
        Key::Enter => state.activate(),
        Key::Delete => state.delete_selected(),
        Key::Escape => {
            if state.screen == Screen::Player && state.player_fullscreen {
                state.set_player_fullscreen(false, tx);
                true
            } else {
                state.back()
            }
        }
        Key::PageDown => key_page_down(state),
        Key::PageUp => key_page_up(state),
        Key::Tab => key_tab(state),
        Key::Text(key) => key_text(state, key, tx),
        _ => false,
    }
}
/// 独占屏幕（更新页、站点选择、插件、翻译服务排序）的按键。`None` 表示不归它们管。
fn key_exclusive(state: &mut AppState, event: &KeyEvent, tx: &mut Tx) -> Option<bool> {
    if let Some(handled) = key_update(state, event, tx) {
        return Some(handled);
    }
    if let Some(handled) = key_depot(state, event) {
        return Some(handled);
    }
    if let Some(handled) = key_plugins(state, event) {
        return Some(handled);
    }
    key_translation_order(state, event)
}
fn key_update(state: &mut AppState, event: &KeyEvent, tx: &mut Tx) -> Option<bool> {
    if state.screen != Screen::Update {
        return None;
    }
    match &event.key {
        Key::Enter => Some(state.update_confirm(tx)),
        Key::Escape => Some(state.close_update()),
        _ => None,
    }
}
fn key_depot(state: &mut AppState, event: &KeyEvent) -> Option<bool> {
    if state.screen != Screen::Home || state.depot.is_none() {
        return None;
    }
    match &event.key {
        Key::Down => Some(state.depot.as_mut().is_some_and(DepotState::move_down)),
        Key::Up => Some(state.depot.as_mut().is_some_and(DepotState::move_up)),
        Key::Enter => Some(state.open_depot()),
        _ => None,
    }
}
fn key_plugins(state: &mut AppState, event: &KeyEvent) -> Option<bool> {
    if state.screen != Screen::Settings || state.plugins.is_none() {
        return None;
    }
    match &event.key {
        Key::Down => Some(state.plugins.as_mut().is_some_and(PluginsState::move_down)),
        Key::Up => Some(state.plugins.as_mut().is_some_and(PluginsState::move_up)),
        Key::Enter => Some(
            state
                .plugins
                .as_mut()
                .is_some_and(PluginsState::toggle_detail),
        ),
        Key::Delete => Some(state.clear_selected_plugin()),
        Key::Escape => Some(state.back()),
        _ => None,
    }
}
fn key_translation_order(state: &mut AppState, event: &KeyEvent) -> Option<bool> {
    if state.screen != Screen::TranslationServices {
        return None;
    }
    let delta = translation_reorder_delta(event)?;
    state.move_translation_service(delta);
    Some(true)
}
/// 播放页叠加层：直播换线、媒体键。`None` 表示继续走通用分派。
fn key_player_overlay(state: &mut AppState, event: &KeyEvent) -> Option<bool> {
    if state.screen != Screen::Player {
        return None;
    }
    if state.player_from_live {
        match &event.key {
            Key::Left => return Some(state.cycle_live_line(false)),
            Key::Right => return Some(state.cycle_live_line(true)),
            Key::Media(MediaKey::Next | MediaKey::Previous)
                if state.step_episode(matches!(event.key, Key::Media(MediaKey::Next))) =>
            {
                return Some(true);
            }
            _ => {}
        }
    }
    let clip = state.media.as_ref()?;
    match &event.key {
        Key::Media(MediaKey::PlayPause) => {
            toggle_playback(state);
            Some(true)
        }
        Key::Media(MediaKey::Play) => {
            clip.play();
            Some(true)
        }
        Key::Media(MediaKey::Pause) => {
            clip.pause();
            Some(true)
        }
        Key::Media(MediaKey::Stop) => {
            clip.pause();
            clip.seek(0.0);
            Some(true)
        }
        Key::Media(MediaKey::Next | MediaKey::FastForward) => {
            clip.seek(clip.time() + 10.0);
            Some(true)
        }
        Key::Media(MediaKey::Previous | MediaKey::Rewind) => {
            clip.seek((clip.time() - 10.0).max(0.0));
            Some(true)
        }
        _ => None,
    }
}
fn key_tab(state: &mut AppState) -> bool {
    match state.screen {
        Screen::Live => state.switch_live_source(1),
        _ => false,
    }
}
/// 字符键按屏幕分派；未定义字符键快捷键的屏幕返回 `false`。
fn key_text(state: &mut AppState, key: &str, tx: &mut Tx) -> bool {
    match state.screen {
        Screen::Player => key_player_text(state, key, tx),
        Screen::Home => key_home_text(state, key),
        Screen::Detail => key.eq_ignore_ascii_case("f") && state.toggle_favorite(),
        Screen::Live => key_live_text(state, key),
        _ => false,
    }
}
fn key_home_text(state: &mut AppState, key: &str) -> bool {
    match key.to_ascii_lowercase().as_str() {
        "l" => state.open_live(),
        "h" => state.open_history(),
        "s" => state.open_search(),
        "f" => state.open_favorites(),
        "g" => state.open_settings(),
        _ => false,
    }
}
fn key_live_text(state: &mut AppState, key: &str) -> bool {
    match key.to_ascii_lowercase().as_str() {
        "f" => state.toggle_live_favorite(),
        "e" => state.open_epg(),
        _ => false,
    }
}
/// 播放页字符键：空格/K 播放暂停、F 全屏，节奏与跳转用符号，其余字母交给分组处理。
fn key_player_text(state: &mut AppState, key: &str, tx: &mut Tx) -> bool {
    match key {
        " " | "k" | "K" => {
            toggle_playback(state);
            true
        }
        "f" | "F" => {
            state.toggle_player_fullscreen(tx);
            true
        }
        "[" => state.change_rate(-0.25),
        "]" => state.change_rate(0.25),
        "," => media_step(state, -1),
        "." => media_step(state, 1),
        "0" => media_seek(state, 0.0),
        _ => key_player_letter(state, key),
    }
}
fn key_player_letter(state: &mut AppState, key: &str) -> bool {
    match key.to_ascii_lowercase().as_str() {
        "s" | "n" | "c" | "z" | "x" | "v" | "d" | "b" => key_subtitle_controls(state, key),
        _ => key_play_options(state, key),
    }
}
fn key_subtitle_controls(state: &mut AppState, key: &str) -> bool {
    match key.to_ascii_lowercase().as_str() {
        "s" => {
            state.search_subtitles();
            true
        }
        "n" => {
            state.search_more_subtitles();
            true
        }
        "c" => state.cycle_subtitle(),
        "z" => subtitle_delay(state, -0.5),
        "x" => subtitle_delay(state, 0.5),
        "v" => toggle_play_pref(state, PlayPref::Subtitle),
        "d" => toggle_play_pref(state, PlayPref::Danmaku),
        "b" => state.open_danmaku_search(),
        _ => false,
    }
}
fn key_play_options(state: &mut AppState, key: &str) -> bool {
    match key.to_ascii_lowercase().as_str() {
        "a" => state.cycle_scale(),
        "p" => state.toggle_picture_in_picture(),
        "m" => toggle_mute(state),
        "e" => state.open_picker(PickerKind::Episode),
        "l" => state.open_picker(PickerKind::Flag),
        "o" => state.mark_opening(),
        "i" => state.mark_ending(),
        "r" => state.toggle_rev_sort(),
        "t" => state.toggle_rev_play(),
        _ => false,
    }
}
fn subtitle_delay(state: &mut AppState, delta: f64) -> bool {
    state.adjust_subtitle_delay(delta);
    true
}
fn media_step(state: &AppState, delta: i32) -> bool {
    if let Some(clip) = state.media.as_ref() {
        clip.step(delta);
    }
    true
}
fn media_seek(state: &AppState, position: f64) -> bool {
    if let Some(clip) = state.media.as_ref() {
        clip.seek(position);
    }
    true
}
fn toggle_mute(state: &AppState) -> bool {
    let Some(clip) = state.media.as_ref() else {
        return false;
    };
    clip.set_muted(!clip.muted());
    true
}

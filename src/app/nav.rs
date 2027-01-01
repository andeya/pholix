//! 页面组织：返回栈模型与返回键规则。
//!
//! 页面只有三类：顶层目的地（首页/直播/我的）、普通子页（进栈）与浮在宿主上的浮层
//! （不进栈）。进入子页压栈，返回弹栈；切换顶层目的地清空返回栈；浮层返回只收起自己。
//! 任何入口都自动获得「从哪来回哪去」的返回路径，不再为每条跳转单独记返回字段。

use super::*;

impl AppState {
    /// 进入下一页：当前页压入返回栈；已在目标页时不重复压栈。
    pub(crate) fn push_screen(&mut self, next: Screen) {
        if self.screen == next {
            return;
        }
        self.nav.push(self.screen);
        self.screen = next;
    }
    /// 切到顶层目的地：清空返回栈，返回键不再退回旧路径。
    pub(crate) fn jump_screen(&mut self, next: Screen) {
        self.nav.clear();
        self.screen = next;
    }
    /// 返回上一层：从返回栈弹出一页；空栈时退回当前页的默认上层。
    pub(crate) fn pop_screen(&mut self) -> Screen {
        match self.nav.pop() {
            Some(screen) => screen,
            None => self.screen.parent(),
        }
    }
    /// 进入播放页：来源页压栈；已在播放页或播放页浮层上时不重复压栈。
    pub(crate) fn enter_player(&mut self) {
        let from_player_layer = matches!(
            self.screen,
            Screen::Picker | Screen::VoiceSubtitle | Screen::DanmakuSearch
        );
        if self.screen != Screen::Player && !from_player_layer {
            self.nav.push(self.screen);
        }
        self.screen = Screen::Player;
    }
    /// 退出播放后是否回到详情页：决定选集/线路入口、遥控菜单与进度回写。
    pub(crate) fn player_returns_to_detail(&self) -> bool {
        self.nav.last() == Some(&Screen::Detail)
    }

    pub(crate) fn back(&mut self) -> bool {
        // 首页浮层是页内的一层：返回只收起它，不应用筛选改动。
        if self.close_home_sheet() {
            return true;
        }
        // 播放页遥控菜单是播放页内的一层：返回先收起它，再谈退出播放或错误层。
        if self.screen == Screen::Player && self.close_player_remote_menu() {
            return true;
        }
        if self.error.take().is_some() {
            self.cancel_request();
            if self.screen == Screen::Player {
                // 播放页错误层在层内返回：回到进入播放前那一页（详情/首页/直播）。
                self.playback_failed = false;
                self.fallback_stage = None;
                return self.back_leave();
            }
            if self.screen == Screen::Home {
                if self.home.active_tab() > 0 {
                    // 首页分类请求失败后返回：回到推荐，不在错误标签上停留。
                    self.home.set_active_tab(0);
                    self.reload_home_tab();
                }
                return true;
            }
            // 其它页面的错误层只是覆盖在当前页上：清掉错误后按该页自己的返回规则离开
            // （详情/列表/分类/内容源回上一层，设置回上一级，浮层回到宿主页）。
        }
        // 叠在「更多设置」上的浮层是最上层：返回按栈顶到栈底依次收起，
        // 最后才收「更多设置」本身，再退出播放。
        if self.screen == Screen::Player && self.player_skip_sheet {
            self.player_skip_sheet = false;
            return true;
        }
        if self.screen == Screen::Player && self.player_grade_sheet {
            self.player_grade_sheet = false;
            return true;
        }
        if self.screen == Screen::Player && self.player_danmaku_style {
            self.player_danmaku_style = false;
            return true;
        }
        if self.screen == Screen::Player && self.player_subtitle_style {
            self.player_subtitle_style = false;
            return true;
        }
        // 播放信息浮层同理：返回先收起。
        if self.screen == Screen::Player && self.player_info {
            self.player_info = false;
            return true;
        }
        // 展开的「更多设置」是播放页内的一层：返回先收起它，再退出播放。
        if self.screen == Screen::Player && self.player_more {
            self.player_more = false;
            return true;
        }
        if self.screen == Screen::Settings && self.plugins.take().is_some() {
            return true;
        }
        if matches!(self.screen, Screen::Settings | Screen::DanmakuSearch)
            && self.text_edit.take().is_some()
        {
            return true;
        }
        if self.screen == Screen::Settings && self.settings.back_page() {
            return true;
        }
        if self.screen == Screen::Home && self.depot.take().is_some() {
            return true;
        }
        if self.screen == Screen::Home && self.home_menu.take().is_some() {
            return true;
        }
        // 首页分类标签是推荐页内的一层：返回先退出标签条，再回到推荐。
        if self.screen == Screen::Home
            && self.depot.is_none()
            && self.home_menu.is_none()
            && (self.home.tab_focus() || self.home.active_tab() > 0)
        {
            if self.home.tab_focus() {
                self.home.set_tab_focus(false);
                return true;
            }
            self.home.set_active_tab(0);
            return self.reload_home_tab();
        }
        // 详情页展开的线路下拉是页内一层：返回先收起它，再离开详情。
        if self.screen == Screen::Detail
            && self
                .detail
                .as_mut()
                .is_some_and(DetailState::close_line_menu)
        {
            return true;
        }
        match self.screen {
            Screen::Home | Screen::Web | Screen::Dialog | Screen::Player | Screen::Update => {
                self.back_leave()
            }
            screen if screen.is_overlay() => self.back_overlay(),
            _ => self.back_page(),
        }
    }
    /// 普通页面：弹出返回栈回到上一层，并做落到首页/我的时的公共收尾。
    pub(crate) fn back_page(&mut self) -> bool {
        self.cancel_request();
        let next = self.pop_screen();
        self.screen = next;
        self.after_back_to(next);
        true
    }
    /// 浮层页面：清掉浮层状态再回到宿主页（不弹返回栈）。
    pub(crate) fn back_overlay(&mut self) -> bool {
        self.cancel_request();
        match self.screen {
            Screen::Picker => self.picker = None,
            Screen::Keys => self.keys = None,
            Screen::SubtitleServices => self.subtitle_services = None,
            Screen::TranslationServiceEdit => {
                self.translation_edit = None;
                self.translation_probe_rx = None;
            }
            Screen::ChatGptAccount => {
                self.cancel_chatgpt_sign_in();
                self.chatgpt_page = None;
            }
            Screen::TranslationServices => {
                self.translation_services = None;
                self.translation_sort_rx = None;
                self.translation_sort_pending = 0;
                self.translation_sort_timings.clear();
            }
            Screen::DanmakuSearch => {
                self.danmaku_search_page = None;
                self.danmaku_manual = None;
            }
            _ => {}
        }
        self.screen = self.screen.parent();
        true
    }
    /// 有额外收尾的页面：网页、弹窗、播放、更新。
    pub(crate) fn back_leave(&mut self) -> bool {
        self.cancel_request();
        match self.screen {
            Screen::Home => false,
            Screen::Web => self.close_web(),
            Screen::Update => self.close_update(),
            Screen::Dialog => {
                if let Some(dialog) = self.dialog.as_mut() {
                    if !dialog.cancelable {
                        return false;
                    }
                    dialog.cancel();
                }
                self.finish_dialog();
                true
            }
            _ => {
                self.clear_preload();
                self.sniff_pending = None;
                self.sniff_resume = None;
                self.cancel_translation_task();
                if self.screen == Screen::Player && self.player_returns_to_detail() {
                    self.finish_player_for_detail();
                }
                if let Some(clip) = self.media.take() {
                    clip.pause();
                }
                self.media_playback = None;
                let next = self.pop_screen();
                self.screen = next;
                self.after_back_to(next);
                true
            }
        }
    }
    /// 返回落到某页后的公共收尾：我的页同步计数，首页恢复标签与最近观看。
    fn after_back_to(&mut self, screen: Screen) {
        if screen == Screen::Me {
            self.sync_me_summary();
        }
        if screen == Screen::Home {
            if pholix_ui::responsive::uses_leanback_nav() {
                self.home_menu = Some(0);
            }
            self.refresh_home_history();
            self.resume_home_tab();
        }
    }
}

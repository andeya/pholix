//! 页面与播放器的视图构建：入口 `view`，其余按页面族分文件内分节。
//!
//! 只读 `AppState` 与主题，不修改状态；交互一律经 `Tap` 交回事件循环。

use super::*;

use rune::Align;

fn web_view(web: &WebState, theme: &pholix_ui::Theme) -> El {
    let pal = theme.tv();
    // 有系统 WebView：内嵌登录页铺满内容区，工具栏只留「完成登录 / 外部浏览器 / 返回」。
    if let Some(session) = web.session.as_ref()
        && let Some(overlay) = session.overlay()
    {
        let note = if web.note.is_empty() {
            pholix_ui::t!("app.web_embed_hint").to_owned()
        } else {
            web.note.clone()
        };
        let height = rune::memo::window_size().map_or(480.0, |(_, h)| (h - 150.0).max(240.0));
        let page = col()
            .key("web-embed")
            .w_full()
            .h_full()
            .fill(pal.screen)
            .gap(12.0)
            .px(16.0)
            .py(16.0)
            .child(
                row()
                    .key("web-embed-bar")
                    .w_full()
                    .items_center()
                    .gap(8.0)
                    .child(
                        text(pholix_ui::t!("app.web_title").to_owned())
                            .key("web-title")
                            .grow(1.0)
                            .max_lines(1)
                            .font(pholix_ui::tv::caption_style())
                            .color(pal.ink),
                    )
                    .child(pholix_ui::tap_button(
                        pholix_ui::t!("app.web_complete"),
                        "web-complete".to_owned(),
                        theme,
                        pholix_ui::Tap::WebComplete,
                    ))
                    .child(pholix_ui::tap_button(
                        pholix_ui::t!("app.web_external"),
                        "web-external".to_owned(),
                        theme,
                        pholix_ui::Tap::WebExternal,
                    ))
                    .child(pholix_ui::tap_button(
                        pholix_ui::t!("app.back"),
                        "web-close".to_owned(),
                        theme,
                        pholix_ui::Tap::WebClose,
                    )),
            )
            .child(
                text(web.url.clone())
                    .key("web-url")
                    .w_full()
                    .max_lines(1)
                    .font(pholix_ui::tv::badge_style())
                    .color(pal.ink_muted),
            )
            .child(
                text(note)
                    .key("web-hint")
                    .w_full()
                    .wrap()
                    .font(pholix_ui::tv::badge_style())
                    .color(pal.ink_muted),
            )
            .child(
                el().key("web-login-host")
                    .w_full()
                    .h(height)
                    .radius(pholix_ui::tv::RADIUS_CARD)
                    .child(overlay),
            );
        return page;
    }
    let hint = if web.note.is_empty() {
        pholix_ui::t!("app.web_hint").to_owned()
    } else {
        web.note.clone()
    };
    let body = col()
        .key("web")
        .w_full()
        .gap(12.0)
        .child(
            text(web.url.clone())
                .key("web-url")
                .font(pholix_ui::tv::caption_style())
                .color(pal.ink),
        )
        .child(
            text(hint)
                .key("web-hint")
                .w_full()
                .wrap()
                .font(pholix_ui::tv::badge_style())
                .color(pal.ink_muted),
        )
        .child(
            row()
                .key("web-actions")
                .gap(8.0)
                .child(pholix_ui::tap_button(
                    pholix_ui::t!("app.web_external"),
                    "web-external".to_owned(),
                    theme,
                    pholix_ui::Tap::WebExternal,
                )),
        );
    pholix_ui::page(pholix_ui::t!("app.web_title"), theme, body)
}
/// 开源许可与版本信息：发布门禁要求 GPL 声明与源码获取方式随应用可查。
fn license_view(theme: &pholix_ui::Theme) -> El {
    let pal = theme.tv();
    let version = env!("CARGO_PKG_VERSION");
    let line = |key: &str, body: String| {
        text(body)
            .key(key.to_owned())
            .w_full()
            .wrap()
            .font(pholix_ui::tv::label_style())
            .color(pal.ink_muted)
    };
    let body = col()
        .key("license-body")
        .w_full()
        .max_w(760.0)
        .gap(12.0)
        .child(
            text(pholix_ui::tf!("license.version", ("version", &version)))
                .key("license-version")
                .font(pholix_ui::tv::section_style())
                .color(pal.ink),
        )
        .child(line(
            "license-summary",
            pholix_ui::t!("license.summary").to_owned(),
        ))
        .child(line(
            "license-license-url",
            pholix_ui::tf!(
                "license.license_url",
                ("url", &"https://www.gnu.org/licenses/gpl-3.0.html")
            ),
        ))
        .child(line(
            "license-source",
            pholix_ui::tf!(
                "license.source",
                ("url", &"https://github.com/andeya/pholix")
            ),
        ))
        .child(line(
            "license-third-party",
            pholix_ui::t!("license.third_party").to_owned(),
        ));
    pholix_ui::page(pholix_ui::t!("settings.license"), theme, body)
}

pub(super) fn status_page(theme: &pholix_ui::Theme, title: &str, message: &str, key: &str) -> El {
    let title_text = if message.trim().is_empty() {
        pholix_ui::t!("app.empty_title")
    } else {
        message
    };
    pholix_ui::page(
        title,
        theme,
        pholix_ui::empty_state(
            pholix_ui::EmptyState {
                key,
                icon: "i",
                title: title_text,
                description: "",
                hint: "",
                danger: false,
            },
            Vec::new(),
            theme,
        ),
    )
}
/// 直播配置后台加载中的占位页：不阻塞事件循环，完成后由 `poll_live` 替换。
fn live_loading_view(theme: &pholix_ui::Theme) -> El {
    let pal = theme.tv();
    pholix_ui::tab_page(
        pholix_ui::t!("live.title"),
        theme,
        col()
            .w_full()
            .items_center()
            .gap(16.0)
            .pt(64.0)
            .child(pholix_ui::loading_indicator(theme))
            .child(
                text(pholix_ui::t!("live.loading"))
                    .key("live-loading")
                    .w_full()
                    .font(pholix_ui::tv::label_style())
                    .color(pal.ink_muted)
                    .align(Align::Center),
            ),
    )
}
/// 直播源加载失败页：给出重试；配置/网络原因由 `live.failed_hint` 说明。
fn live_error_view(theme: &pholix_ui::Theme, message: &str) -> El {
    pholix_ui::tab_page(
        pholix_ui::t!("live.title"),
        theme,
        pholix_ui::empty_state(
            pholix_ui::EmptyState {
                key: "live-error",
                icon: "!",
                title: pholix_ui::t!("live.failed_title"),
                description: message,
                hint: pholix_ui::t!("live.failed_hint"),
                danger: true,
            },
            vec![pholix_ui::tap_button_primary(
                pholix_ui::t!("live.retry"),
                "live-retry".to_owned(),
                theme,
                pholix_ui::Tap::LiveRetry,
            )],
            theme,
        ),
    )
}
/// 管理片源：启用/停用、最近可达状态与刷新入口。
fn sources_view(state: &AppState, theme: &pholix_ui::Theme) -> El {
    let pal = theme.tv();
    let settings = state.settings.settings();
    let mut rows = col().key("sources-list").w_full().gap(12.0);
    let skipped = state.home.skipped_sites();
    if skipped > 0 {
        let java = state.home.skipped_java();
        let node = state.home.skipped_node();
        let message = if java > 0 || node > 0 {
            pholix_ui::tf!(
                "home.skipped_sites_detail",
                ("count", &skipped),
                ("java", &java),
                ("node", &node)
            )
        } else {
            pholix_ui::tf!("home.skipped_sites", ("count", &skipped))
        };
        rows = rows.child(
            text(message)
                .key("sources-skipped")
                .w_full()
                .wrap()
                .font(pholix_ui::tv::badge_style())
                .color(pal.ink_faint),
        );
    }
    for (index, site) in state.source_directory.iter().enumerate() {
        let enabled = !settings.disabled_sites.contains(&site.key);
        let (status, status_color) = match settings.site_health.get(&site.key) {
            Some(true) => (pholix_ui::t!("sources.status_available"), pal.primary),
            Some(false) => (pholix_ui::t!("sources.status_failed"), pal.danger),
            None => (pholix_ui::t!("sources.status_unknown"), pal.ink_faint),
        };
        let title = if site.name.trim().is_empty() {
            site.key.as_str()
        } else {
            site.name.as_str()
        };
        let mut row_el = row()
            .key(format!("source-row-{index}"))
            .w_full()
            .items_center()
            .gap(12.0)
            .px(12.0)
            .py(8.0)
            .radius(pholix_ui::tv::RADIUS_CARD)
            .fill(pal.fill_normal)
            .child(
                text(title.to_owned())
                    .key(format!("source-name-{index}"))
                    .grow(1.0)
                    .max_lines(1)
                    .font(pholix_ui::tv::label_style())
                    .color(if enabled { pal.ink } else { pal.ink_faint }),
            )
            .child(
                text(status.to_owned())
                    .key(format!("source-status-{index}"))
                    .font(pholix_ui::tv::badge_style())
                    .color(status_color),
            );
        if enabled {
            row_el = row_el.child(pholix_ui::tap_button(
                pholix_ui::t!("sources.open"),
                format!("source-open-{index}"),
                theme,
                pholix_ui::Tap::SourceOpen(index),
            ));
        }
        row_el = row_el.child(pholix_ui::tap_button(
            if enabled {
                pholix_ui::t!("sources.disable")
            } else {
                pholix_ui::t!("sources.enable")
            },
            format!("source-toggle-{index}"),
            theme,
            pholix_ui::Tap::SourceToggle(index),
        ));
        rows = rows.child(row_el);
    }
    if state.source_directory.is_empty() {
        rows = rows.child(
            text(pholix_ui::t!("sources.empty"))
                .key("sources-empty")
                .w_full()
                .wrap()
                .font(pholix_ui::tv::label_style())
                .color(pal.ink_muted),
        );
    }
    pholix_ui::page(pholix_ui::t!("sources.title"), theme, rows)
}

/// 全屏错误页：主操作重试（可重放时），否则返回；另保留设置入口。
fn error_page(theme: &pholix_ui::Theme, message: &str, can_retry: bool, back_label: &str) -> El {
    let mut actions = Vec::new();
    if can_retry {
        actions.push(pholix_ui::tap_button_primary(
            pholix_ui::t!("app.retry"),
            "error-retry".to_owned(),
            theme,
            pholix_ui::Tap::ErrorRetry,
        ));
        actions.push(pholix_ui::tap_button(
            back_label,
            "error-back".to_owned(),
            theme,
            pholix_ui::Tap::Back,
        ));
    } else {
        actions.push(pholix_ui::tap_button_primary(
            back_label,
            "error-back".to_owned(),
            theme,
            pholix_ui::Tap::Back,
        ));
    }
    actions.push(pholix_ui::tap_button(
        pholix_ui::t!("settings.title"),
        "error-settings".to_owned(),
        theme,
        pholix_ui::Tap::OpenSettings,
    ));
    // 页面标题只说「加载失败」，卡片里放具体原因与下一步，不再叠一层「操作没有完成」。
    pholix_ui::page(
        pholix_ui::t!("app.load_failed"),
        theme,
        pholix_ui::empty_state(
            pholix_ui::EmptyState {
                key: "load-error",
                icon: "!",
                title: message,
                description: pholix_ui::t!("app.error_hint"),
                hint: "",
                danger: true,
            },
            actions,
            theme,
        ),
    )
}
/// 主题设置：0 跟随系统、1 深色、2 浅色。
pub(super) fn theme_dark(theme: u8, system_dark: bool) -> bool {
    match theme {
        1 => true,
        2 => false,
        _ => system_dark,
    }
}
fn loading(theme: &pholix_ui::Theme, title: &str) -> El {
    pholix_ui::page(
        title,
        theme,
        col()
            .key("loading-state")
            .w_full()
            .items_center()
            .gap(16.0)
            .pt(64.0)
            .child(pholix_ui::loading_indicator(theme))
            .child(
                text(pholix_ui::t!("app.loading"))
                    .key("loading")
                    .w_full()
                    .wrap()
                    .font(pholix_ui::tv::label_style())
                    .color(theme.tv().ink_muted)
                    .align(Align::Center),
            ),
    )
}
/// 应用根：在完整画布上铺页面背景，再按宿主的安全区（刘海/状态栏/底部横条）内缩内容，
/// 这样每个页面都不用各自处理 iOS 状态栏与 Web 端的环境变量。
pub(super) fn view(state: &AppState, cx: &mut Cx<AppState>) -> El {
    // 桌面/Web：鼠标悬在任何可点元素上都变小手；触屏与电视没有指针，不受影响。
    cx.press_cursor(rune::Cursor::Pointer);
    let dark = theme_dark(state.settings.theme(), cx.system_dark());
    let [top, right, bottom, left] = cx.safe_area();
    let background = pholix_ui::theme::page_background(dark);
    let theme = pholix_ui::Theme::new(dark, &state.taps);
    let content = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| view_body(state, cx)))
        .unwrap_or_else(|_| {
            status_page(
                &theme,
                pholix_ui::t!("app.load_failed"),
                pholix_ui::t!("app.error_hint"),
                "view-fallback",
            )
        });
    col()
        .key("app-root")
        .w_full()
        .h_full()
        .fill(background)
        .pt(top)
        .pr(right)
        .pb(bottom)
        .pl(left)
        .child(app_shell(state, &theme, content))
}
/// 当前主导航高亮项：点播子页归 Home，设置子页归 Settings。
fn nav_active(screen: Screen) -> Option<pholix_ui::NavTarget> {
    use pholix_ui::NavTarget;
    Some(match screen {
        Screen::Home | Screen::Browse | Screen::List | Screen::Detail | Screen::Search => {
            NavTarget::Home
        }
        Screen::Live | Screen::Epg => NavTarget::Live,
        Screen::Favorites => NavTarget::Favorites,
        Screen::History => NavTarget::History,
        Screen::Me
        | Screen::Sources
        | Screen::Settings
        | Screen::VoiceSubtitle
        | Screen::Keys
        | Screen::SubtitleServices
        | Screen::TranslationServices
        | Screen::TranslationServiceEdit
        | Screen::ChatGptAccount
        | Screen::License
        | Screen::Cast => NavTarget::Me,
        _ => return None,
    })
}
/// 外壳是否显示主导航：播放/对话框/网页/更新/全屏错误保持沉浸或聚焦。
fn shell_visible(state: &AppState) -> bool {
    state.dialog.is_none()
        && state.error.is_none()
        && !matches!(
            state.screen,
            Screen::Player
                | Screen::Picker
                | Screen::VoiceSubtitle
                | Screen::Dialog
                | Screen::Web
                | Screen::Update
        )
}
/// 跨端应用外壳：桌面/平板用左侧导航栏，手机竖屏用底部导航。
fn app_shell(state: &AppState, theme: &pholix_ui::Theme, content: El) -> El {
    if !shell_visible(state) {
        return content;
    }
    let active = nav_active(state.screen);
    // Android 电视/大屏：没有指针，侧栏点不到；首页提供方向键可达的顶层入口。
    if pholix_ui::responsive::uses_leanback_nav() {
        return col().key("app-shell").w_full().h_full().child(content);
    }
    let compact = pholix_ui::responsive::current().uses_bottom_nav();
    if compact {
        let body = col().w_full().grow(1.0).min_h(0.0).child(content);
        let mut shell = col().key("app-shell").w_full().h_full();
        shell = shell.child(body);
        shell = shell.child(pholix_ui::bottom_nav(active, theme));
        return shell;
    }
    let body = col()
        .w_full()
        .grow(1.0)
        .min_w(0.0)
        .min_h(0.0)
        .h_full()
        .child(content);
    let mut shell = row().key("app-shell").w_full().h_full().items_start();
    shell = shell.child(pholix_ui::nav_rail(
        active,
        theme,
        state.brand_icon.as_ref(),
    ));
    shell = shell.child(body);
    shell
}
fn view_body(state: &AppState, cx: &mut Cx<AppState>) -> El {
    let dark = theme_dark(state.settings.theme(), cx.system_dark());
    let theme = pholix_ui::Theme::new(dark, &state.taps);
    if let Some(dialog) = &state.dialog {
        return dialog.view_in(&theme, |state: &mut AppState| state.dialog.as_mut());
    }
    // 播放页失败在播放层内处理（错误层 + 重试/换源/返回），不踢到全局错误页。
    if state.screen != Screen::Player
        && let Some(error) = &state.error
    {
        // 错误层盖在当前页上：返回按钮按当前页的返回层级走，只有首页才是「返回首页」。
        let back_label = if state.screen == Screen::Home {
            pholix_ui::t!("app.back_home")
        } else {
            pholix_ui::t!("app.back")
        };
        return error_page(&theme, error, state.retry_action.is_some(), back_label);
    }
    let mut root = match state.screen {
        Screen::Me => state.me.view(&theme),
        Screen::Home
        | Screen::Sources
        | Screen::Browse
        | Screen::List
        | Screen::Detail
        | Screen::Live
        | Screen::Epg => catalog_view(state, &theme),
        Screen::History | Screen::Favorites | Screen::Search => library_view(state, &theme),
        Screen::Settings
        | Screen::VoiceSubtitle
        | Screen::Keys
        | Screen::SubtitleServices
        | Screen::TranslationServices
        | Screen::TranslationServiceEdit
        | Screen::ChatGptAccount
        | Screen::License => settings_view(state, &theme),
        Screen::Cast | Screen::Web | Screen::Dialog => modal_view(state, &theme),
        _ => {
            return special_view(state, dark, &theme, cx.is_full_screen(), cx.chrome_insets());
        }
    };
    if state.media_probe
        && let Some(clip) = &state.media
    {
        if video_picture_available() {
            root = root.child(
                el().key("media-video")
                    .w_full()
                    .h(320.0)
                    .radius(pholix_ui::tv::RADIUS_CARD)
                    .a11y_hidden()
                    .video(clip, SurfaceFit::Fit),
            );
        }
        root = root.child(
            text(pholix_ui::tf!(
                "app.media_status",
                ("state", &format!("{:?}", clip.state()))
            ))
            .key("media-status")
            .font(pholix_ui::tv::badge_style())
            .color(theme.tv().ink_muted),
        );
    }
    root
}
/// 分类页：顶部片源切换条（多片源时）+ 当前片源的分类网格与筛选行。
///
/// 分类按片源各自维护；加载在途时保留片源条并显示加载态，切换片源不会丢失当前位置感。
fn browse_view(state: &AppState, theme: &pholix_ui::Theme) -> El {
    let pal = theme.tv();
    let sites = state.home.sites();
    if sites.is_empty() {
        return pholix_ui::page(
            pholix_ui::t!("browse.title"),
            theme,
            pholix_ui::empty_state(
                pholix_ui::EmptyState {
                    key: "browse-no-sites",
                    icon: "▦",
                    title: pholix_ui::t!("browse.no_sites_title"),
                    description: pholix_ui::t!("browse.no_sites_desc"),
                    hint: "",
                    danger: false,
                },
                vec![pholix_ui::tap_button_primary(
                    pholix_ui::t!("home.empty_action_sources"),
                    "browse-no-sites-sources".to_owned(),
                    theme,
                    pholix_ui::Tap::OpenSources,
                )],
                theme,
            ),
        );
    }
    let mut body = col().key("browse").w_full().gap(16.0);
    let title = if sites.len() > 1 {
        let mut chips = row().key("browse-sources").w_full().flex_wrap().gap(8.0);
        for (index, site) in sites.iter().enumerate() {
            let name = if site.name.trim().is_empty() {
                site.key.as_str()
            } else {
                site.name.as_str()
            };
            let active = state
                .current_site
                .as_ref()
                .is_some_and(|current| current.key == site.key);
            let selected = state
                .browse_site_cursor
                .map_or(active, |cursor| cursor == index);
            chips = chips.child(pholix_ui::tap_chip(
                name,
                selected,
                format!("browse-site-{index}"),
                theme,
                pholix_ui::Tap::BrowseSite(index),
            ));
        }
        body = body.child(
            col()
                .key("browse-sources-bar")
                .w_full()
                .gap(8.0)
                .child(
                    text(pholix_ui::t!("browse.sources"))
                        .key("browse-sources-label")
                        .font(pholix_ui::tv::badge_style())
                        .color(pal.ink_faint),
                )
                .child(chips),
        );
        pholix_ui::t!("browse.title").to_owned()
    } else {
        state.browse.title()
    };
    if state.pending.is_some() {
        body = body.child(
            col()
                .key("browse-loading")
                .w_full()
                .items_center()
                .gap(16.0)
                .pt(64.0)
                .child(pholix_ui::loading_indicator(theme))
                .child(
                    text(pholix_ui::t!("browse.loading"))
                        .key("browse-loading-text")
                        .w_full()
                        .font(pholix_ui::tv::label_style())
                        .color(pal.ink_muted)
                        .align(Align::Center),
                ),
        );
        return pholix_ui::page(&title, theme, body);
    }
    body = body.child(state.browse.body(theme));
    pholix_ui::page(&title, theme, body)
}
/// 列表底部自动加载：成功发起下一页请求时让视图重建（显示底部加载占位），
/// 否则只标记 live_only 跳过重绘。
fn auto_load_more(state: &mut AppState, tx: &mut rune::Tx) {
    if !state.load_more() {
        tx.live_only();
    }
}
/// 首页：推荐货架与分类标签融合；选中分类标签时内容区换成该分类的海报网格。
fn home_view(state: &AppState, theme: &pholix_ui::Theme) -> El {
    let category = (state.home.active_tab() > 0).then(|| {
        // 首次加载还没有列表时才整块占位；追加下一页时保留网格，只在底部显示加载哨兵。
        let Some(list) = state.list.as_ref() else {
            return home_category_loading(theme);
        };
        let loading = state.list_append && state.pending.is_some();
        list.body_with_more(theme, loading, auto_load_more)
    });
    // 页头标题即当前片源名，点它切源；没选中片源时回落「首页」。
    let site = state.current_site.as_ref().map(|site| {
        if site.name.trim().is_empty() {
            site.key.as_str()
        } else {
            site.name.as_str()
        }
    });
    state.home.view_observed(
        theme,
        state.home_menu,
        category,
        site,
        |state: &mut AppState, visible, tx| {
            // 搜索框滚出视口时页头出现搜索快捷入口；状态没变就跳过重建，避免滚动时反复重绘。
            if !state.home.set_search_hidden(!visible) {
                tx.live_only();
            }
        },
    )
}
/// 分类标签的加载占位：spinner + 一句可读状态。
fn home_category_loading(theme: &pholix_ui::Theme) -> El {
    let pal = theme.tv();
    col()
        .key("home-category-loading")
        .w_full()
        .items_center()
        .gap(16.0)
        .pt(64.0)
        .child(pholix_ui::loading_indicator(theme))
        .child(
            text(pholix_ui::t!("browse.loading"))
                .key("home-category-loading-text")
                .w_full()
                .font(pholix_ui::tv::label_style())
                .color(pal.ink_muted)
                .align(Align::Center),
        )
}
/// 目录浏览链：首页、分类、列表、详情、直播、节目单。
fn catalog_view(state: &AppState, theme: &pholix_ui::Theme) -> El {
    match state.screen {
        Screen::Home => match &state.depot {
            Some(depot) => depot_view(depot, theme),
            None => home_view(state, theme),
        },
        Screen::Sources => sources_view(state, theme),
        Screen::Browse => browse_view(state, theme),
        Screen::List => state.list.as_ref().map_or_else(
            || loading(theme, pholix_ui::t!("list.title")),
            |list| {
                let loading = state.list_append && state.pending.is_some();
                list.view_with_more(theme, loading, auto_load_more)
            },
        ),
        Screen::Detail => state.detail.as_ref().map_or_else(
            || loading(theme, pholix_ui::t!("detail.title")),
            |detail| detail.view(theme),
        ),
        Screen::Live if state.live_loading => live_loading_view(theme),
        Screen::Live => match state.live.as_ref() {
            Some(live) => live.view(theme),
            None => match state.live_error.as_deref() {
                Some(message) => live_error_view(theme, message),
                None => LiveState::default().view(theme),
            },
        },
        _ => state.epg_state.as_ref().map_or_else(
            || {
                status_page(
                    theme,
                    pholix_ui::t!("app.epg_title"),
                    pholix_ui::t!("app.epg_empty"),
                    "epg-empty",
                )
            },
            |epg| epg.view(theme),
        ),
    }
}
/// 历史、收藏与跨站搜索。
fn library_view(state: &AppState, theme: &pholix_ui::Theme) -> El {
    match state.screen {
        Screen::History => state.history_state.as_ref().map_or_else(
            || HistoryState::default().view(theme),
            |history| history.view(theme),
        ),
        Screen::Favorites => state.favorites_state.as_ref().map_or_else(
            || FavoritesState::default().view(theme),
            |favorites| favorites.view(theme),
        ),
        _ => state.search.as_ref().map_or_else(
            || SearchState::default().view_in(theme, |state: &mut AppState| state.search.as_mut()),
            |search| search.view_in(theme, |state: &mut AppState| state.search.as_mut()),
        ),
    }
}
/// 设置与其子页；缺数据时给出空态页而不是空白。
fn settings_view(state: &AppState, theme: &pholix_ui::Theme) -> El {
    match state.screen {
        Screen::Settings => {
            if let Some(plugins) = &state.plugins {
                plugins.view(theme)
            } else {
                state.text_edit.as_ref().map_or_else(
                    || state.settings.view(theme),
                    |edit| edit.view_in(theme, |state: &mut AppState| state.text_edit.as_mut()),
                )
            }
        }
        Screen::VoiceSubtitle => voice_view(state, theme),
        Screen::License => license_view(theme),
        Screen::Keys => state.keys.as_ref().map_or_else(
            || {
                status_page(
                    theme,
                    pholix_ui::t!("settings.subtitle_keys"),
                    "",
                    "keys-empty",
                )
            },
            |keys| keys.view_in(theme, |state: &mut AppState| state.keys.as_mut()),
        ),
        Screen::SubtitleServices => state.subtitle_services.as_ref().map_or_else(
            || {
                status_page(
                    theme,
                    pholix_ui::t!("settings.subtitle_sites"),
                    "",
                    "subtitle-services-empty",
                )
            },
            |page| page.view(theme),
        ),
        Screen::TranslationServices => state.translation_services.as_ref().map_or_else(
            || {
                status_page(
                    theme,
                    pholix_ui::t!("settings.translation_services"),
                    "",
                    "translation-services-empty",
                )
            },
            |page| page.view(theme),
        ),
        Screen::TranslationServiceEdit => state.translation_edit.as_ref().map_or_else(
            || {
                status_page(
                    theme,
                    pholix_ui::t!("settings.translation_services"),
                    "",
                    "translation-edit-empty",
                )
            },
            |edit| {
                edit.view_in(theme, |state: &mut AppState| {
                    state.translation_edit.as_mut()
                })
            },
        ),
        _ => state.chatgpt_page.as_ref().map_or_else(
            || {
                status_page(
                    theme,
                    pholix_ui::t!("settings.chatgpt_title"),
                    "",
                    "chatgpt-account-empty",
                )
            },
            |page| page.view(theme),
        ),
    }
}
/// 投屏、内嵌网页与弹窗。
fn modal_view(state: &AppState, theme: &pholix_ui::Theme) -> El {
    match state.screen {
        Screen::Cast => state.cast.view(theme),
        Screen::Web => state.web.as_ref().map_or_else(
            || status_page(theme, pholix_ui::t!("app.web_title"), "", "web-empty"),
            |web| web_view(web, theme),
        ),
        _ => state.dialog.as_ref().map_or_else(
            || {
                status_page(
                    theme,
                    pholix_ui::t!("dialog.default_title"),
                    "",
                    "dialog-empty",
                )
            },
            |dialog| dialog.view_in(theme, |state: &mut AppState| state.dialog.as_mut()),
        ),
    }
}
/// 播放、更新、选集浮层与弹幕搜索：这些页面自己处理外框。
fn special_view(
    state: &AppState,
    dark: bool,
    theme: &pholix_ui::Theme,
    os_fullscreen: bool,
    chrome: rune::ChromeInsets,
) -> El {
    match state.screen {
        Screen::Player => match &state.web_parse {
            Some(job) => parse_view(job, dark),
            None => player_view(
                state,
                dark,
                state.player_fullscreen || os_fullscreen,
                chrome,
            ),
        },
        Screen::Update => update_view(state, dark),
        Screen::Picker => match (state.picker, state.detail.as_ref()) {
            (Some(kind), Some(detail)) => detail.picker_view(kind, theme),
            _ => loading(theme, pholix_ui::t!("player.title")),
        },
        _ => {
            if let Some(edit) = &state.text_edit {
                edit.view_in(theme, |state: &mut AppState| state.text_edit.as_mut())
            } else {
                state.danmaku_search_page.as_ref().map_or_else(
                    || {
                        status_page(
                            theme,
                            pholix_ui::t!("danmaku_search.title"),
                            "",
                            "danmaku-search-empty",
                        )
                    },
                    |page| {
                        page.view_in(theme, |state: &mut AppState| {
                            state.danmaku_search_page.as_mut()
                        })
                    },
                )
            }
        }
    }
}
pub(super) fn danmaku_target<'a>(sources: &'a [Danmaku], source: &'a str) -> &'a str {
    sources
        .iter()
        .map(|item| item.url.as_str())
        .find(|url| is_danmaku_source(url))
        .unwrap_or(source)
}
fn depot_view(depot: &DepotState, theme: &pholix_ui::Theme) -> El {
    let pal = theme.tv();
    if depot.pending.is_some() {
        return loading(theme, pholix_ui::t!("app.config"));
    }
    if depot.entries.is_empty() {
        let description = depot
            .error
            .as_deref()
            .unwrap_or(pholix_ui::t!("app.config_empty_desc"));
        let actions = vec![
            pholix_ui::tap_button(
                pholix_ui::t!("settings.title"),
                "depot-settings".to_owned(),
                theme,
                pholix_ui::Tap::OpenSettings,
            ),
            pholix_ui::tap_button(
                pholix_ui::t!("home.empty_action_reload"),
                "depot-reload".to_owned(),
                theme,
                pholix_ui::Tap::ReloadConfig,
            ),
        ];
        return pholix_ui::page(
            pholix_ui::t!("app.config"),
            theme,
            pholix_ui::empty_state(
                pholix_ui::EmptyState {
                    key: "depot-empty",
                    icon: "≡",
                    title: pholix_ui::t!("app.config_empty_title"),
                    description,
                    hint: pholix_ui::t!("app.config_empty"),
                    danger: depot.error.is_some(),
                },
                actions,
                theme,
            ),
        );
    }
    let mut rows = col().key("depot").w_full().gap(4.0);
    for (index, entry) in depot.entries.iter().enumerate() {
        let label = if entry.name.is_empty() {
            &entry.url
        } else {
            &entry.name
        };
        rows = rows.child(pholix_ui::tap_row(
            label,
            index == depot.cursor,
            format!("depot-{index}"),
            theme,
            pholix_ui::Tap::Depot(index),
        ));
    }
    let message = depot
        .error
        .as_deref()
        .unwrap_or(pholix_ui::t!("app.depot_help"));
    let body = rows.child(
        text(message.to_owned())
            .key("depot-help")
            .w_full()
            .wrap()
            .font(pholix_ui::tv::badge_style())
            .color(if depot.error.is_some() {
                theme.tv().danger
            } else {
                pal.ink_muted
            }),
    );
    pholix_ui::page(pholix_ui::t!("app.depot_title"), theme, body)
}
/// 播放进度文本：`00:12 ━━━●──── 10:00`；直播只显示 `LIVE`。
/// 点播时长未知（还在加载/解析）时只显示已播时间，不摆占位符也不冒充直播。
pub(super) fn scrub_line(time: f64, duration: Option<f64>, live: bool) -> String {
    const WIDTH: usize = 20;
    if live {
        return format!("LIVE  {}", clock(time));
    }
    let Some(duration) = duration.filter(|duration| *duration > 0.0) else {
        return clock(time);
    };
    let ratio = (time / duration).clamp(0.0, 1.0);
    let index = ((ratio * (WIDTH - 1) as f64).round() as usize).min(WIDTH - 1);
    let mut bar = String::new();
    for i in 0..WIDTH {
        bar.push(if i == index { '●' } else { '━' });
    }
    format!("{} {bar} {}", clock(time), clock(duration))
}
/// 画面中央区域（宽高各中间三分之一）才切换播放/暂停；其余位置单击只管控制栏显隐。
fn tap_in_middle(point: Option<rune::PointerEvent>) -> bool {
    let Some(point) = point else {
        // 键盘/无障碍激活没有坐标：保持原来的播放/暂停语义。
        return true;
    };
    point.w > 0.0
        && point.h > 0.0
        && point.x >= point.w * 0.33
        && point.x <= point.w * 0.67
        && point.y >= point.h * 0.33
        && point.y <= point.h * 0.67
}

/// 点画面：控件隐藏时先唤出；控件可见时只有点中央区域才切换播放/暂停，
/// 其它位置单击收起控制栏。锁屏时不响应。
fn player_tap(state: &mut AppState, tx: &mut Tx) {
    if state.screen != Screen::Player || state.player_locked {
        return;
    }
    if !state.player_controls_visible {
        state.note_player_interaction();
        tx.request_poll();
        return;
    }
    if tap_in_middle(tx.press_point()) {
        state.note_player_interaction();
        state.taps.push(pholix_ui::Tap::PlayerToggle);
    } else {
        state.hide_player_controls();
    }
    tx.request_poll();
}
/// 画面手势：左右拖动快退/快进，左半屏上下滑调亮度，
/// 右半屏上下滑调音量；锁屏时全部忽略。
fn player_drag(state: &mut AppState, drag: &mut Drag, _tx: &mut Tx) {
    if state.screen != Screen::Player || state.player_locked {
        return;
    }
    match drag.phase {
        Phase::Down => {
            state.drag_axis = None;
            state.seek_preview = None;
            state.drag_start_time = state.media.as_ref().map_or(0.0, rune::Player::time);
            state.refresh_system_volume();
            state.drag_start_volume = state.output_volume();
            state.drag_start_brightness = state.brightness_base();
            // 手势起手 50% = 系统当前值：往下拖到最小、往上拖到最大。
            state.drag_level_volume = 0.5;
            state.drag_level_brightness = 0.5;
        }
        Phase::Move => {
            if state.drag_axis.is_none() {
                if drag.dx.abs().max(drag.dy.abs()) < 8.0 {
                    return;
                }
                let horizontal = drag.dx.abs() >= drag.dy.abs();
                if horizontal && state.player_from_live {
                    // 直播没有可拖的进度，横滑不抢亮度/音量。
                    return;
                }
                state.drag_axis = Some(if horizontal {
                    DragAxis::Seek
                } else if drag.start_x < drag.w / 2.0 {
                    DragAxis::Brightness
                } else {
                    DragAxis::Volume
                });
            }
            let Some(clip) = state.media.as_ref() else {
                return;
            };
            match state.drag_axis {
                Some(DragAxis::Seek) => {
                    state.seek_preview =
                        drag_seek_target(state.drag_start_time, drag.dx, drag.w, clip.duration());
                    // 底栏进度条与时间读数跟着拖动预览走，与拖进度条时的表现一致。
                    state.scrub_preview = state.seek_preview;
                }
                Some(DragAxis::Brightness) => {
                    let level = drag_brightness_target(0.5, drag.dy, drag.h);
                    state.drag_level_brightness = level;
                    let target = relative_level(state.drag_start_brightness, level);
                    state.apply_player_brightness(target);
                }
                Some(DragAxis::Volume) => {
                    let level = drag_volume_target(0.5, drag.dy, drag.h);
                    state.drag_level_volume = level;
                    let target = relative_level(state.drag_start_volume, level);
                    state.set_output_volume(target);
                }
                None => {}
            }
        }
        Phase::Up => {
            let target = state.seek_preview.take();
            state.scrub_preview = None;
            let axis = state.drag_axis.take();
            if drag.cancelled() {
                if axis == Some(DragAxis::Volume) {
                    let volume = state.drag_start_volume;
                    state.set_output_volume(volume);
                }
                if axis == Some(DragAxis::Brightness) {
                    let brightness = state.drag_start_brightness;
                    state.apply_player_brightness(brightness);
                }
            } else if let Some(target) = target
                && let Some(clip) = state.media.as_ref()
            {
                clip.seek(target);
            }
            if axis == Some(DragAxis::Volume) {
                state.persist_volume();
            }
        }
    }
}
/// 长按画面加速：按住期间临时切到 2x，松手恢复原倍速。
fn player_speed_drag(state: &mut AppState, drag: &mut Drag, _tx: &mut Tx) {
    if state.screen != Screen::Player || state.player_locked {
        return;
    }
    match drag.phase {
        Phase::Down => {
            if state.player_speed_hold.is_some() {
                return;
            }
            let Some(clip) = state.media.as_ref() else {
                return;
            };
            if clip.state() != rune::PlayerState::Playing {
                return;
            }
            let rate = clip.rate();
            let hold = state.hold_speed_rate();
            if rate >= hold - 0.01 {
                return;
            }
            state.player_speed_hold = Some(rate);
            clip.set_rate(hold);
        }
        Phase::Move => {}
        Phase::Up => {
            let Some(original) = state.player_speed_hold.take() else {
                return;
            };
            if let Some(clip) = state.media.as_ref() {
                clip.set_rate(original);
            }
        }
    }
}
/// 双击画面：切换全屏（锁屏时不响应）。
fn player_double_press(state: &mut AppState, tx: &mut Tx) {
    if state.screen != Screen::Player || state.player_locked {
        return;
    }
    state.toggle_player_fullscreen(tx);
}
/// 手势反馈浮层：快进/快退秒数、亮度/音量百分比、长按倍速与轻提示，交给通用组件渲染。
fn player_gesture_hud(state: &AppState, clip: &Player) -> Option<El> {
    use pholix_ui::player::{PlayerHud, PlayerHudKind};
    if state.player_locked {
        return None;
    }
    if let Some(notice) = state.player_notice.as_ref()
        && state.drag_axis.is_none()
        && state.player_speed_hold.is_none()
    {
        return Some(pholix_ui::player::hud(&PlayerHud {
            kind: PlayerHudKind::Notice,
            text: &notice.text,
            level: None,
        }));
    }
    if state.drag_axis == Some(DragAxis::Seek) {
        // 横滑快进/快退只亮起进度条圆点并浮出小字提示，中央不再弹大卡片。
        return None;
    }
    let (kind, title, level) = if state.player_speed_hold.is_some() {
        (
            PlayerHudKind::Speed,
            pholix_ui::tf!(
                "player.hold_speed",
                ("speed", &rate_label(state.hold_speed_rate()))
            ),
            None,
        )
    } else {
        match state.drag_axis? {
            DragAxis::Seek => {
                let target = state.seek_preview?;
                let delta = (target - state.drag_start_time).round() as i64;
                let label = if delta >= 0 {
                    pholix_ui::tf!("player.seek_forward", ("seconds", &delta))
                } else {
                    pholix_ui::tf!("player.seek_backward", ("seconds", &delta.abs()))
                };
                let time = match clip.duration().filter(|duration| *duration > 0.0) {
                    Some(duration) => format!("{} / {}", clock(target), clock(duration)),
                    None => clock(target),
                };
                (PlayerHudKind::Seek, format!("{label} · {time}"), None)
            }
            DragAxis::Brightness => {
                // HUD 显示相对档位：50% 就是起手时的系统当前值。
                let level = state.drag_level_brightness.clamp(0.0, 1.0);
                let percent = (level * 100.0).round() as i32;
                (
                    PlayerHudKind::Brightness,
                    pholix_ui::tf!("player.brightness_percent", ("percent", &percent)),
                    Some(level),
                )
            }
            DragAxis::Volume => {
                let level = state.drag_level_volume.clamp(0.0, 1.0);
                let percent = (level * 100.0).round() as i32;
                (
                    PlayerHudKind::Volume,
                    pholix_ui::tf!("player.volume_percent", ("percent", &percent)),
                    Some(level),
                )
            }
        }
    };
    Some(pholix_ui::player::hud(&PlayerHud {
        kind,
        text: &title,
        level,
    }))
}
/// 进度条上方的小字提示：横滑带相对秒数，拖动进度条只显示目标时间。
fn player_scrub_hint(state: &AppState, duration: Option<f64>) -> Option<String> {
    let target = state.scrub_preview?;
    let time = match duration {
        Some(duration) => format!("{} / {}", clock(target), clock(duration)),
        None => clock(target),
    };
    if state.drag_axis == Some(DragAxis::Seek) {
        let delta = (target - state.drag_start_time).round() as i64;
        if delta != 0 {
            let label = if delta > 0 {
                pholix_ui::tf!("player.seek_forward", ("seconds", &delta))
            } else {
                pholix_ui::tf!("player.seek_backward", ("seconds", &delta.abs()))
            };
            return Some(format!("{label} · {time}"));
        }
    }
    Some(time)
}

/// 进度条拖动：按下/移动用 `seek_fast` 预览，松手精确 seek。
fn player_scrub_drag(state: &mut AppState, drag: &mut Drag, _tx: &mut Tx) {
    let Some(clip) = state.media.as_ref() else {
        return;
    };
    let Some(target) = scrub_target(drag.x, drag.w, clip.duration()) else {
        return;
    };
    match drag.phase {
        Phase::Down => {
            clip.seek_fast(target);
            state.scrub_preview = Some(target);
        }
        Phase::Move => {
            clip.seek_fast(target);
            state.scrub_preview = Some(target);
        }
        Phase::Up => {
            state.scrub_preview = None;
            let final_time = if drag.cancelled() {
                clip.time()
            } else {
                target
            };
            clip.seek(final_time);
        }
    }
}
pub(super) fn scale_label(mode: u8) -> &'static str {
    match mode {
        1 => pholix_ui::t!("player.scale_stretch"),
        2 => pholix_ui::t!("player.scale_crop"),
        _ => pholix_ui::t!("player.scale_fit"),
    }
}
/// 三种模式到 Rune 画面适配的映射。
pub(super) fn player_fit(mode: u8) -> SurfaceFit {
    match mode {
        1 => SurfaceFit::Stretch,
        2 => SurfaceFit::Fill,
        _ => SurfaceFit::Fit,
    }
}
/// 更新页：版本说明、进度/结果与操作按钮。
fn update_view(state: &AppState, dark: bool) -> El {
    let theme = pholix_ui::Theme::new(dark, &state.taps);
    let pal = theme.tv();
    let update = &state.update;
    let title = update_title(update);
    let mut body = col().w_full().gap(8.0);
    if let Some(release) = &update.release {
        let notes = if release.notes.is_empty() {
            pholix_ui::t!("update.note_empty").to_owned()
        } else {
            release.notes.clone()
        };
        body = body.child(
            text(notes)
                .key("update-notes")
                .w_full()
                .wrap()
                .font(pholix_ui::tv::caption_style())
                .color(pal.ink_muted),
        );
    }
    let status = update_status(update);
    if !status.is_empty() {
        body = body.child(
            text(status)
                .key("update-status")
                .w_full()
                .wrap()
                .font(pholix_ui::tv::badge_style())
                .color(pal.ink_muted),
        );
    }
    if !update.note.is_empty() {
        body = body.child(
            text(update.note.clone())
                .key("update-note")
                .w_full()
                .wrap()
                .font(pholix_ui::tv::badge_style())
                .color(pal.ink_muted),
        );
    }
    body = body.child(update_buttons(update, &theme));
    pholix_ui::page(&title, &theme, body)
}
/// 有可用版本时标题带上版本号。
fn update_title(update: &UpdateState) -> String {
    match (&update.release, update.stage) {
        (
            Some(release),
            UpdateStage::Available
            | UpdateStage::Downloading
            | UpdateStage::Ready
            | UpdateStage::Failed,
        ) => pholix_ui::tf!("update.new_version", ("version", &release.package.version)),
        _ => pholix_ui::t!("update.title").to_owned(),
    }
}
/// 更新阶段的一句话状态；下载中带百分比。
fn update_status(update: &UpdateState) -> String {
    match update.stage {
        UpdateStage::Idle => String::new(),
        UpdateStage::Checking => pholix_ui::t!("update.checking").to_owned(),
        UpdateStage::UpToDate => pholix_ui::t!("update.up_to_date").to_owned(),
        UpdateStage::Available => pholix_ui::t!("update.available").to_owned(),
        UpdateStage::Downloading => {
            let percent = update
                .progress
                .0
                .saturating_mul(100)
                .checked_div(update.progress.1)
                .unwrap_or(0);
            pholix_ui::tf!("update.downloading", ("percent", &percent))
        }
        UpdateStage::Ready => pholix_ui::t!("update.ready").to_owned(),
        UpdateStage::Failed => pholix_ui::t!("update.failed").to_owned(),
    }
}
/// 主按钮随阶段变化，取消按钮常驻。
fn update_buttons(update: &UpdateState, theme: &pholix_ui::Theme) -> El {
    let mut buttons = row().w_full().gap(8.0);
    if let Some(label) = update_confirm_label(update.stage) {
        buttons = buttons.child(pholix_ui::tap_button(
            label,
            "update-confirm".to_owned(),
            theme,
            pholix_ui::Tap::UpdateConfirm,
        ));
    }
    let cancel = if update.stage == UpdateStage::Downloading {
        pholix_ui::t!("update.cancel_download")
    } else {
        pholix_ui::t!("update.cancel")
    };
    buttons.child(pholix_ui::tap_button(
        cancel,
        "update-cancel".to_owned(),
        theme,
        pholix_ui::Tap::UpdateCancel,
    ))
}
/// 各阶段主按钮的文案；没有主操作时为 `None`。
fn update_confirm_label(stage: UpdateStage) -> Option<&'static str> {
    match stage {
        UpdateStage::Available => Some(pholix_ui::t!("update.confirm")),
        UpdateStage::Ready => Some(pholix_ui::t!("update.install")),
        UpdateStage::Failed => Some(pholix_ui::t!("update.retry")),
        _ => None,
    }
}
/// 安装动作的对外地址：动作自带地址优先，否则依次退回发布页与下载地址。
pub(super) fn install_url(action: &InstallAction, page: &str, download: &str) -> String {
    if let InstallAction::OpenUrl(url) = action
        && !url.is_empty()
    {
        return url.clone();
    }
    if page.is_empty() {
        download.to_owned()
    } else {
        page.to_owned()
    }
}
/// 执行平台安装动作，错误统一成字符串。
pub(super) fn run_install(action: &InstallAction, url: &str, tx: &mut Tx) -> Result<(), String> {
    match action {
        InstallAction::OpenPath(path) => tx.open_path(path).map_err(|error| format!("{error}")),
        InstallAction::InstallApk(path) => {
            pholix_platform::install_package(path).map_err(|error| error.to_string())
        }
        InstallAction::OpenUrl(_) => tx.open_url(url).map_err(|error| format!("{error}")),
    }
}
/// 网页解析进行中的播放页：系统 WebView 铺满内容区，上面只有一行状态。
fn parse_view(job: &crate::webparse::WebParse, dark: bool) -> El {
    let pal = pholix_ui::tv::Palette::new(dark);
    let mut page = col()
        .key("parse-page")
        .w_full()
        .h_full()
        .fill(pal.screen)
        .gap(8.0)
        .px(16.0)
        .py(16.0)
        .child(
            text(pholix_ui::t!("player.parsing").to_owned())
                .font(pholix_ui::tv::caption_style())
                .color(pal.ink_muted),
        );
    if let Some(overlay) = job.overlay() {
        page = page.child(
            el().key("parse-webview-host")
                .w_full()
                .h_full()
                .child(overlay),
        );
    }
    page
}
/// 播放页标题：曲名优先，有独立艺人时拼成「曲名 · 艺人」。
fn player_title(state: &AppState) -> String {
    if state.player_title.is_empty() {
        return pholix_ui::t!("player.title").to_owned();
    }
    if state.player_artist.is_empty() || state.player_artist == state.player_title {
        return state.player_title.clone();
    }
    format!("{} · {}", state.player_title, state.player_artist)
}
/// 选集/线路浮层入口；直播或非详情来源时没有。
fn player_picker_controls(state: &AppState, theme: &pholix_ui::Theme) -> Option<El> {
    (state.detail.is_some() && !state.player_from_live && state.player_returns_to_detail()).then(
        || {
            row()
                .key("player-picker-controls")
                .flex_wrap()
                .w_full()
                .gap(8.0)
                .child(pholix_ui::tap_button(
                    pholix_ui::t!("detail.picker_episode"),
                    "player-episodes".to_owned(),
                    theme,
                    pholix_ui::Tap::PlayerEpisodes,
                ))
                .child(pholix_ui::tap_button(
                    pholix_ui::t!("player.lines"),
                    "player-lines".to_owned(),
                    theme,
                    pholix_ui::Tap::PlayerLines,
                ))
                .child(pholix_ui::tap_button(
                    if state.rev_sort {
                        pholix_ui::t!("player.episodes_asc")
                    } else {
                        pholix_ui::t!("player.episodes_desc")
                    },
                    "player-rev-sort".to_owned(),
                    theme,
                    pholix_ui::Tap::PlayerRevSort,
                ))
                .child(pholix_ui::tap_button(
                    if state.rev_play {
                        pholix_ui::t!("player.play_asc")
                    } else {
                        pholix_ui::t!("player.play_desc")
                    },
                    "player-rev-play".to_owned(),
                    theme,
                    pholix_ui::Tap::PlayerRevPlay,
                ))
        },
    )
}
/// 选集/线路之外的顺序开关：桌面整屏抽屉里只放这两个，避免和底栏的选集/线路重复。
fn player_order_controls(state: &AppState, theme: &pholix_ui::Theme) -> Option<El> {
    (state.detail.is_some() && !state.player_from_live && state.player_returns_to_detail()).then(
        || {
            row()
                .key("player-order-controls")
                .w_full()
                .gap(8.0)
                .child(pholix_ui::tap_button(
                    if state.rev_sort {
                        pholix_ui::t!("player.episodes_asc")
                    } else {
                        pholix_ui::t!("player.episodes_desc")
                    },
                    "player-rev-sort".to_owned(),
                    theme,
                    pholix_ui::Tap::PlayerRevSort,
                ))
                .child(pholix_ui::tap_button(
                    if state.rev_play {
                        pholix_ui::t!("player.play_asc")
                    } else {
                        pholix_ui::t!("player.play_desc")
                    },
                    "player-rev-play".to_owned(),
                    theme,
                    pholix_ui::Tap::PlayerRevPlay,
                ))
        },
    )
}

/// 设置面板里的只读信息胶囊（解码方式、倒计时），不可点。
fn info_chip(label: &str, key: &str, theme: &pholix_ui::Theme) -> El {
    let pal = theme.tv();
    el().key(key)
        .h(44.0)
        .px(16.0)
        .radius(pholix_ui::tv::RADIUS_PILL)
        .fill(pal.fill_normal)
        .border(1.0, pal.stroke_soft)
        .center()
        .child(
            text(label.to_owned())
                .font(pholix_ui::tv::label_style())
                .color(pal.ink_muted)
                .max_lines(1),
        )
}
/// 倍速滑杆：0.1–5.0，拖动即时生效，松手写入默认倍速与历史。
fn rate_slider(rate: f32, theme: &pholix_ui::Theme) -> El {
    let pal = theme.tv();
    el().key("player-rate-slider")
        .grow(1.0)
        .min_w(120.0)
        .h(28.0)
        .hit_slop_xy(0.0, pholix_ui::tv::touch_slop(28.0))
        .center_y()
        .focusable(true)
        .role("slider")
        .label(pholix_ui::t!("player.rate"))
        .range_value(f64::from(rate), f64::from(RATE_MIN), f64::from(RATE_MAX))
        .range_step(0.1)
        .on_drag(player_rate_drag)
        .child(
            row()
                .key("player-rate-track")
                .w_full()
                .h(4.0)
                .radius(2.0)
                .fill(pal.fill_active)
                .items_center()
                .child(
                    row()
                        .key("player-rate-fill")
                        .h_full()
                        .w_frac(rate_slider_fraction(rate))
                        .min_w(12.0)
                        .radius(2.0)
                        .fill(pal.primary)
                        .justify_end()
                        .items_center()
                        .child(
                            el().key("player-rate-knob")
                                .w(12.0)
                                .h(12.0)
                                .radius(6.0)
                                .fill(pal.primary),
                        ),
                ),
        )
}

/// 音量滑块：只出现在「更多设置」抽屉里，静音时显示为空，拖动即解除静音。
/// 播放页同一时刻只有一条进度条——音量不常驻底栏，免得看起来像第二条进度条。
fn player_volume_control(muted: bool, level: f32, width: f32) -> El {
    let volume = if muted { 0.0 } else { level.clamp(0.0, 1.0) };
    el().key("player-volume")
        .w(width)
        .h(28.0)
        .hit_slop_xy(0.0, pholix_ui::tv::touch_slop(28.0))
        .center_y()
        .focusable(true)
        .role("slider")
        .label(pholix_ui::t!("player.volume_label"))
        .range_value(f64::from(volume), 0.0, 1.0)
        .range_step(0.05)
        .on_drag(player_volume_drag)
        .child(
            row()
                .key("player-volume-track")
                .w_full()
                .h(4.0)
                .radius(2.0)
                .fill(Color::WHITE.alpha(0.24))
                .items_center()
                .child(
                    row()
                        .key("player-volume-fill")
                        .h_full()
                        .w_frac(volume)
                        .min_w(8.0)
                        .radius(2.0)
                        .fill(Color::WHITE)
                        .justify_end()
                        .items_center()
                        .child(
                            el().key("player-volume-knob")
                                .w(12.0)
                                .h(12.0)
                                .radius(6.0)
                                .fill(Color::WHITE),
                        ),
                ),
        )
}
/// 倍速文案：1x / 1.25x / 1.5x，去掉多余的尾随 0。
pub(super) fn rate_label(rate: f32) -> String {
    let rate = if rate.is_finite() && rate > 0.0 {
        rate
    } else {
        1.0
    };
    let text = format!("{rate:.2}");
    let trimmed = text.trim_end_matches('0').trim_end_matches('.');
    format!("{trimmed}x")
}
/// 弹幕层；关闭时留一个空占位，布局高度不变。
fn player_danmaku_layer(state: &AppState, clip: &Player, stage_height: f32) -> El {
    if !state.danmaku_on {
        return el().key("player-danmaku-layer");
    }
    let now = clip.time();
    let seconds = f64::from(state.settings.danmaku_seconds());
    let (start, end) = danmaku_window(&state.danmaku, now, seconds);
    let items = danmaku_items(&state.danmaku[start..end]);
    let lanes = state.danmaku_lanes.get(start..end).unwrap_or(&[]);
    let style = pholix_ui::player::PlayerDanmakuStyle {
        scale: state.settings.danmaku_scale(),
        alpha: state.settings.danmaku_alpha(),
        seconds,
        show_scroll: state.settings.danmaku_show_scroll(),
        show_top: state.settings.danmaku_show_top(),
        show_bottom: state.settings.danmaku_show_bottom(),
        edge: state.settings.danmaku_edge(),
        bold: state.settings.danmaku_bold(),
        family: state.danmaku_font_family.as_deref(),
    };
    let props = pholix_ui::player::PlayerDanmaku {
        items: &items,
        lanes,
        now,
        stage_height,
        style: &style,
    };
    pholix_ui::player::danmaku(&props)
}
/// 音量滑块拖动：横向位置即音量（0..1），松手落盘。
fn player_volume_drag(state: &mut AppState, drag: &mut Drag, _tx: &mut Tx) {
    if drag.w <= 0.0 {
        return;
    }
    let volume = (drag.x / drag.w).clamp(0.0, 1.0);
    state.set_output_volume(volume);
    if drag.phase == Phase::Up {
        state.persist_volume();
    }
}
/// 倍速滑杆：位置直接映射到 0.1–5.0（0.1 一档），拖动中只改播放器，松手落盘。
fn player_rate_drag(state: &mut AppState, drag: &mut Drag, tx: &mut Tx) {
    if state.screen != Screen::Player || state.player_locked || drag.w <= 0.0 {
        return;
    }
    if state.preview_player_rate(rate_slider_target(drag.x / drag.w)) {
        tx.request_poll();
    }
    if drag.phase == Phase::Up {
        state.commit_player_rate();
        tx.request_poll();
    }
}
impl pholix_ui::player::PlayerHost for AppState {
    fn player_action(&mut self, action: pholix_ui::player::PlayerAction, tx: &mut Tx) {
        use pholix_ui::player::PlayerAction;
        let tap = match action {
            PlayerAction::Step(steps) => {
                player_scrub_step(self, steps, tx);
                None
            }
            PlayerAction::VolumeHover(open) => {
                if self.player_volume_open != open {
                    self.player_volume_open = open;
                    tx.request_poll();
                }
                None
            }
            PlayerAction::SeekTo(value) => {
                player_scrub_set(self, value, tx);
                None
            }
            PlayerAction::SetFullscreen(active) => {
                self.set_player_fullscreen(active, tx);
                None
            }
            PlayerAction::Rotate => Some(pholix_ui::Tap::PlayerRotate),
            PlayerAction::Back => Some(pholix_ui::Tap::Back),
            PlayerAction::Cast => Some(pholix_ui::Tap::PlayerCast),
            PlayerAction::Info => Some(pholix_ui::Tap::PlayerInfo),
            PlayerAction::Favorite => Some(pholix_ui::Tap::PlayerFavorite),
            PlayerAction::Lock => Some(pholix_ui::Tap::PlayerLock),
            PlayerAction::MarkOpening => Some(pholix_ui::Tap::PlayerOpening),
            PlayerAction::MarkEnding => Some(pholix_ui::Tap::PlayerEnding),
            PlayerAction::OpenSkipSheet => Some(pholix_ui::Tap::PlayerSkipSheet),
            PlayerAction::Retry => Some(pholix_ui::Tap::PlayerRetry),
            PlayerAction::SwitchSource => Some(pholix_ui::Tap::PlayerSwitchSource),
            PlayerAction::Toggle => Some(pholix_ui::Tap::PlayerToggle),
            PlayerAction::Prev => Some(pholix_ui::Tap::PlayerPrev),
            PlayerAction::Next => Some(pholix_ui::Tap::PlayerNext),
            PlayerAction::SeekBy(secs) => Some(pholix_ui::Tap::PlayerSeekBy(secs)),
            PlayerAction::ToggleMute => Some(pholix_ui::Tap::PlayerMute),
            PlayerAction::ToggleRate => Some(pholix_ui::Tap::PlayerSpeed),
            PlayerAction::ToggleSubtitle => Some(pholix_ui::Tap::PlayerSubtitle),
            PlayerAction::ToggleDanmaku => Some(pholix_ui::Tap::PlayerDanmaku),
            PlayerAction::OpenEpisodes => Some(pholix_ui::Tap::PlayerEpisodes),
            PlayerAction::OpenLines => Some(pholix_ui::Tap::PlayerLines),
            PlayerAction::ToggleMore => Some(pholix_ui::Tap::PlayerMore),
        };
        if let Some(tap) = tap {
            self.taps.push(tap);
            tx.request_poll();
        }
    }
    fn player_scrub_drag(&mut self, drag: &mut Drag, tx: &mut Tx) {
        player_scrub_drag(self, drag, tx);
    }
    fn player_volume_drag(&mut self, drag: &mut Drag, tx: &mut Tx) {
        player_volume_drag(self, drag, tx);
    }
}
/// 步进：一次移动总时长的 1/20（0.1–5 秒）。
fn player_scrub_step(state: &mut AppState, steps: i32, _: &mut Tx) {
    let Some(clip) = state.media.as_ref() else {
        return;
    };
    let Some(duration) = clip.duration().filter(|duration| *duration > 0.0) else {
        return;
    };
    let step = (duration / 20.0).clamp(0.1, 5.0);
    clip.seek((clip.time() + f64::from(steps) * step).clamp(0.0, duration));
}
/// 直接设值：无障碍拖动与点击轨道都走这里。
fn player_scrub_set(state: &mut AppState, value: f64, _: &mut Tx) {
    if let Some(clip) = state.media.as_ref() {
        clip.seek(value);
    }
}
/// 播放页「音轨翻译」面板：状态、目标语言、开始/停止。
fn voice_view(state: &AppState, theme: &pholix_ui::Theme) -> El {
    let pal = theme.tv();
    let running = matches!(state.voice.status(), VoiceStatus::Running);
    let action = if running {
        pholix_ui::t!("voice.action_stop")
    } else {
        pholix_ui::t!("voice.action_start")
    };
    let status = match state.voice.status() {
        VoiceStatus::Idle => pholix_ui::t!("voice.status_idle").to_owned(),
        VoiceStatus::Running => pholix_ui::t!("voice.status_running").to_owned(),
        VoiceStatus::Done(count) => pholix_ui::tf!("voice.status_done", ("count", &count)),
        VoiceStatus::Failed(error) => pholix_ui::tf!("voice.status_failed", ("error", &error)),
    };
    let language = pholix_ui::tf!(
        "voice.target_language",
        ("language", &state.voice.language_label())
    );
    // 主操作是「开始/停止翻译」，单独一枚实心按钮；目标语言才是可左右切换的设置行。
    let body = col()
        .key("voice-body")
        .gap(12.0)
        .w_full()
        .max_w(520.0)
        .child(row().w_full().child(pholix_ui::tap_button_primary(
            action,
            "voice-action".to_owned(),
            theme,
            pholix_ui::Tap::VoiceToggle,
        )))
        .child(pholix_ui::card_group(
            "voice-language-group",
            vec![pholix_ui::tap_row(
                &language,
                state.voice.cursor() == VOICE_LANGUAGE_ROW,
                "voice-language".to_owned(),
                theme,
                pholix_ui::Tap::VoiceLanguage,
            )],
            theme,
        ));
    let mut layout = col().key("voice-layout").gap(12.0).child(body).child(
        el().key("voice-status-box")
            .w_full()
            .max_w(520.0)
            .px(16.0)
            .py(12.0)
            .radius(pholix_ui::tv::RADIUS_CARD)
            .fill(pal.fill_normal)
            .child(
                text(status)
                    .key("voice-status")
                    .w_full()
                    .wrap()
                    .font(pholix_ui::tv::badge_style())
                    .color(pal.ink_muted),
            ),
    );
    if pholix_ui::responsive::show_shortcuts() {
        layout = layout.child(
            text(pholix_ui::t!("voice.help"))
                .key("voice-help")
                .w_full()
                .max_w(520.0)
                .wrap()
                .font(pholix_ui::tv::badge_style())
                .color(pal.ink_muted),
        );
    }
    pholix_ui::page(pholix_ui::t!("voice.title"), theme, layout)
}
/// 播放页「更多设置」里的胶囊按钮：保持 44pt 触摸最小高度。
fn player_chip(label: &str, key: &str, theme: &pholix_ui::Theme, tap: pholix_ui::Tap) -> El {
    pholix_ui::tap_button(label, key.to_owned(), theme, tap).h(44.0)
}

/// 「更多设置」的分组：一行小标题 + 若干控制行。
fn more_group(key: &str, title: &str, rows: Vec<El>, pal: pholix_ui::tv::Palette) -> El {
    let mut group = col().key(key).w_full().gap(8.0);
    group = group.child(
        text(title)
            .key(format!("{key}-title"))
            .w_full()
            .font(pholix_ui::tv::badge_style())
            .color(pal.ink_muted),
    );
    for row in rows {
        group = group.child(row);
    }
    group
}

/// 错误面板：把应用的换源状态与文案映射给通用组件。
fn player_error_panel(state: &AppState, message: &str, theme: &pholix_ui::Theme) -> El {
    let labels = pholix_ui::player::PlayerErrorLabels {
        retry: pholix_ui::t!("app.retry"),
        switch_source: pholix_ui::t!("player.switch_source"),
        back: pholix_ui::t!("app.back"),
    };
    let props = pholix_ui::player::PlayerError {
        message,
        switching: state.fallback_stage.is_some(),
        can_switch_source: !state.player_from_live
            && state.detail.is_some()
            && !state.fallback_exhausted,
        labels: &labels,
    };
    pholix_ui::player::error_panel::<AppState>(&props, theme)
}

/// 电视遥控播放页菜单：浮在舞台右侧的纵向按键列表，聚焦项描边高亮。
fn player_remote_menu_layer(
    state: &AppState,
    cursor: usize,
    theme: &pholix_ui::Theme,
    stage_height: f32,
) -> El {
    use super::player_remote::{
        PlayerRemoteGroup, player_remote_active_group, player_remote_group_range,
        player_remote_items,
    };
    let pal = theme.tv();
    let items = player_remote_items(state);
    let active = player_remote_active_group(&items, cursor);
    // 焦点组标签：只展示当前状态下有内容的组，当前组高亮；左右键切换。
    let mut tabs = row()
        .key("player-remote-groups")
        .w_full()
        .gap(4.0)
        .flex_wrap();
    for group in PlayerRemoteGroup::ALL {
        if player_remote_group_range(&items, group).is_none() {
            continue;
        }
        let selected = group == active;
        tabs = tabs.child(
            el().key(format!("player-remote-group-{}", group.slug()))
                .px(12.0)
                .py(4.0)
                .radius(pholix_ui::tv::RADIUS_ITEM)
                .fill(if selected {
                    pal.fill_focus
                } else {
                    Color::TRANSPARENT
                })
                .child(
                    text(group.tab_label())
                        .font(pholix_ui::tv::label_style())
                        .color(if selected { pal.ink } else { pal.ink_muted })
                        .max_lines(1),
                ),
        );
    }
    // 菜单高度对齐整行：底部不出现只露出半行的条目。
    const ROW_H: f32 = 48.0;
    const ROW_GAP: f32 = 8.0;
    let available = (stage_height - 132.0).max(120.0);
    let visible_rows = (((available + ROW_GAP) / (ROW_H + ROW_GAP)).floor() as usize).max(2);
    let list_max_h = visible_rows as f32 * ROW_H + (visible_rows - 1) as f32 * ROW_GAP;
    let (start, end) = player_remote_group_range(&items, active).unwrap_or((0, items.len()));
    let mut list = col()
        .key("player-remote-list")
        .w_full()
        .gap(8.0)
        .max_h(list_max_h)
        .scroll(rune::ScrollSpec::default());
    for (index, item) in items.iter().enumerate().take(end).skip(start) {
        let selected = index == cursor;
        list = list.child(
            row()
                .key(format!("player-remote-{index}"))
                .w_full()
                .h(ROW_H)
                .px(16.0)
                .items_center()
                .radius(pholix_ui::tv::RADIUS_CARD)
                .fill(if selected {
                    pal.fill_focus
                } else {
                    pal.fill_normal
                })
                .border(
                    if selected {
                        pholix_ui::tv::Palette::focus_width(true)
                    } else {
                        0.0
                    },
                    pal.stroke_focus,
                )
                .child(
                    text(item.label.clone())
                        .font(pholix_ui::tv::label_style())
                        .color(if selected { pal.ink } else { pal.ink_muted })
                        .max_lines(1),
                )
                .on_press(theme.press(item.tap)),
        );
    }
    row()
        .key("player-remote-layer")
        .absolute(0.0, 0.0)
        .w_full()
        .h_full()
        .justify_end()
        .items_center()
        .pr(16.0)
        .child(
            col()
                .key("player-remote-panel")
                .w(320.0)
                .gap(12.0)
                .px(12.0)
                .py(12.0)
                .radius(pholix_ui::tv::RADIUS_SHEET)
                .fill(Color::BLACK.alpha(0.72))
                .border(1.0, Color::WHITE.alpha(0.18))
                .child(tabs)
                .child(list)
                .child(
                    text(pholix_ui::t!("player.remote_hint"))
                        .key("player-remote-hint")
                        .w_full()
                        .wrap()
                        .font(pholix_ui::tv::label_style())
                        .color(Color::WHITE.alpha(0.56)),
                ),
        )
}

/// 是否显示舞台中央的大播放键：缓冲中、有错误、已播完或正在播放时都不显示。
pub(super) fn shows_center_play(state: &AppState, clip: &Player, buffering: bool) -> bool {
    !buffering
        && state.error.is_none()
        && !state.player_locked
        && !clip.is_playing()
        && !matches!(
            clip.state(),
            rune::PlayerState::Ended | rune::PlayerState::Failed(_)
        )
}

/// 起播解析中的播放页外壳：黑底 + 返回键 + 舞台中央「正在加载…」，与播放页同一套观感。
/// 请求/嗅探/网页解析在途且还没有播放器时用它，而不是切到浅色的独立加载占位页。
fn player_loading_view(theme: &pholix_ui::Theme) -> El {
    let props = pholix_ui::player::PlayerBuffering {
        label: pholix_ui::t!("app.loading"),
    };
    col()
        .key("player")
        .w_full()
        .h_full()
        .fill(Color::BLACK)
        .child(
            row()
                .w_full()
                .px(16.0)
                .pt(12.0)
                .child(pholix_ui::sheet_back(
                    pholix_ui::t!("app.back"),
                    "back",
                    theme,
                    pholix_ui::Tap::Back,
                )),
        )
        .child(
            el().key("player-stage-loading")
                .w_full()
                .grow(1.0)
                .fill(Color::BLACK)
                .child(pholix_ui::player::buffering(&props, theme)),
        )
}

fn player_view(state: &AppState, _dark: bool, fullscreen: bool, chrome: rune::ChromeInsets) -> El {
    let theme = pholix_ui::Theme::new(true, &state.taps);
    let pal = theme.tv();
    let title = player_title(state);
    let (window_w, window_h) = rune::memo::window_size().unwrap_or((960.0, 600.0));
    // 紧凑两行底栏：手机竖屏（底部导航），以及窄于桌面单行底栏所需宽度（约 850pt）的窗口
    // （横屏手机、小窗口）——否则右侧全屏/设置等操作会被裁掉。
    let compact = pholix_ui::responsive::current().uses_bottom_nav() || window_w < 880.0;
    // 弹幕/底部固定弹幕仍按舞台高度定位；真实舞台由弹性布局吃掉剩余高度。
    let stage_height = (window_h - if compact { 280.0 } else { 200.0 }).max(200.0);
    // 请求、嗅探或网页解析在途时还没有播放器：给播放页外壳（黑底 + 返回键 + 舞台中央「正在加载」），
    // 不切到浅色占位页——等待期间用户能看见播放器、也能直接返回。
    if state.media.is_none()
        && (state.pending.is_some() || state.sniff_pending.is_some() || state.web_parse.is_some())
    {
        return player_loading_view(&theme);
    }
    let Some(clip) = state.media.as_ref() else {
        if let Some(message) = state.error.as_deref() {
            return col()
                .key("player")
                .w_full()
                .h_full()
                .fill(Color::BLACK)
                .child(
                    row()
                        .w_full()
                        .px(16.0)
                        .pt(12.0)
                        .child(pholix_ui::sheet_back(
                            pholix_ui::t!("app.back"),
                            "back",
                            &theme,
                            pholix_ui::Tap::Back,
                        )),
                )
                .child(
                    col()
                        .w_full()
                        .grow(1.0)
                        .center()
                        .child(player_error_panel(state, message, &theme)),
                );
        }
        let message = pholix_ui::t!("player.no_source");
        return status_page(
            &theme,
            pholix_ui::t!("player.title"),
            message,
            "player-error",
        );
    };
    // Android 系统画中画浮窗：只画视频画面，其余界面全部让位。
    let pip_window = state.player_in_pip;
    // 音轨翻译有当前译文时覆盖字幕层；否则用普通字幕轨。
    let subtitle = state
        .voice
        .caption_at(clip.time())
        .map_or_else(|| state.subtitle_at(clip.time()).to_owned(), str::to_owned);
    let fit = if pip_window {
        SurfaceFit::Fit
    } else {
        player_fit(state.scale_mode())
    };

    let stage_title = if state.player_title.is_empty() {
        String::new()
    } else {
        state.player_title.clone()
    };
    let stage_meta = {
        let mut parts: Vec<String> = Vec::new();
        if !state.player_artist.is_empty() && state.player_artist != state.player_title {
            parts.push(state.player_artist.clone());
        }
        if let Some(site) = state.current_site.as_ref()
            && !site.name.is_empty()
        {
            parts.push(site.name.clone());
        }
        parts.join(" · ")
    };
    // 沉浸式舞台：视频占满剩余高度，返回/标题叠在顶部，字幕贴视频下缘。
    // 缓冲 spinner 只在「确实想播但还没出帧」时出现；用户暂停在缓冲帧上时让位给中央播放键。
    let buffering = (matches!(clip.state(), rune::PlayerState::Loading) && clip.is_playing())
        || (state.player_from_live
            && clip.time() <= 0.0
            && !matches!(
                clip.state(),
                rune::PlayerState::Playing
                    | rune::PlayerState::Failed(_)
                    | rune::PlayerState::Ended
            ));
    let rotation = state.player_rotation % 4;
    let (stage_w, stage_h) = rune::memo::window_size().unwrap_or((960.0, 600.0));
    let mut surface = el()
        .key("player-video")
        .w_full()
        .h_full()
        .role("button")
        .label(pholix_ui::t!("player.title").to_owned())
        .on_drag(player_drag)
        .on_long_press_drag(player_speed_drag)
        .on_double_press(player_double_press)
        .on_press(player_tap);
    if rotation > 0 {
        let radians = std::f32::consts::FRAC_PI_2 * f32::from(rotation);
        let scale = if rotation % 2 == 1 && stage_w > 0.0 && stage_h > 0.0 {
            (stage_w / stage_h).min(stage_h / stage_w)
        } else {
            1.0
        };
        surface = surface.rotate(radians).scale(scale);
    }
    let picture = video_picture_available();
    surface = if picture {
        surface.video(clip, fit)
    } else if state.error.is_some() {
        // 错误层已经说明了问题；底下的「无法显示画面」提示不再叠出来制造两层字。
        surface
    } else {
        let labels = pholix_ui::player::PlayerNoPictureLabels {
            title: pholix_ui::t!("player.no_picture_title"),
            body: pholix_ui::t!("player.no_picture_body"),
            buffering: pholix_ui::t!("player.buffering"),
        };
        let props = pholix_ui::player::PlayerNoPicture {
            buffering,
            labels: &labels,
        };
        surface.child(pholix_ui::player::no_picture(&props, &theme))
    };
    // 展开「更多设置」时降低舞台下限，把高度让给控制坞。
    let stage_min_h = if pip_window {
        0.0
    } else if state.player_more && !state.player_from_live {
        120.0
    } else if compact && window_h < 480.0 {
        // 横屏手机：紧凑底栏两行约占 140pt，舞台下限让出高度避免页面溢出。
        200.0
    } else {
        220.0
    };
    let mut stage = el()
        .key("player-stage")
        .w_full()
        .grow(1.0)
        .min_h(stage_min_h)
        .fill(Color::BLACK)
        // 全屏隐藏控制栏后，鼠标在画面上移动即可重新唤醒；非全屏常显无需处理。
        .on_pointer_move_local(|state: &mut AppState, _event, tx: &mut Tx| {
            if state.screen == Screen::Player && state.player_fullscreen && !state.player_locked {
                let was_hidden = !state.player_controls_visible;
                state.note_player_interaction();
                if was_hidden {
                    tx.request_poll();
                }
            }
        });
    if rotation > 0 {
        stage = stage.clip_rounded(0.0);
    }
    stage = stage.child(surface);
    if pip_window {
        // 系统浮窗里只留画面：顶栏、控制坞、字幕、弹幕、HUD 与浮层都不叠加。
        return col()
            .key("player")
            .w_full()
            .h_full()
            .fill(Color::BLACK)
            .child(stage);
    }
    // 支持系统亮度的平台直接改窗口/屏幕亮度；其余平台盖一层黑色遮罩压暗画面。
    if !pholix_platform::system::brightness_supported() {
        let dim = ((1.0 - state.player_brightness.clamp(0.0, 1.0)) * 0.85).max(0.0);
        if dim > 0.0 {
            stage = stage.child(
                el().key("player-brightness-dim")
                    .absolute(0.0, 0.0)
                    .w_full()
                    .h_full()
                    .fill(Color::BLACK.alpha(dim)),
            );
        }
    }
    let subtitle_props = pholix_ui::player::PlayerSubtitle {
        text: &subtitle,
        size: state.settings.subtitle_size(),
        family: state.subtitle_font_family.as_deref(),
        color: state.settings.subtitle_color(),
        background: state.settings.subtitle_background(),
        edge: state.settings.subtitle_edge(),
        bottom: f32::from(state.settings.subtitle_bottom()),
    };
    stage = stage
        .child(pholix_ui::player::subtitle(&subtitle_props))
        .child(player_danmaku_layer(state, clip, stage_height));
    // 错误层已经给了结论，缓冲 spinner 不再叠在它后面。
    if buffering && picture && state.error.is_none() {
        let props = pholix_ui::player::PlayerBuffering {
            label: pholix_ui::t!("player.buffering"),
        };
        stage = stage.child(pholix_ui::player::buffering(&props, &theme));
    }
    // 暂停时的中央大播放键：和主流播放器一样，点画面中央即可继续。
    let paused_overlay = shows_center_play(state, clip, buffering);
    if paused_overlay {
        let props = pholix_ui::player::PlayerCenterPlay {
            label: pholix_ui::t!("player.play"),
        };
        stage = stage.child(pholix_ui::player::center_play::<AppState>(&props));
    }
    if let Some(hud) = player_gesture_hud(state, clip) {
        stage = stage.child(hud);
    }
    let muted = state.player_muted();
    // 「更多设置」的控件只在抽屉打开时构建：播放页每帧重建视图，
    // 收起时提前拼这些按钮/滑杆纯属逐帧浪费。
    let mut more_groups = if state.player_more && !state.player_from_live {
        let mut advanced_controls = row()
            .key("player-advanced-controls")
            .flex_wrap()
            .w_full()
            .gap(8.0);
        let mut picture_controls = row()
            .key("player-picture-controls")
            .flex_wrap()
            .w_full()
            .gap(8.0);
        if !state.player_from_live {
            advanced_controls = advanced_controls.child(player_chip(
                &state
                    .subtitle_track_label()
                    .unwrap_or_else(|| pholix_ui::t!("player.subtitle_tracks").to_owned()),
                "player-subtitle-track",
                &theme,
                pholix_ui::Tap::PlayerSubtitleTrack,
            ));
            if let Some(label) = state.danmaku_track_label() {
                advanced_controls = advanced_controls.child(player_chip(
                    &label,
                    "player-danmaku-track",
                    &theme,
                    pholix_ui::Tap::PlayerDanmakuTrack,
                ));
            }
            advanced_controls = advanced_controls.child(player_chip(
                pholix_ui::t!("danmaku_search.title"),
                "player-danmaku-search",
                &theme,
                pholix_ui::Tap::PlayerDanmakuSearch,
            ));
            advanced_controls = advanced_controls.child(player_chip(
                pholix_ui::t!("player.danmaku_style"),
                "player-danmaku-style",
                &theme,
                pholix_ui::Tap::PlayerDanmakuStyle,
            ));
            for (mode, label) in [
                (0, pholix_ui::t!("player.scale_fit_short")),
                (1, pholix_ui::t!("player.scale_fill_short")),
                (2, pholix_ui::t!("player.scale_zoom_short")),
            ] {
                picture_controls = picture_controls.child(
                    pholix_ui::tap_button_selected(
                        label,
                        state.scale_mode() == mode,
                        format!("player-scale-{mode}"),
                        &theme,
                        pholix_ui::Tap::PlayerScaleMode(mode),
                    )
                    .h(44.0),
                );
            }
            picture_controls = picture_controls.child(info_chip(
                &decode_label(clip),
                "player-decode-info",
                &theme,
            ));
            if let Some(label) = state.audio_track_label() {
                picture_controls = picture_controls.child(player_chip(
                    &label,
                    "player-audio-track",
                    &theme,
                    pholix_ui::Tap::PlayerAudioTrack,
                ));
            }
            picture_controls = picture_controls.child(player_chip(
                pholix_ui::t!("player.share"),
                "player-share",
                &theme,
                pholix_ui::Tap::PlayerShare,
            ));
            if compact {
                picture_controls = picture_controls.child(player_chip(
                    if muted {
                        pholix_ui::t!("player.unmute")
                    } else {
                        pholix_ui::t!("player.mute")
                    },
                    "player-mute",
                    &theme,
                    pholix_ui::Tap::PlayerMute,
                ));
                picture_controls = picture_controls.child(player_chip(
                    pholix_ui::t!("player.info"),
                    "player-info-chip",
                    &theme,
                    pholix_ui::Tap::PlayerInfo,
                ));
            }
            picture_controls = picture_controls.child(
                row()
                    .key("player-volume-row")
                    .items_center()
                    .gap(12.0)
                    .h(44.0)
                    .child(
                        text(pholix_ui::t!("player.volume_label"))
                            .key("player-volume-label")
                            .font(pholix_ui::tv::label_style())
                            .color(Color::WHITE.alpha(0.72)),
                    )
                    .child(player_volume_control(muted, state.output_volume(), 200.0)),
            );
            picture_controls = picture_controls.child(player_chip(
                pholix_ui::t!("player.voice_subtitle"),
                "player-voice-subtitle",
                &theme,
                pholix_ui::Tap::PlayerVoiceSubtitle,
            ));
        }
        let subtitle_controls = row()
            .key("player-subtitle-controls")
            .flex_wrap()
            .w_full()
            .gap(8.0)
            .child(player_chip(
                pholix_ui::t!("player.local_subtitle"),
                "player-local-subtitle",
                &theme,
                pholix_ui::Tap::PlayerLocalSubtitle,
            ))
            .child(player_chip(
                pholix_ui::t!("player.export_subtitle"),
                "player-subtitle-export",
                &theme,
                pholix_ui::Tap::PlayerSubtitleExport,
            ))
            .child(player_chip(
                pholix_ui::t!("player.translate_subtitle"),
                "player-subtitle-translate",
                &theme,
                pholix_ui::Tap::PlayerSubtitleTranslate,
            ))
            .child(player_chip(
                pholix_ui::t!("player.subtitle_earlier"),
                "player-subtitle-earlier",
                &theme,
                pholix_ui::Tap::PlayerSubtitleEarlier,
            ))
            .child(player_chip(
                pholix_ui::t!("player.subtitle_later"),
                "player-subtitle-later",
                &theme,
                pholix_ui::Tap::PlayerSubtitleLater,
            ))
            .child(player_chip(
                pholix_ui::t!("player.subtitle_style"),
                "player-subtitle-style",
                &theme,
                pholix_ui::Tap::PlayerSubtitleStyle,
            ))
            .child(player_chip(
                pholix_ui::t!("player.grade"),
                "player-grade",
                &theme,
                pholix_ui::Tap::GradeOpen,
            ));
        let skip_controls = row()
            .key("player-skip-controls")
            .flex_wrap()
            .w_full()
            .gap(8.0)
            .child(player_chip(
                &skip_label(
                    pholix_ui::t!("player.opening"),
                    pholix_ui::t!("player.opening_auto"),
                    pholix_ui::t!("player.skip_off"),
                    SkipSide::Opening.value(state),
                ),
                "player-opening",
                &theme,
                pholix_ui::Tap::PlayerOpening,
            ))
            .child(player_chip(
                pholix_ui::t!("player.opening_reset"),
                "player-opening-reset",
                &theme,
                pholix_ui::Tap::PlayerOpeningReset,
            ))
            .child(player_chip(
                &skip_label(
                    pholix_ui::t!("player.ending"),
                    pholix_ui::t!("player.ending_auto"),
                    pholix_ui::t!("player.skip_off"),
                    SkipSide::Ending.value(state),
                ),
                "player-ending",
                &theme,
                pholix_ui::Tap::PlayerEnding,
            ))
            .child(player_chip(
                pholix_ui::t!("player.ending_reset"),
                "player-ending-reset",
                &theme,
                pholix_ui::Tap::PlayerEndingReset,
            ))
            .child(player_chip(
                pholix_ui::t!("player.skip_custom"),
                "player-skip-custom",
                &theme,
                pholix_ui::Tap::PlayerSkipSheet,
            ))
            .child(
                pholix_ui::tap_button_selected(
                    pholix_ui::t!("player.skip_silence"),
                    state.settings.skip_silence(),
                    "player-skip-silence".to_owned(),
                    &theme,
                    pholix_ui::Tap::PlayerSkipSilence,
                )
                .h(44.0),
            )
            .child(player_chip(
                pholix_ui::t!("player.replay"),
                "player-replay",
                &theme,
                pholix_ui::Tap::PlayerReplay,
            ));
        let play_mode_controls = row()
            .key("player-mode-controls")
            .flex_wrap()
            .w_full()
            .items_center()
            .gap(8.0)
            .child(
                text(pholix_ui::t!("player.play_mode"))
                    .key("player-mode-label")
                    .font(pholix_ui::tv::badge_style())
                    .color(pal.ink_muted),
            )
            .child(
                pholix_ui::tap_button_selected(
                    pholix_ui::t!("player.mode_auto"),
                    state.play_mode == PlayMode::Auto,
                    "player-mode-auto".to_owned(),
                    &theme,
                    pholix_ui::Tap::PlayerPlayMode(0),
                )
                .h(44.0),
            )
            .child(
                pholix_ui::tap_button_selected(
                    pholix_ui::t!("player.mode_repeat"),
                    state.play_mode == PlayMode::RepeatOne,
                    "player-mode-repeat".to_owned(),
                    &theme,
                    pholix_ui::Tap::PlayerPlayMode(1),
                )
                .h(44.0),
            )
            .child(
                pholix_ui::tap_button_selected(
                    pholix_ui::t!("player.mode_stop"),
                    state.play_mode == PlayMode::Stop,
                    "player-mode-stop".to_owned(),
                    &theme,
                    pholix_ui::Tap::PlayerPlayMode(2),
                )
                .h(44.0),
            );
        let frame_controls = row()
            .key("player-frame-controls")
            .flex_wrap()
            .w_full()
            .gap(8.0)
            .child(player_chip(
                pholix_ui::t!("player.prev_frame"),
                "player-step-back",
                &theme,
                pholix_ui::Tap::PlayerStep(-1),
            ))
            .child(player_chip(
                pholix_ui::t!("player.next_frame"),
                "player-step-forward",
                &theme,
                pholix_ui::Tap::PlayerStep(1),
            ))
            .child(
                if clip.can_enter_picture_in_picture()
                    || clip.is_picture_in_picture()
                    || pholix_platform::pip::supported()
                {
                    player_chip(
                        if clip.is_picture_in_picture() {
                            pholix_ui::t!("player.exit_pip")
                        } else {
                            pholix_ui::t!("player.pip")
                        },
                        "player-pip",
                        &theme,
                        pholix_ui::Tap::PlayerPip,
                    )
                } else {
                    el()
                },
            );
        // 倍速：滑杆 0.1–5.0 连续调 + 常用档位直选 + 长按倍速档位。
        let rate = clip.rate();
        let mut speed_controls = row()
            .key("player-speed-controls")
            .flex_wrap()
            .w_full()
            .gap(8.0)
            .items_center()
            .child(
                text(rate_label(rate))
                    .key("player-rate-value")
                    .w(56.0)
                    .font(pholix_ui::tv::label_style())
                    .color(pal.ink),
            )
            .child(rate_slider(rate, &theme));
        for (rate, key) in [(5, "05"), (10, "10"), (15, "15"), (20, "20"), (30, "30")] {
            speed_controls = speed_controls.child(
                pholix_ui::tap_button_selected(
                    &rate_label(f32::from(rate) / 10.0),
                    (clip.rate() * 10.0 - f32::from(rate)).abs() < 0.05,
                    format!("player-rate-{key}"),
                    &theme,
                    pholix_ui::Tap::PlayerRate(rate),
                )
                .h(36.0),
            );
        }
        let mut hold_controls = row()
            .key("player-hold-controls")
            .flex_wrap()
            .w_full()
            .gap(8.0)
            .items_center()
            .child(
                text(pholix_ui::t!("player.hold_speed_setting"))
                    .key("player-hold-label")
                    .font(pholix_ui::tv::label_style())
                    .color(pal.ink),
            );
        for steps in 0..7u16 {
            let rate = pholix_feature_settings::HOLD_SPEED_MIN
                + f32::from(steps) * pholix_feature_settings::HOLD_SPEED_STEP;
            hold_controls = hold_controls.child(
                pholix_ui::tap_button_selected(
                    &rate_label(rate),
                    (state.hold_speed_rate() - rate).abs() < 0.01,
                    format!("player-hold-{}", (rate * 10.0) as u16),
                    &theme,
                    pholix_ui::Tap::PlayerHoldSpeed((rate * 10.0) as u16),
                )
                .h(36.0),
            );
        }
        // 定时关闭：关 / 15 / 30 / 60 分钟互斥，选中后显示倒计时。
        let mut timer_controls = row()
            .key("player-timer-controls")
            .flex_wrap()
            .w_full()
            .gap(8.0)
            .items_center()
            .child(
                text(pholix_ui::t!("player.sleep"))
                    .key("player-sleep-label")
                    .font(pholix_ui::tv::label_style())
                    .color(pal.ink),
            )
            .child(
                pholix_ui::tap_button_selected(
                    pholix_ui::t!("player.sleep_off"),
                    state.player_sleep_minutes.is_none(),
                    "player-sleep-off".to_owned(),
                    &theme,
                    pholix_ui::Tap::PlayerSleep(0),
                )
                .h(44.0),
            );
        for minutes in [15u16, 30, 60] {
            timer_controls = timer_controls.child(
                pholix_ui::tap_button_selected(
                    &pholix_ui::tf!("player.sleep_minutes", ("minutes", &minutes)),
                    state.player_sleep_minutes == Some(minutes),
                    format!("player-sleep-{minutes}"),
                    &theme,
                    pholix_ui::Tap::PlayerSleep(minutes),
                )
                .h(44.0),
            );
        }
        if let Some(remaining) = state.player_sleep_remaining {
            timer_controls = timer_controls.child(info_chip(
                &pholix_ui::tf!("player.sleep_remaining", ("time", &clock(remaining as f64))),
                "player-sleep-remaining",
                &theme,
            ));
        }
        Some(
            col()
                .key("player-more-groups")
                .w_full()
                .gap(16.0)
                .child(more_group(
                    "player-group-subtitle",
                    pholix_ui::t!("player.group_subtitle"),
                    vec![advanced_controls, subtitle_controls],
                    pal,
                ))
                .child(more_group(
                    "player-group-picture",
                    pholix_ui::t!("player.group_picture"),
                    vec![picture_controls],
                    pal,
                ))
                .child(more_group(
                    "player-group-playback",
                    pholix_ui::t!("player.group_playback"),
                    vec![
                        play_mode_controls,
                        skip_controls,
                        frame_controls,
                        speed_controls,
                        hold_controls,
                        timer_controls,
                    ],
                    pal,
                )),
        )
    } else {
        None
    };
    // 底部控制坞：进度 → 主播放键 → 快捷开关 → 选集/线路 → 更多；
    // 高级项只在「更多设置」里展开，首屏保持清晰。
    // 桌面（非手机底部导航、非电视遥控）展开「更多设置」时，用整屏上滑抽屉承载三组设置，
    // 600pt 高度也能一次看全，不再把第三组「播放与跳过」截在滚动面板里。
    let more_drawer = state.player_more
        && !state.player_from_live
        && !compact
        && !pholix_ui::responsive::uses_leanback_nav();
    // 底部控制条交给通用播放器组件：数据进、动作出，布局与三端规格统一在 pholix_ui::player。
    let prev_label = if state.player_from_live {
        pholix_ui::t!("player.prev_channel")
    } else {
        pholix_ui::t!("player.prev_episode")
    };
    let next_label = if state.player_from_live {
        pholix_ui::t!("player.next_channel")
    } else {
        pholix_ui::t!("player.next_episode")
    };
    let position = state.scrub_preview.unwrap_or_else(|| clip.time());
    let duration = clip.duration().filter(|duration| *duration > 0.0);
    let buffered = media::buffered_seconds(state, clip, duration);
    let scrub_hint = player_scrub_hint(state, duration);
    let rate = clip.rate();
    let rate_text = rate_label(rate);
    let scrub_text = scrub_line(position, duration, state.player_from_live);
    let labels = pholix_ui::player::PlayerLabels {
        play: pholix_ui::t!("player.play"),
        pause: pholix_ui::t!("player.pause"),
        resume: pholix_ui::t!("player.resume"),
        prev: prev_label,
        next: next_label,
        rewind: pholix_ui::t!("player.rewind"),
        forward: pholix_ui::t!("player.forward"),
        mute: pholix_ui::t!("player.mute"),
        unmute: pholix_ui::t!("player.unmute"),
        scrub: pholix_ui::t!("player.scrub_label"),
        volume: pholix_ui::t!("player.volume_label"),
        subtitle: pholix_ui::t!("player.subtitle_short"),
        danmaku: pholix_ui::t!("player.danmaku_short"),
        episodes: pholix_ui::t!("detail.picker_episode"),
        lines: pholix_ui::t!("player.lines"),
        more: pholix_ui::t!("player.more"),
        less: pholix_ui::t!("player.less"),
        fullscreen: pholix_ui::t!("player.fullscreen"),
        exit_fullscreen: pholix_ui::t!("player.exit_fullscreen"),
        rotate: pholix_ui::t!("player.rotate"),
    };
    let has_detail = state.detail.is_some() && state.player_returns_to_detail();
    let (has_prev, has_next) = if state.player_from_live {
        (true, true)
    } else if has_detail {
        (
            state
                .detail
                .as_ref()
                .is_some_and(|detail| detail.has_adjacent_episode(state.rev_play)),
            state
                .detail
                .as_ref()
                .is_some_and(|detail| detail.has_adjacent_episode(!state.rev_play)),
        )
    } else {
        (false, false)
    };
    let mark_labels = pholix_ui::player::PlayerSkipMarkLabels {
        opening: pholix_ui::t!("player.mark_opening"),
        ending: pholix_ui::t!("player.mark_ending"),
    };
    let marks = (state.player_controls_visible
        && !state.player_locked
        && !state.player_from_live
        && !state.player_more)
        .then_some(pholix_ui::player::PlayerSkipMarks {
            opening_active: SkipSide::Opening.value(state) > 0,
            ending_active: SkipSide::Ending.value(state) > 0,
            labels: &mark_labels,
        });
    // 内嵌章节起点（MP4/MKV 的章节轨）；没有章节的片源为空，轨道上不画刻度。
    let chapter_starts: Vec<f64> = clip.chapters().iter().map(|c| c.start).collect();
    let props = pholix_ui::player::PlayerChrome {
        position,
        duration,
        buffered,
        scrub_preview: state.scrub_preview,
        scrub_hint: scrub_hint.as_deref(),
        skip_marks: marks.as_ref(),
        chapters: &chapter_starts,
        scrub_line: &scrub_text,
        playing: clip.state() == rune::PlayerState::Playing,
        live: state.player_from_live,
        muted,
        volume: if muted { 0.0 } else { state.output_volume() },
        volume_open: state.player_volume_open
            && !compact
            && !state.player_more
            && state.player_controls_visible,
        rate,
        rate_label: &rate_text,
        subtitle_on: state.subtitle_on,
        danmaku_on: state.danmaku_on,
        has_episodes: has_detail,
        has_lines: has_detail,
        has_prev,
        has_next,
        fullscreen,
        more_open: state.player_more,
        compact,
        labels: &labels,
    };
    // 全屏：控制栏以半透明渐变层浮在舞台底部上层，不占舞台高度；
    // 非全屏：控制栏常驻在舞台下方，不自动隐藏。
    let controls_shown =
        state.player_controls_visible && state.error.is_none() && !state.player_locked;
    // 控制栏隐藏时不构建整个底栏：播放页每帧重建视图，控件隐藏是全屏播放时的常态。
    let mut dock = controls_shown.then(|| {
        let mut dock = pholix_ui::player::chrome::<AppState>(&props, &theme);
        dock = dock.on_hover_change(|state: &mut AppState, hovered: bool, tx: &mut Tx| {
            if state.player_dock_hover != hovered {
                state.player_dock_hover = hovered;
                if hovered {
                    state.note_player_interaction();
                }
                tx.request_poll();
            }
        });
        if state.player_more && !state.player_from_live && !more_drawer {
            if let Some(picker_controls) = player_picker_controls(state, &theme) {
                dock = dock.child(picker_controls);
            }
            // 手机/电视：高级项按组放进可滚动面板，内容多时在面板内滚动，不溢出视口。
            if let Some(groups) = more_groups.take() {
                let more_max_h = (window_h - stage_min_h - 250.0).max(120.0);
                dock = dock.child(
                    col()
                        .key("player-more-panel")
                        .w_full()
                        .gap(12.0)
                        .max_h(more_max_h)
                        .scroll(rune::ScrollSpec::default())
                        .child(groups),
                );
            }
            if pholix_ui::responsive::show_shortcuts() {
                dock = dock.child(
                    text(pholix_ui::t!("player.help"))
                        .key("player-help")
                        .w_full()
                        .wrap()
                        .font(pholix_ui::tv::label_style())
                        .color(Color::WHITE.alpha(0.56)),
                );
            }
        }
        dock
    });
    if fullscreen
        && controls_shown
        && let Some(floating) = dock.take()
    {
        stage = stage.child(
            col()
                .key("player-controls-overlay")
                .absolute(0.0, 0.0)
                .w_full()
                .h_full()
                .justify_end()
                .child(floating),
        );
    }
    // 错误层画在缓冲层之上：有错误时用户先看到错误与动作。
    if let Some(message) = state.error.as_deref() {
        stage = stage.child(
            el().key("player-error-layer")
                .absolute(0.0, 0.0)
                .w_full()
                .h_full()
                .center()
                .child(player_error_panel(state, message, &theme)),
        );
    }
    // 电视遥控菜单浮在最上层：出错时也能用方向键重试/换源/返回。
    if let Some(cursor) = state.player_remote_menu {
        stage = stage.child(player_remote_menu_layer(
            state,
            cursor,
            &theme,
            stage_height,
        ));
    }
    // 顶栏（返回/标题/动作）与锁定条共用通用组件：锁定时只画右上角解锁按钮。
    if state.player_locked || state.player_controls_visible {
        let labels = pholix_ui::player::PlayerTopBarLabels {
            back: pholix_ui::t!("app.back"),
            cast: pholix_ui::t!("cast.title"),
            info: pholix_ui::t!("player.info"),
            favorite_on: pholix_ui::t!("detail.favorite_on"),
            favorite_off: pholix_ui::t!("detail.favorite_off"),
            rotate: pholix_ui::t!("player.rotate"),
            lock: pholix_ui::t!("player.lock"),
            unlock: pholix_ui::t!("player.unlock"),
        };
        let top = pholix_ui::player::PlayerTopBar {
            title: &stage_title,
            meta: &stage_meta,
            compact,
            live: state.player_from_live,
            favorite: (!state.player_from_live && !state.history_key.is_empty())
                .then_some(state.player_favorite),
            locked: state.player_locked,
            leading_inset: chrome.leading,
            trailing_inset: chrome.trailing,
            labels: &labels,
        };
        stage = stage.child(pholix_ui::player::topbar::<AppState>(&top, &theme));
    }
    let mut page = col()
        .key("player")
        .w_full()
        .h_full()
        .fill(Color::BLACK)
        .child(stage);
    if !fullscreen
        && controls_shown
        && let Some(dock) = dock.take()
    {
        page = page.child(row().w_full().justify_center().child(dock));
    }
    if more_drawer && let Some(groups) = more_groups.take() {
        page = page.child(player_more_drawer(state, &theme, &title, groups));
    }
    if state.player_info {
        page = page.child(player_info_sheet(state, clip, &theme));
    }
    if state.player_subtitle_style {
        page = page.child(player_subtitle_style_sheet(state, &theme));
    }
    if state.player_grade_sheet {
        page = page.child(player_grade_sheet(state, &theme));
    }
    if state.player_danmaku_style {
        page = page.child(player_danmaku_style_sheet(state, &theme));
    }
    if state.player_skip_sheet {
        page = page.child(player_skip_sheet(state, &theme));
    }
    page
}

/// 字幕样式浮层：字号、位置、颜色、背景与当前字体。
/// 画质浮层各档文案：`t!` 只接受字面量 key，这里按 key 显式分发。
fn grade_label(key: &str) -> &'static str {
    match key {
        "player.grade_exposure" => pholix_ui::t!("player.grade_exposure"),
        "player.grade_contrast" => pholix_ui::t!("player.grade_contrast"),
        "player.grade_saturation" => pholix_ui::t!("player.grade_saturation"),
        "player.grade_temperature" => pholix_ui::t!("player.grade_temperature"),
        "player.grade_dark" => pholix_ui::t!("player.grade_dark"),
        "player.grade_std" => pholix_ui::t!("player.grade_std"),
        "player.grade_bright" => pholix_ui::t!("player.grade_bright"),
        "player.grade_soft" => pholix_ui::t!("player.grade_soft"),
        "player.grade_strong" => pholix_ui::t!("player.grade_strong"),
        "player.grade_mono" => pholix_ui::t!("player.grade_mono"),
        "player.grade_vivid" => pholix_ui::t!("player.grade_vivid"),
        "player.grade_cold" => pholix_ui::t!("player.grade_cold"),
        "player.grade_warm" => pholix_ui::t!("player.grade_warm"),
        _ => "",
    }
}

/// 画质浮层：曝光/对比度/饱和度/色温各三档，加一个「恢复默认」。
///
/// 用分档按钮而不是滑块：遥控器和 TV 方向键能直达，与字幕样式浮层保持同一种交互。
fn player_grade_sheet(state: &AppState, theme: &pholix_ui::Theme) -> El {
    let pal = theme.tv();
    let current = state.settings.grade();
    // `t!` 只接字面量 key，所以每档文案在表里直接给 key 列表，查表时逐个 match。
    let rows: [(&str, [&str; 3]); 4] = [
        (
            "player.grade_exposure",
            [
                "player.grade_dark",
                "player.grade_std",
                "player.grade_bright",
            ],
        ),
        (
            "player.grade_contrast",
            [
                "player.grade_soft",
                "player.grade_std",
                "player.grade_strong",
            ],
        ),
        (
            "player.grade_saturation",
            [
                "player.grade_mono",
                "player.grade_std",
                "player.grade_vivid",
            ],
        ),
        (
            "player.grade_temperature",
            ["player.grade_cold", "player.grade_std", "player.grade_warm"],
        ),
    ];
    let mut body = pholix_ui::sheet_body("grade-rows", 14.0);
    for (index, (title, levels)) in rows.iter().enumerate() {
        let mut options = row()
            .key(format!("grade-options-{index}"))
            .flex_wrap()
            .gap(8.0);
        for (level, key) in levels.iter().enumerate() {
            options = options.child(
                pholix_ui::tap_button_selected(
                    grade_label(key),
                    current[index] == level as u8,
                    format!("grade-{index}-{level}"),
                    theme,
                    pholix_ui::Tap::Grade(index, level as u8),
                )
                .h(44.0),
            );
        }
        body = body.child(pholix_ui::sheet_option_row(
            &format!("grade-row-{index}"),
            grade_label(title),
            options,
            pal,
        ));
    }
    body = body.child(
        col()
            .key("grade-notes")
            .gap(6.0)
            .child(
                text(pholix_ui::t!("player.grade_std_note"))
                    .key("grade-std-note")
                    .font(pholix_ui::tv::badge_style())
                    .color(pal.ink_muted),
            )
            // Windows 上启用画质链会退出 DirectComposition 视频层，用户该知道这个代价。
            .child(
                text(pholix_ui::t!("player.grade_windows_note"))
                    .key("grade-windows-note")
                    .font(pholix_ui::tv::badge_style())
                    .color(pal.ink_muted),
            ),
    );
    let header = pholix_ui::sheet_header(
        "grade-header",
        "grade-title",
        pholix_ui::t!("player.grade"),
        pholix_ui::sheet_close(
            pholix_ui::t!("player.info_close"),
            "grade-close",
            theme,
            pholix_ui::Tap::GradeOpen,
        ),
        Some(
            pholix_ui::tap_button(
                pholix_ui::t!("player.grade_reset"),
                "grade-reset".to_owned(),
                theme,
                pholix_ui::Tap::GradeReset,
            )
            .h(44.0),
        ),
        pal,
    );
    pholix_ui::sheet("player-grade-sheet", header, body, theme)
}

fn player_subtitle_style_sheet(state: &AppState, theme: &pholix_ui::Theme) -> El {
    let pal = theme.tv();
    let mut body = pholix_ui::sheet_body("subtitle-style-rows", 14.0);
    let mut sizes = row()
        .key("subtitle-style-size-options")
        .flex_wrap()
        .gap(8.0);
    for size in [80u8, 100, 125, 150, 175] {
        sizes = sizes.child(
            pholix_ui::tap_button_selected(
                &format!("{size}%"),
                state.settings.subtitle_size() == size,
                format!("subtitle-size-{size}"),
                theme,
                pholix_ui::Tap::SubtitleStyleSize(size),
            )
            .h(44.0),
        );
    }
    let mut bottoms = row()
        .key("subtitle-style-bottom-options")
        .flex_wrap()
        .gap(8.0);
    for (bottom, label) in [
        (20u8, pholix_ui::t!("settings.position_low")),
        (32, pholix_ui::t!("settings.position_lower")),
        (44, pholix_ui::t!("settings.default")),
        (60, pholix_ui::t!("settings.position_higher")),
        (76, pholix_ui::t!("settings.position_high")),
    ] {
        bottoms = bottoms.child(
            pholix_ui::tap_button_selected(
                label,
                state.settings.subtitle_bottom() == bottom,
                format!("subtitle-bottom-{bottom}"),
                theme,
                pholix_ui::Tap::SubtitleStyleBottom(bottom),
            )
            .h(44.0),
        );
    }
    let mut colors = row()
        .key("subtitle-style-color-options")
        .flex_wrap()
        .gap(8.0);
    for (index, label) in [
        (0u8, pholix_ui::t!("settings.color_white")),
        (1, pholix_ui::t!("settings.color_yellow")),
        (2, pholix_ui::t!("settings.color_green")),
        (3, pholix_ui::t!("settings.color_blue")),
    ] {
        colors = colors.child(
            pholix_ui::tap_button_selected(
                label,
                state.settings.subtitle_color() == index,
                format!("subtitle-color-{index}"),
                theme,
                pholix_ui::Tap::SubtitleStyleColor(index),
            )
            .h(44.0),
        );
    }
    let backgrounds = row()
        .key("subtitle-style-background-options")
        .flex_wrap()
        .gap(8.0)
        .child(
            pholix_ui::tap_button_selected(
                pholix_ui::t!("player.subtitle_background_off"),
                !state.settings.subtitle_background(),
                "subtitle-bg-0".to_owned(),
                theme,
                pholix_ui::Tap::SubtitleStyleBackground(false),
            )
            .h(44.0),
        )
        .child(
            pholix_ui::tap_button_selected(
                pholix_ui::t!("player.subtitle_background_on"),
                state.settings.subtitle_background(),
                "subtitle-bg-1".to_owned(),
                theme,
                pholix_ui::Tap::SubtitleStyleBackground(true),
            )
            .h(44.0),
        );
    let mut edges = row()
        .key("subtitle-style-edge-options")
        .flex_wrap()
        .gap(8.0);
    for (index, label) in [
        (0u8, pholix_ui::t!("settings.edge_none")),
        (1, pholix_ui::t!("settings.edge_outline")),
        (2, pholix_ui::t!("settings.edge_shadow")),
        (3, pholix_ui::t!("settings.edge_outline_shadow")),
    ] {
        edges = edges.child(
            pholix_ui::tap_button_selected(
                label,
                state.settings.subtitle_edge() == index,
                format!("subtitle-edge-{index}"),
                theme,
                pholix_ui::Tap::SubtitleStyleEdge(index),
            )
            .h(44.0),
        );
    }
    let font = state
        .subtitle_font_family
        .clone()
        .unwrap_or_else(|| pholix_ui::t!("player.subtitle_style_font_default").to_owned());
    for (key, label, options) in [
        (
            "subtitle-style-size",
            pholix_ui::t!("player.subtitle_style_size"),
            sizes,
        ),
        (
            "subtitle-style-bottom",
            pholix_ui::t!("player.subtitle_style_position"),
            bottoms,
        ),
        (
            "subtitle-style-color",
            pholix_ui::t!("player.subtitle_style_color"),
            colors,
        ),
        (
            "subtitle-style-background",
            pholix_ui::t!("player.subtitle_style_background"),
            backgrounds,
        ),
        (
            "subtitle-style-edge",
            pholix_ui::t!("player.subtitle_style_edge"),
            edges,
        ),
    ] {
        body = body.child(pholix_ui::sheet_option_row(key, label, options, pal));
    }
    body = body.child(
        col()
            .key("subtitle-style-font")
            .w_full()
            .gap(8.0)
            .child(
                row()
                    .w_full()
                    .items_center()
                    .gap(12.0)
                    .child(
                        text(pholix_ui::t!("player.subtitle_style_font"))
                            .w(96.0)
                            .font(pholix_ui::tv::badge_style())
                            .color(pal.ink_muted),
                    )
                    .child(
                        text(font)
                            .grow(1.0)
                            .min_w(0.0)
                            .max_lines(1)
                            .font(pholix_ui::tv::label_style())
                            .color(pal.ink),
                    ),
            )
            .child(
                row()
                    .w_full()
                    .pl(108.0)
                    .gap(8.0)
                    .child(
                        pholix_ui::tap_button(
                            pholix_ui::t!("player.subtitle_style_font_pick"),
                            "subtitle-style-font-pick".to_owned(),
                            theme,
                            pholix_ui::Tap::SubtitleStyleFontPick,
                        )
                        .h(44.0),
                    )
                    .child(
                        pholix_ui::tap_button(
                            pholix_ui::t!("player.subtitle_style_font_reset"),
                            "subtitle-style-font-reset".to_owned(),
                            theme,
                            pholix_ui::Tap::SubtitleStyleFontReset,
                        )
                        .h(44.0),
                    ),
            ),
    );
    let header = pholix_ui::sheet_header(
        "subtitle-style-header",
        "subtitle-style-title",
        pholix_ui::t!("player.subtitle_style"),
        pholix_ui::sheet_close(
            pholix_ui::t!("player.info_close"),
            "subtitle-style-close",
            theme,
            pholix_ui::Tap::PlayerSubtitleStyle,
        ),
        Some(
            pholix_ui::tap_button(
                pholix_ui::t!("player.subtitle_style_reset"),
                "subtitle-style-reset".to_owned(),
                theme,
                pholix_ui::Tap::SubtitleStyleReset,
            )
            .h(44.0),
        ),
        pal,
    );
    pholix_ui::sheet("player-subtitle-style-sheet", header, body, theme)
}

/// 弹幕样式浮层：字号、不透明度、屏显时长、显示范围、边线与加粗。
fn player_danmaku_style_sheet(state: &AppState, theme: &pholix_ui::Theme) -> El {
    let pal = theme.tv();
    let mut body = pholix_ui::sheet_body("danmaku-style-rows", 14.0);
    let mut scales = row()
        .key("danmaku-style-scale-options")
        .flex_wrap()
        .gap(8.0);
    for scale in [80u8, 100, 125, 150] {
        scales = scales.child(
            pholix_ui::tap_button_selected(
                &format!("{scale}%"),
                state.settings.danmaku_scale() == scale,
                format!("danmaku-style-scale-{scale}"),
                theme,
                pholix_ui::Tap::DanmakuStyleScale(scale),
            )
            .h(44.0),
        );
    }
    let mut alphas = row()
        .key("danmaku-style-alpha-options")
        .flex_wrap()
        .gap(8.0);
    for alpha in [40u8, 60, 80, 100] {
        alphas = alphas.child(
            pholix_ui::tap_button_selected(
                &format!("{alpha}%"),
                state.settings.danmaku_alpha() == alpha,
                format!("danmaku-style-alpha-{alpha}"),
                theme,
                pholix_ui::Tap::DanmakuStyleAlpha(alpha),
            )
            .h(44.0),
        );
    }
    let mut seconds = row()
        .key("danmaku-style-seconds-options")
        .flex_wrap()
        .gap(8.0);
    for value in [4u8, 6, 8, 10, 12] {
        seconds = seconds.child(
            pholix_ui::tap_button_selected(
                &pholix_ui::tf!("settings.seconds", ("seconds", &value)),
                state.settings.danmaku_seconds() == value,
                format!("danmaku-style-seconds-{value}"),
                theme,
                pholix_ui::Tap::DanmakuStyleSeconds(value),
            )
            .h(44.0),
        );
    }
    let mut shows = row().key("danmaku-style-show-options").flex_wrap().gap(8.0);
    for (which, label, on) in [
        (
            0u8,
            pholix_ui::t!("settings.danmaku_scroll"),
            state.settings.danmaku_show_scroll(),
        ),
        (
            1,
            pholix_ui::t!("settings.danmaku_top"),
            state.settings.danmaku_show_top(),
        ),
        (
            2,
            pholix_ui::t!("settings.danmaku_bottom"),
            state.settings.danmaku_show_bottom(),
        ),
    ] {
        shows = shows.child(
            pholix_ui::tap_button_selected(
                label,
                on,
                format!("danmaku-style-show-{which}"),
                theme,
                pholix_ui::Tap::DanmakuStyleShow(which, !on),
            )
            .h(44.0),
        );
    }
    let mut edges = row().key("danmaku-style-edge-options").flex_wrap().gap(8.0);
    for (index, label) in [
        (0u8, pholix_ui::t!("settings.edge_none")),
        (1, pholix_ui::t!("settings.edge_outline")),
        (2, pholix_ui::t!("settings.edge_shadow")),
        (3, pholix_ui::t!("settings.edge_outline_shadow")),
    ] {
        edges = edges.child(
            pholix_ui::tap_button_selected(
                label,
                state.settings.danmaku_edge() == index,
                format!("danmaku-style-edge-{index}"),
                theme,
                pholix_ui::Tap::DanmakuStyleEdge(index),
            )
            .h(44.0),
        );
    }
    let mut bolds = row().key("danmaku-style-bold-options").flex_wrap().gap(8.0);
    for (on, label) in [
        (false, pholix_ui::t!("settings.off")),
        (true, pholix_ui::t!("settings.on")),
    ] {
        bolds = bolds.child(
            pholix_ui::tap_button_selected(
                label,
                state.settings.danmaku_bold() == on,
                format!("danmaku-style-bold-{}", u8::from(on)),
                theme,
                pholix_ui::Tap::DanmakuStyleBold(on),
            )
            .h(44.0),
        );
    }
    for (key, label, options) in [
        (
            "danmaku-style-scale",
            pholix_ui::t!("settings.danmaku_size"),
            scales,
        ),
        (
            "danmaku-style-alpha",
            pholix_ui::t!("player.danmaku_style_alpha"),
            alphas,
        ),
        (
            "danmaku-style-seconds",
            pholix_ui::t!("player.danmaku_style_seconds"),
            seconds,
        ),
        (
            "danmaku-style-show",
            pholix_ui::t!("player.danmaku_style_show"),
            shows,
        ),
        (
            "danmaku-style-edge",
            pholix_ui::t!("player.danmaku_style_edge"),
            edges,
        ),
        (
            "danmaku-style-bold",
            pholix_ui::t!("player.danmaku_style_bold"),
            bolds,
        ),
    ] {
        body = body.child(pholix_ui::sheet_option_row(key, label, options, pal));
    }
    let header = pholix_ui::sheet_header(
        "danmaku-style-header",
        "danmaku-style-title",
        pholix_ui::t!("player.danmaku_style"),
        pholix_ui::sheet_close(
            pholix_ui::t!("player.info_close"),
            "danmaku-style-close",
            theme,
            pholix_ui::Tap::PlayerDanmakuStyle,
        ),
        Some(
            pholix_ui::tap_button(
                pholix_ui::t!("player.danmaku_style_reset"),
                "danmaku-style-reset".to_owned(),
                theme,
                pholix_ui::Tap::DanmakuStyleReset,
            )
            .h(44.0),
        ),
        pal,
    );
    pholix_ui::sheet("player-danmaku-style-sheet", header, body, theme)
}

/// 「画面与声音」里的解码信息：Rune 自动优先硬解，这里只报分辨率与策略。
fn decode_label(clip: &Player) -> String {
    let size = clip.natural_size().map_or_else(
        || "—".to_owned(),
        |(width, height)| format!("{width} × {height}"),
    );
    format!("{size} · {}", pholix_ui::t!("player.decode_auto"))
}

/// 播放信息浮层：片名、来源、分辨率、音轨、比例、倍速与播放地址。
fn player_info_sheet(state: &AppState, clip: &Player, theme: &pholix_ui::Theme) -> El {
    let title = if state.player_artist.is_empty() {
        state.player_title.clone()
    } else {
        format!("{} · {}", state.player_title, state.player_artist)
    };
    let sound = match clip.has_sound() {
        Some(true) => pholix_ui::t!("player.audio_yes"),
        Some(false) => pholix_ui::t!("player.audio_no"),
        None => "—",
    }
    .to_owned();
    let work = state
        .detail
        .as_ref()
        .map(|detail| {
            let vod = detail.vod();
            [vod.vod_year.as_str(), vod.type_name.as_str()]
                .iter()
                .filter(|part| !part.is_empty())
                .copied()
                .collect::<Vec<_>>()
                .join(" · ")
        })
        .filter(|work| !work.is_empty());
    let mut rows: Vec<(&str, &str, String)> =
        vec![("title", pholix_ui::t!("player.info_title"), title)];
    if let Some(site) = state.current_site.as_ref() {
        rows.push(("site", pholix_ui::t!("player.info_site"), site.name.clone()));
    }
    if let Some(work) = work {
        rows.push(("work", pholix_ui::t!("player.info_work"), work));
    }
    rows.push((
        "resolution",
        pholix_ui::t!("player.info_resolution"),
        clip.natural_size().map_or_else(
            || "—".to_owned(),
            |(width, height)| format!("{width} × {height}"),
        ),
    ));
    rows.push(("audio", pholix_ui::t!("player.info_audio"), sound));
    rows.push((
        "scale",
        pholix_ui::t!("player.info_scale"),
        scale_label(state.scale_mode()).to_owned(),
    ));
    rows.push((
        "rate",
        pholix_ui::t!("player.info_rate"),
        rate_label(clip.rate()).to_owned(),
    ));
    if !state.episode_url.is_empty() {
        rows.push((
            "url",
            pholix_ui::t!("player.info_url"),
            state.episode_url.clone(),
        ));
    }
    let rows: Vec<pholix_ui::player::PlayerInfoRow<'_>> = rows
        .iter()
        .map(|(id, label, value)| pholix_ui::player::PlayerInfoRow {
            id,
            label,
            value: value.as_str(),
        })
        .collect();
    let close = pholix_ui::t!("player.info_close");
    let props = pholix_ui::player::PlayerInfoSheet {
        title: pholix_ui::t!("player.info"),
        close,
        rows: &rows,
    };
    pholix_ui::player::info_sheet::<AppState>(&props, theme)
}

/// 片头/片尾时长控件的 key 前缀与 Tap 映射。
impl SkipSide {
    fn prefix(self) -> &'static str {
        match self {
            Self::Opening => "player-opening",
            Self::Ending => "player-ending",
        }
    }

    fn auto_tap(self) -> pholix_ui::Tap {
        match self {
            Self::Opening => pholix_ui::Tap::PlayerOpeningReset,
            Self::Ending => pholix_ui::Tap::PlayerEndingReset,
        }
    }

    fn off_tap(self) -> pholix_ui::Tap {
        match self {
            Self::Opening => pholix_ui::Tap::PlayerOpeningDuration(0),
            Self::Ending => pholix_ui::Tap::PlayerEndingDuration(0),
        }
    }

    fn duration_tap(self, seconds: u16) -> pholix_ui::Tap {
        match self {
            Self::Opening => pholix_ui::Tap::PlayerOpeningDuration(seconds),
            Self::Ending => pholix_ui::Tap::PlayerEndingDuration(seconds),
        }
    }

    fn apply_tap(self) -> pholix_ui::Tap {
        match self {
            Self::Opening => pholix_ui::Tap::PlayerOpeningApply,
            Self::Ending => pholix_ui::Tap::PlayerEndingApply,
        }
    }
}

/// 片头/片尾时长的展示值：自动、关闭或 mm:ss。
fn skip_value_text(value_ms: i64) -> String {
    if value_ms > 0 {
        clock(value_ms as f64 / 1000.0)
    } else if value_ms == 0 {
        pholix_ui::t!("player.skip_off").to_owned()
    } else {
        pholix_ui::t!("player.skip_auto").to_owned()
    }
}

/// 片头/片尾时长的一组控件：手填分秒、自动/关闭、常用档位与 5 秒步进。
fn skip_duration_row(
    state: &AppState,
    side: SkipSide,
    label: &str,
    limit_secs: u16,
    theme: &pholix_ui::Theme,
) -> El {
    let pal = theme.tv();
    let prefix = side.prefix();
    let value_ms = side.value(state);
    let input = text_input(side.input(state), pholix_ui::tv::caption_style().lh(24.0))
        .key(format!("{prefix}-input"))
        .single_line()
        .w_full()
        .label(label.to_owned())
        .color(pal.ink)
        .placeholder(
            pholix_ui::t!("player.skip_input_placeholder"),
            pal.ink_faint,
        )
        .on_edit_opt(move |state: &mut AppState| Some(side.input_mut(state)))
        .on_input_key(
            move |state: &mut AppState, event: &KeyEvent, _tx: &mut Tx| match event.key {
                Key::Enter => state.apply_skip_input(side),
                _ => false,
            },
        )
        .on_submit(move |state: &mut AppState, _tx: &mut Tx| {
            state.apply_skip_input(side);
        });
    let manual = row()
        .key(format!("{prefix}-manual"))
        .w_full()
        .items_center()
        .gap(8.0)
        .child(pholix_ui::field_box(input, theme).grow(1.0).min_w(0.0))
        .child(
            pholix_ui::tap_button(
                pholix_ui::t!("player.skip_apply"),
                format!("{prefix}-apply"),
                theme,
                side.apply_tap(),
            )
            .h(44.0),
        );
    let mut presets = row()
        .key(format!("{prefix}-presets"))
        .flex_wrap()
        .gap(8.0)
        .child(
            pholix_ui::tap_button_selected(
                pholix_ui::t!("player.skip_auto"),
                pholix_playback::skip::is_auto_skip(value_ms),
                format!("{prefix}-auto"),
                theme,
                side.auto_tap(),
            )
            .h(44.0),
        )
        .child(
            pholix_ui::tap_button_selected(
                pholix_ui::t!("player.skip_off"),
                value_ms == 0,
                format!("{prefix}-off"),
                theme,
                side.off_tap(),
            )
            .h(44.0),
        );
    for secs in [30u16, 60, 90, 120, 180, 300, 600] {
        if secs > limit_secs {
            continue;
        }
        presets = presets.child(
            pholix_ui::tap_button_selected(
                &pholix_ui::tf!("settings.seconds", ("seconds", &secs)),
                value_ms == i64::from(secs) * 1000,
                format!("{prefix}-preset-{secs}"),
                theme,
                side.duration_tap(secs),
            )
            .h(44.0),
        );
    }
    let current_secs = if value_ms > 0 {
        (value_ms / 1000).clamp(0, i64::from(limit_secs)) as u16
    } else {
        0
    };
    let stepper = row()
        .key(format!("{prefix}-stepper"))
        .items_center()
        .gap(8.0)
        .child(
            pholix_ui::tap_button(
                pholix_ui::t!("player.skip_minus"),
                format!("{prefix}-minus"),
                theme,
                side.duration_tap(current_secs.saturating_sub(5)),
            )
            .h(44.0),
        )
        .child(
            pholix_ui::tap_button(
                pholix_ui::t!("player.skip_plus"),
                format!("{prefix}-plus"),
                theme,
                side.duration_tap(current_secs.saturating_add(5).min(limit_secs)),
            )
            .h(44.0),
        );
    col()
        .key(format!(
            "player-skip-{}",
            prefix.trim_start_matches("player-")
        ))
        .w_full()
        .gap(8.0)
        .child(
            row()
                .w_full()
                .items_center()
                .gap(12.0)
                .child(
                    text(label.to_owned())
                        .key(format!("{prefix}-label"))
                        .w(96.0)
                        .font(pholix_ui::tv::badge_style())
                        .color(pal.ink_muted),
                )
                .child(
                    text(skip_value_text(value_ms))
                        .key(format!("{prefix}-value"))
                        .grow(1.0)
                        .align(Align::End)
                        .font(pholix_ui::tv::label_style())
                        .color(pal.ink),
                ),
        )
        .child(manual)
        .child(presets)
        .child(stepper)
}

/// 片头片尾时长浮层：手填分秒、自动/关闭、常用时长与 5 秒步进，写入历史。
fn player_skip_sheet(state: &AppState, theme: &pholix_ui::Theme) -> El {
    let pal = theme.tv();
    let duration_ms = state
        .media
        .as_ref()
        .and_then(|clip| clip.duration())
        .map_or(0, |seconds| (seconds * 1000.0) as i64);
    let limit_secs = if duration_ms > 0 {
        ((duration_ms - 1).min(pholix_playback::skip::op_ed_limit(duration_ms)) / 1000)
            .clamp(0, 600) as u16
    } else {
        180
    };
    let mut body = pholix_ui::sheet_body("player-skip-rows", 16.0)
        .child(skip_duration_row(
            state,
            SkipSide::Opening,
            pholix_ui::t!("player.opening_duration"),
            limit_secs,
            theme,
        ))
        .child(skip_duration_row(
            state,
            SkipSide::Ending,
            pholix_ui::t!("player.ending_duration"),
            limit_secs,
            theme,
        ));
    if let Some(error) = state.player_skip_error.as_ref() {
        body = body.child(
            text(error.clone())
                .key("player-skip-error")
                .w_full()
                .font(pholix_ui::tv::badge_style())
                .color(pal.danger),
        );
    }
    body = body.child(
        text(pholix_ui::tf!(
            "player.skip_limit_hint",
            ("seconds", &limit_secs)
        ))
        .key("player-skip-limit")
        .w_full()
        .font(pholix_ui::tv::badge_style())
        .color(pal.ink_muted),
    );
    let header = pholix_ui::sheet_header(
        "player-skip-header",
        "player-skip-title",
        pholix_ui::t!("player.skip_sheet_title"),
        pholix_ui::sheet_close(
            pholix_ui::t!("player.info_close"),
            "player-skip-close",
            theme,
            pholix_ui::Tap::PlayerSkipSheet,
        ),
        None,
        pal,
    );
    pholix_ui::sheet("player-skip-sheet", header, body, theme)
}

fn player_more_drawer(state: &AppState, theme: &pholix_ui::Theme, title: &str, groups: El) -> El {
    let pal = theme.tv();
    let header = pholix_ui::sheet_header(
        "player-more-header",
        "player-more-title",
        title,
        pholix_ui::sheet_close(
            pholix_ui::t!("player.less"),
            "player-more-close",
            theme,
            pholix_ui::Tap::PlayerMore,
        ),
        None,
        pal,
    );
    let mut content = col().w_full().grow(1.0).min_h(0.0).gap(16.0);
    if let Some(order_controls) = player_order_controls(state, theme) {
        content = content.child(order_controls);
    }
    content = content.child(pholix_ui::sheet_body("player-more-body", 0.0).child(groups));
    pholix_ui::sheet("player-more-drawer", header, content, theme)
}

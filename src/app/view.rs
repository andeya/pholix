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
            .gap(10.0)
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
        .gap(10.0)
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
            .gap(14.0)
            .pt(28.0)
            .child(pholix_ui::loading_indicator(theme))
            .child(
                text(pholix_ui::t!("live.loading"))
                    .key("live-loading")
                    .w_full()
                    .font(pholix_ui::tv::badge_style())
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
    let mut rows = col().key("sources-list").w_full().gap(10.0);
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

/// 全屏错误页：主操作重试（可重放时），否则返回首页；另保留设置入口。
fn error_page(theme: &pholix_ui::Theme, message: &str, can_retry: bool) -> El {
    let mut actions = Vec::new();
    if can_retry {
        actions.push(pholix_ui::tap_button_primary(
            pholix_ui::t!("app.retry"),
            "error-retry".to_owned(),
            theme,
            pholix_ui::Tap::ErrorRetry,
        ));
        actions.push(pholix_ui::tap_button(
            pholix_ui::t!("app.back_home"),
            "error-back".to_owned(),
            theme,
            pholix_ui::Tap::Back,
        ));
    } else {
        actions.push(pholix_ui::tap_button_primary(
            pholix_ui::t!("app.back_home"),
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
            .gap(14.0)
            .pt(28.0)
            .child(pholix_ui::loading_indicator(theme))
            .child(
                text(pholix_ui::t!("app.loading"))
                    .key("loading")
                    .w_full()
                    .wrap()
                    .font(pholix_ui::tv::body_style())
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
        Screen::Me
        | Screen::Sources
        | Screen::History
        | Screen::Favorites
        | Screen::Settings
        | Screen::AudioEffect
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
                | Screen::AudioEffect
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
        return error_page(&theme, error, state.retry_action.is_some());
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
        | Screen::AudioEffect
        | Screen::VoiceSubtitle
        | Screen::Keys
        | Screen::SubtitleServices
        | Screen::TranslationServices
        | Screen::TranslationServiceEdit
        | Screen::ChatGptAccount
        | Screen::License => settings_view(state, &theme),
        Screen::Cast | Screen::Web | Screen::Dialog => modal_view(state, &theme),
        _ => return special_view(state, dark, &theme, cx.is_full_screen()),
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
    let mut body = col().key("browse").w_full().gap(14.0);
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
                .gap(6.0)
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
                .gap(14.0)
                .pt(28.0)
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
/// 首页：推荐货架与分类标签融合；选中分类标签时内容区换成该分类的海报网格。
fn home_view(state: &AppState, theme: &pholix_ui::Theme) -> El {
    let category = (state.home.active_tab() > 0).then(|| {
        if state.pending.is_some() {
            return home_category_loading(theme);
        }
        state
            .list
            .as_ref()
            .map_or_else(|| home_category_loading(theme), |list| list.body(theme))
    });
    state.home.view(theme, state.home_menu, category)
}
/// 分类标签的加载占位：spinner + 一句可读状态。
fn home_category_loading(theme: &pholix_ui::Theme) -> El {
    let pal = theme.tv();
    col()
        .key("home-category-loading")
        .w_full()
        .items_center()
        .gap(14.0)
        .pt(28.0)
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
            |list| list.view(theme),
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
        Screen::AudioEffect => state.audio_effect.view(&state.settings, theme),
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
fn special_view(state: &AppState, dark: bool, theme: &pholix_ui::Theme, os_fullscreen: bool) -> El {
    match state.screen {
        Screen::Player => match &state.web_parse {
            Some(job) => parse_view(job, dark),
            None if (state.pending.is_some() || state.sniff_pending.is_some())
                && state.media.is_none() =>
            {
                loading(theme, pholix_ui::t!("player.title"))
            }
            None => player_view(state, dark, state.player_fullscreen || os_fullscreen),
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
pub(super) fn danmaku_x(age: f64, seconds: f64) -> f32 {
    let progress = (age / seconds.max(0.1)).clamp(0.0, 1.0) as f32;
    DANMAKU_TRAVEL.mul_add(-progress, DANMAKU_TRAVEL * 0.75)
}
/// 反向滚动弹幕的横坐标：与 `danmaku_x` 镜像，从左向右。
pub(super) fn danmaku_reverse_x(age: f64, seconds: f64) -> f32 {
    let progress = (age / seconds.max(0.1)).clamp(0.0, 1.0) as f32;
    DANMAKU_TRAVEL.mul_add(progress, -DANMAKU_TRAVEL * 0.75)
}
/// 估算弹幕宽度：ASCII 按半角，其余按全角；只用于选轨，不参与绘制。
pub(super) fn danmaku_text_width(entry: &pholix_danmaku::Entry) -> f32 {
    let size = entry.size.clamp(16.0, 32.0);
    entry
        .text
        .chars()
        .map(|ch| if ch.is_ascii() { 0.55 } else { 1.0 })
        .sum::<f32>()
        * size
}
/// 按出现顺序为每条滚动弹幕分配空轨道。
///
/// 一条弹幕只在「文字完全进入画面」前占用轨道；之后下一条可以紧跟其后进入，
/// 因此同一轨道可以连续承载多条。固定顶部/底部弹幕不占滚动轨道。
pub(super) fn danmaku_lane_plan(entries: &[pholix_danmaku::Entry], seconds: f64) -> Vec<usize> {
    let mut free = [0.0_f64; DANMAKU_LANES];
    let speed = f64::from(DANMAKU_TRAVEL) / seconds.max(0.1);
    let mut lanes = Vec::with_capacity(entries.len());
    for entry in entries {
        if !matches!(entry.mode, 1 | 6) || entry.text.trim().is_empty() {
            lanes.push(0);
            continue;
        }
        let occupation = f64::from(danmaku_text_width(entry) + DANMAKU_GAP) / speed;
        let lane = (0..DANMAKU_LANES)
            .filter(|lane| free[*lane] <= entry.time)
            .min_by(|a, b| free[*a].total_cmp(&free[*b]))
            .unwrap_or_else(|| {
                (0..DANMAKU_LANES)
                    .min_by(|a, b| free[*a].total_cmp(&free[*b]))
                    .unwrap_or(0)
            });
        free[lane] = entry.time + occupation;
        lanes.push(lane);
    }
    lanes
}
/// 弹幕字号：源字号乘设置百分比，源字号先夹到 16..=32；加粗时字重 800。
pub(super) fn danmaku_style(
    size: f32,
    scale: u8,
    family: Option<tok::Family>,
    bold: bool,
) -> TextStyle {
    let percent = f32::from(scale.clamp(50, 200)) / 100.0;
    let weight = if bold { 800.0 } else { 600.0 };
    let style = TextStyle::new(size.clamp(16.0, 32.0) * percent, weight);
    match family {
        Some(family) => style.family(family),
        None => style,
    }
}
/// 弹幕不透明度：20%..=100%，越界夹取。
pub(super) fn danmaku_opacity(alpha: u8) -> f32 {
    f32::from(alpha.clamp(20, 100)) / 100.0
}
/// 顶部固定弹幕第 `slot` 条的纵坐标；超过可用行数后叠在最后一行。
pub(super) fn danmaku_fixed_top(slot: usize) -> f32 {
    12.0 + slot.min(DANMAKU_LANES - 1) as f32 * 30.0
}
/// 底部固定弹幕第 `slot` 条的纵坐标，从字幕上方往上叠。
pub(super) fn danmaku_fixed_bottom(slot: usize, stage_height: f32) -> f32 {
    (stage_height - 36.0 - slot.min(DANMAKU_LANES - 1) as f32 * 30.0).max(12.0)
}
fn danmaku_layer(
    entries: &[pholix_danmaku::Entry],
    lanes: &[usize],
    now: f64,
    stage_height: f32,
    view: DanmakuView,
) -> El {
    let DanmakuView {
        scale,
        alpha,
        seconds,
        show_scroll,
        show_top,
        show_bottom,
        edge,
        bold,
        family,
    } = view;
    let mut layer = el()
        .key("player-danmaku-layer")
        .absolute(0.0, 0.0)
        .w_full()
        .h_full();
    let mut top_slot = 0;
    let mut bottom_slot = 0;
    let end = entries.partition_point(|entry| entry.time <= now);
    let start = entries[..end]
        .partition_point(|entry| entry.time < now - seconds)
        .max(end.saturating_sub(DANMAKU_MAX_ON_SCREEN));
    for (offset, entry) in entries[start..end].iter().enumerate() {
        let message = entry.text.trim();
        if message.is_empty() {
            continue;
        }
        let style = danmaku_style(entry.size, scale, family, bold);
        let stroke_width = (style.size * 0.12).clamp(1.0, 4.0);
        let color = Color::srgb_u8(
            ((entry.color >> 16) & 0xff) as u8,
            ((entry.color >> 8) & 0xff) as u8,
            (entry.color & 0xff) as u8,
        )
        .alpha(danmaku_opacity(alpha));
        let mut line = text(message.to_owned()).font(style).color(color);
        if edge == 1 || edge == 3 {
            line = line.text_stroke(stroke_width, Color::BLACK.alpha(0.9));
        }
        if edge == 2 || edge == 3 {
            line = line.text_shadow(1.0, 1.0, 2.0, Color::BLACK.alpha(0.85));
        }
        layer = match entry.mode {
            5 if show_top => {
                let y = danmaku_fixed_top(top_slot);
                top_slot += 1;
                layer.child(el().absolute(0.0, y).w_full().center().child(line))
            }
            5 => layer,
            4 if show_bottom => {
                let y = danmaku_fixed_bottom(bottom_slot, stage_height);
                bottom_slot += 1;
                layer.child(el().absolute(0.0, y).w_full().center().child(line))
            }
            4 => layer,
            1 | 6 if show_scroll => {
                let lane = lanes.get(start + offset).copied().unwrap_or_default();
                let top = 12.0 + lane.min(DANMAKU_LANES - 1) as f32 * 30.0;
                let age = now - entry.time;
                let left = if entry.mode == 6 {
                    danmaku_reverse_x(age, seconds)
                } else {
                    danmaku_x(age, seconds)
                };
                layer.child(line.absolute(left, top))
            }
            _ => layer,
        };
    }
    layer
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
            let (time, volume) = state
                .media
                .as_ref()
                .map_or((0.0, 1.0), |clip| (clip.time(), clip.volume()));
            state.drag_start_time = time;
            state.drag_start_volume = volume;
            state.drag_start_brightness = state.player_brightness;
        }
        Phase::Move => {
            if state.drag_axis.is_none() {
                if drag.dx.abs().max(drag.dy.abs()) < 8.0 {
                    return;
                }
                state.drag_axis = Some(if drag.dx.abs() >= drag.dy.abs() {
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
                }
                Some(DragAxis::Brightness) => {
                    state.player_brightness =
                        drag_brightness_target(state.drag_start_brightness, drag.dy, drag.h);
                }
                Some(DragAxis::Volume) => {
                    clip.set_volume(drag_volume_target(state.drag_start_volume, drag.dy, drag.h));
                }
                None => {}
            }
        }
        Phase::Up => {
            let target = state.seek_preview.take();
            let axis = state.drag_axis.take();
            if drag.cancelled() {
                if axis == Some(DragAxis::Volume)
                    && let Some(clip) = state.media.as_ref()
                {
                    clip.set_volume(state.drag_start_volume);
                }
                if axis == Some(DragAxis::Brightness) {
                    state.player_brightness = state.drag_start_brightness;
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
/// 手势反馈浮层：快进/快退秒数、亮度/音量百分比、长按倍速。
fn player_gesture_hud(state: &AppState, clip: &Player) -> Option<El> {
    if state.player_locked {
        return None;
    }
    if let Some(notice) = state.player_notice.as_ref()
        && state.drag_axis.is_none()
        && state.player_speed_hold.is_none()
    {
        return Some(
            el().key("player-hud-notice")
                .absolute(0.0, 0.0)
                .w_full()
                .h_full()
                .center()
                .child(
                    text(notice.text.clone())
                        .key("player-hud-notice-text")
                        .px(18.0)
                        .py(10.0)
                        .radius(pholix_ui::tv::RADIUS_SHEET)
                        .fill(Color::BLACK.alpha(0.72))
                        .border(1.0, Color::WHITE.alpha(0.16))
                        .font(pholix_ui::tv::section_style())
                        .color(Color::WHITE),
                ),
        );
    }
    let (key, title, level) = if state.player_speed_hold.is_some() {
        (
            "player-hud-speed",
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
                ("player-hud-seek", format!("{label} · {time}"), None)
            }
            DragAxis::Brightness => {
                let level = state.player_brightness.clamp(0.0, 1.0);
                let percent = (level * 100.0).round() as i32;
                (
                    "player-hud-brightness",
                    pholix_ui::tf!("player.brightness_percent", ("percent", &percent)),
                    Some(level),
                )
            }
            DragAxis::Volume => {
                let level = if clip.muted() {
                    0.0
                } else {
                    clip.volume().clamp(0.0, 1.0)
                };
                let percent = (level * 100.0).round() as i32;
                (
                    "player-hud-volume",
                    pholix_ui::tf!("player.volume_percent", ("percent", &percent)),
                    Some(level),
                )
            }
        }
    };
    let mut card = col()
        .key(key)
        .items_center()
        .gap(10.0)
        .px(20.0)
        .py(14.0)
        .radius(pholix_ui::tv::RADIUS_SHEET)
        .fill(Color::BLACK.alpha(0.72))
        .border(1.0, Color::WHITE.alpha(0.16))
        .child(
            text(title)
                .key(format!("{key}-text"))
                .font(pholix_ui::tv::section_style())
                .color(Color::WHITE),
        );
    if let Some(level) = level {
        card = card.child(level_bar(level));
    }
    Some(
        el().key("player-hud")
            .absolute(0.0, 0.0)
            .w_full()
            .h_full()
            .center()
            .child(card),
    )
}
/// 手势 HUD 的细进度条（亮度/音量 0..1）。
fn level_bar(level: f32) -> El {
    row()
        .key("player-hud-bar")
        .w(180.0)
        .h(4.0)
        .radius(2.0)
        .fill(Color::WHITE.alpha(0.24))
        .child(
            row()
                .key("player-hud-fill")
                .h_full()
                .w_frac(level.clamp(0.0, 1.0))
                .radius(2.0)
                .fill(Color::WHITE),
        )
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
/// 字幕字号百分比到 Rune 文本样式（缩放档位）。
///
/// `family` 为已注册的外部字体族名；`None` 用内置字体。
pub(super) fn subtitle_style(size: u8, family: Option<&str>) -> TextStyle {
    let mut style = pholix_ui::tv::caption_style();
    style.size *= f32::from(size.clamp(50, 200)) / 100.0;
    if let Some(family) = family {
        style = style.family(tok::Family::intern(family));
    }
    style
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
    (state.detail.is_some() && !state.player_from_live && state.player_back == Screen::Detail).then(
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
    (state.detail.is_some() && !state.player_from_live && state.player_back == Screen::Detail).then(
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
/// 舞台上的圆形图标按钮（顶部返回）：与底栏次控同规格 40pt 玻璃底。
fn stage_icon_button(
    label: &str,
    glyph: &str,
    key: &str,
    theme: &pholix_ui::Theme,
    tap: pholix_ui::Tap,
) -> El {
    stage_icon_button_el(
        label,
        text(glyph.to_owned())
            .font(rune::TextStyle::new(17.0, 700.0))
            .color(Color::WHITE),
        key,
        theme,
        tap,
    )
}
/// 与 [`stage_icon_button`] 同规格，但中心内容是自绘图形（如锁图标）。
fn stage_icon_button_el(
    label: &str,
    icon: El,
    key: &str,
    theme: &pholix_ui::Theme,
    tap: pholix_ui::Tap,
) -> El {
    el().key(key.to_owned())
        .w(40.0)
        .h(40.0)
        .radius(20.0)
        .fill(Color::BLACK.alpha(0.42))
        .hover(Color::WHITE.alpha(0.16))
        .border(1.0, Color::WHITE.alpha(0.18))
        .center()
        .role("button")
        .label(label.to_owned())
        .child(icon)
        .on_press(theme.press(tap))
}
/// 投屏图标：一台显示器（外框 + 底座），对应顶栏的 cast 按钮。
fn cast_icon() -> El {
    el().w(18.0)
        .h(18.0)
        .child(
            el().absolute(1.0, 3.0)
                .w(16.0)
                .h(11.0)
                .radius(2.0)
                .border(2.0, Color::WHITE),
        )
        .child(
            el().absolute(5.0, 15.0)
                .w(8.0)
                .h(2.0)
                .radius(1.0)
                .fill(Color::WHITE),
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
        .center_y()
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

/// 锁屏图标：锁体 + 锁梁；解锁时锁梁右移抬起。
fn lock_icon(locked: bool) -> El {
    let (shackle_x, shackle_y) = if locked { (5.0, 1.0) } else { (9.0, 0.0) };
    el().w(18.0)
        .h(18.0)
        .child(
            el().absolute(shackle_x, shackle_y)
                .w(8.0)
                .h(10.0)
                .radius(4.0)
                .border(2.0, Color::WHITE),
        )
        .child(
            el().absolute(2.0, 8.0)
                .w(14.0)
                .h(9.0)
                .radius(2.0)
                .fill(Color::WHITE),
        )
}
/// 音量滑块：只出现在「更多设置」抽屉里，静音时显示为空，拖动即解除静音。
/// 播放页同一时刻只有一条进度条——音量不常驻底栏，免得看起来像第二条进度条。
fn player_volume_control(clip: &Player, width: f32) -> El {
    let volume = if clip.muted() {
        0.0
    } else {
        clip.volume().clamp(0.0, 1.0)
    };
    el().key("player-volume")
        .w(width)
        .h(28.0)
        .center_y()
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
    danmaku_layer(
        &state.danmaku,
        &state.danmaku_lanes,
        clip.time(),
        stage_height,
        DanmakuView {
            scale: state.settings.danmaku_scale(),
            alpha: state.settings.danmaku_alpha(),
            seconds: f64::from(state.settings.danmaku_seconds()),
            show_scroll: state.settings.danmaku_show_scroll(),
            show_top: state.settings.danmaku_show_top(),
            show_bottom: state.settings.danmaku_show_bottom(),
            edge: state.settings.danmaku_edge(),
            bold: state.settings.danmaku_bold(),
            family: state
                .danmaku_font_family
                .as_deref()
                .map(tok::Family::intern),
        },
    )
}
/// 音量滑块拖动：横向位置即音量（0..1），松手落盘。
fn player_volume_drag(state: &mut AppState, drag: &mut Drag, _tx: &mut Tx) {
    if drag.w <= 0.0 {
        return;
    }
    let volume = (drag.x / drag.w).clamp(0.0, 1.0);
    state.set_player_volume(volume);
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
        .child(pholix_ui::tap_row(
            &language,
            state.voice.cursor() == VOICE_LANGUAGE_ROW,
            "voice-language".to_owned(),
            theme,
            pholix_ui::Tap::VoiceLanguage,
        ));
    let mut layout = col().key("voice-layout").gap(12.0).child(body).child(
        el().key("voice-status-box")
            .w_full()
            .max_w(520.0)
            .px(14.0)
            .py(10.0)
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
/// 播放按钮的层级：主播放键实心高对比，其余玻璃态叠在画面上。
#[derive(Clone, Copy, PartialEq, Eq)]
enum StageTone {
    Glass,
    Primary,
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

/// 播放页内的按钮：玻璃态（返回/上下集）或主操作实心态（播放/暂停）。
fn stage_button(
    label: &str,
    key: &str,
    theme: &pholix_ui::Theme,
    tap: pholix_ui::Tap,
    tone: StageTone,
) -> El {
    let pal = theme.tv();
    let (fill, border, text_color, height, radius, font) = match tone {
        StageTone::Glass => (
            Color::BLACK.alpha(0.58),
            Color::WHITE.alpha(0.36),
            Color::WHITE,
            44.0,
            22.0,
            rune::TextStyle::new(14.0, 600.0),
        ),
        StageTone::Primary => (
            pal.primary,
            pal.primary,
            pal.on_primary,
            44.0,
            22.0,
            rune::TextStyle::new(15.0, 700.0),
        ),
    };
    el().key(key.to_owned())
        .h(height)
        .px(if tone == StageTone::Primary {
            22.0
        } else {
            14.0
        })
        .radius(radius)
        .fill(fill)
        .border(1.0, border)
        .center()
        .role("button")
        .label(label.to_owned())
        .child(
            text(label.to_owned())
                .font(font)
                .color(text_color)
                .max_lines(1),
        )
        .on_press(theme.press(tap))
}

/// 播放页错误面板：错误/换源状态 + 重试/换源/返回；换源在途只显示进度与返回。
fn player_error_panel(state: &AppState, message: &str, theme: &pholix_ui::Theme) -> El {
    let switching = state.fallback_stage.is_some();
    let mut panel = col()
        .key("player-error-panel")
        .items_center()
        .gap(12.0)
        .px(24.0)
        .py(20.0)
        .max_w(520.0)
        .radius(pholix_ui::tv::RADIUS_SHEET)
        .fill(Color::BLACK.alpha(0.72))
        .border(1.0, Color::WHITE.alpha(0.18));
    if switching {
        panel = panel.child(pholix_ui::loading_indicator(theme));
    }
    panel = panel.child(
        text(message.to_owned())
            .key("player-error-text")
            .w_full()
            .wrap()
            .font(rune::TextStyle::new(16.0, 600.0))
            .color(Color::WHITE)
            .align(Align::Center),
    );
    let mut actions = row().key("player-error-actions").gap(10.0).items_center();
    if !switching {
        actions = actions.child(stage_button(
            pholix_ui::t!("app.retry"),
            "player-retry",
            theme,
            pholix_ui::Tap::PlayerRetry,
            StageTone::Primary,
        ));
        if !state.player_from_live && state.detail.is_some() && !state.fallback_exhausted {
            actions = actions.child(stage_button(
                pholix_ui::t!("player.switch_source"),
                "player-switch-source",
                theme,
                pholix_ui::Tap::PlayerSwitchSource,
                StageTone::Glass,
            ));
        }
    }
    actions = actions.child(stage_button(
        pholix_ui::t!("app.back"),
        "player-error-back",
        theme,
        pholix_ui::Tap::Back,
        StageTone::Glass,
    ));
    panel.child(actions)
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
                .px(10.0)
                .py(5.0)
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
                .px(14.0)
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
                .gap(10.0)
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

fn player_no_picture_notice(buffering: bool, theme: &pholix_ui::Theme) -> El {
    let mut column = col()
        .items_center()
        .gap(10.0)
        .px(24.0)
        .max_w(560.0)
        .child(
            text(pholix_ui::t!("player.no_picture_title"))
                .key("player-no-picture-title")
                .font(pholix_ui::tv::section_style())
                .color(Color::WHITE)
                .align(Align::Center)
                .wrap(),
        )
        .child(
            text(pholix_ui::t!("player.no_picture_body"))
                .key("player-no-picture-body")
                .font(pholix_ui::tv::label_style())
                .color(Color::WHITE.alpha(0.64))
                .align(Align::Center)
                .wrap(),
        );
    if buffering {
        column = column.child(
            row()
                .gap(8.0)
                .items_center()
                .child(pholix_ui::loading_indicator(theme))
                .child(
                    text(pholix_ui::t!("player.buffering"))
                        .key("player-buffering-text")
                        .font(pholix_ui::tv::label_style())
                        .color(Color::WHITE.alpha(0.86)),
                ),
        );
    }
    el().key("player-no-picture")
        .w_full()
        .h_full()
        .center()
        .child(column)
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

fn player_view(state: &AppState, _dark: bool, fullscreen: bool) -> El {
    let theme = pholix_ui::Theme::new(true, &state.taps);
    let pal = theme.tv();
    let title = player_title(state);
    let compact = pholix_ui::responsive::current().uses_bottom_nav();
    let window_h = rune::memo::window_size().map_or(600.0, |(_, height)| height);
    // 弹幕/底部固定弹幕仍按舞台高度定位；真实舞台由弹性布局吃掉剩余高度。
    let stage_height = (window_h - if compact { 280.0 } else { 200.0 }).max(200.0);
    // 请求、嗅探或网页解析在途时还没有播放器，先给加载态，不要闪一下「没有可播放地址」。
    if state.media.is_none()
        && (state.pending.is_some() || state.sniff_pending.is_some() || state.web_parse.is_some())
    {
        return loading(&theme, pholix_ui::t!("player.title"));
    }
    let Some(clip) = state.media.as_ref() else {
        if let Some(message) = state.error.as_deref() {
            return col()
                .key("player")
                .w_full()
                .h_full()
                .fill(Color::BLACK)
                .child(row().w_full().px(16.0).pt(10.0).child(stage_button(
                    &format!("← {}", pholix_ui::t!("app.back")),
                    "back",
                    &theme,
                    pholix_ui::Tap::Back,
                    StageTone::Glass,
                )))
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
    // 音轨翻译有当前译文时覆盖字幕层；否则用普通字幕轨。
    let subtitle = state
        .voice
        .caption_at(clip.time())
        .map_or_else(|| state.subtitle_at(clip.time()).to_owned(), str::to_owned);
    let fit = player_fit(state.scale_mode());
    let subtitle_style = subtitle_style(
        state.settings.subtitle_size(),
        state.subtitle_font_family.as_deref(),
    );

    let back_label = format!("← {}", pholix_ui::t!("app.back"));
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
    let reveal = theme.press(pholix_ui::Tap::PlayerReveal);
    let rotation = state.player_rotation % 4;
    let (stage_w, stage_h) = rune::memo::window_size().unwrap_or((960.0, 600.0));
    let mut surface = el()
        .key("player-video")
        .w_full()
        .h_full()
        .on_drag(player_drag)
        .on_long_press_drag(player_speed_drag)
        .on_double_press(player_double_press)
        .on_press(reveal);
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
        surface.child(player_no_picture_notice(buffering, &theme))
    };
    // 展开「更多设置」时降低舞台下限，把高度让给控制坞。
    let stage_min_h = if state.player_more && !state.player_from_live {
        120.0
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
    stage = stage
        .child(
            el().key("player-subtitle-layer")
                .absolute(0.0, 0.0)
                .w_full()
                .h_full()
                .justify_end()
                .items_center()
                .pb(f32::from(state.settings.subtitle_bottom()).clamp(0.0, 120.0))
                .child(subtitle_element(
                    &subtitle,
                    subtitle_style,
                    state.settings.subtitle_color(),
                    state.settings.subtitle_background(),
                    state.settings.subtitle_edge(),
                )),
        )
        .child(player_danmaku_layer(state, clip, stage_height));
    // 错误层已经给了结论，缓冲 spinner 不再叠在它后面。
    if buffering && picture && state.error.is_none() {
        stage = stage.child(
            el().key("player-buffering")
                .absolute(0.0, 0.0)
                .w_full()
                .h_full()
                .center()
                .child(
                    col()
                        .items_center()
                        .gap(10.0)
                        .child(pholix_ui::loading_indicator(&theme))
                        .child(
                            text(pholix_ui::t!("player.buffering"))
                                .key("player-buffering-text")
                                .font(pholix_ui::tv::label_style())
                                .color(Color::WHITE.alpha(0.86)),
                        ),
                ),
        );
    }
    // 暂停时的中央大播放键：和主流播放器一样，点画面中央即可继续。
    let paused_overlay = shows_center_play(state, clip, buffering);
    if paused_overlay {
        stage = stage.child(
            el().key("player-center-play")
                .absolute(0.0, 0.0)
                .w_full()
                .h_full()
                .center()
                .child(
                    el().w(72.0)
                        .h(72.0)
                        .radius(36.0)
                        .fill(Color::WHITE.alpha(0.92))
                        .hover(Color::WHITE)
                        .center()
                        .role("button")
                        .label(pholix_ui::t!("player.play"))
                        .child(
                            text("▶")
                                .font(rune::TextStyle::new(28.0, 700.0))
                                .color(Color::BLACK),
                        )
                        .on_press(theme.press(pholix_ui::Tap::PlayerToggle)),
                ),
        );
    }
    if let Some(hud) = player_gesture_hud(state, clip) {
        stage = stage.child(hud);
    }
    let muted = state.media.as_ref().is_some_and(rune::Player::muted);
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
        picture_controls = picture_controls
            .child(info_chip(&decode_label(clip), "player-decode-info", &theme))
            .child(player_chip(
                pholix_ui::t!("player.audio_effect"),
                "player-audio-effect",
                &theme,
                pholix_ui::Tap::PlayerAudioEffect,
            ))
            .child(player_chip(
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
        }
        picture_controls = picture_controls.child(
            row()
                .key("player-volume-row")
                .items_center()
                .gap(10.0)
                .h(44.0)
                .child(
                    text(pholix_ui::t!("player.volume_label"))
                        .key("player-volume-label")
                        .font(pholix_ui::tv::label_style())
                        .color(Color::WHITE.alpha(0.72)),
                )
                .child(player_volume_control(clip, 200.0)),
        );
        // 音轨翻译要等自解码 PCM 接进播放页后才出声；那之前不放一个点了没反应的入口。
        if state.audio_pcm_available() {
            picture_controls = picture_controls.child(player_chip(
                pholix_ui::t!("player.voice_subtitle"),
                "player-voice-subtitle",
                &theme,
                pholix_ui::Tap::PlayerVoiceSubtitle,
            ));
        }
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
                state.skip_opening,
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
                state.skip_ending,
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
            if clip.can_enter_picture_in_picture() || clip.is_picture_in_picture() {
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
    // 底部控制坞：进度 → 主播放键 → 快捷开关 → 选集/线路 → 更多；
    // 高级项只在「更多设置」里展开，首屏保持清晰。
    // 桌面（非手机底部导航、非电视遥控）展开「更多设置」时，用整屏上滑抽屉承载三组设置，
    // 600pt 高度也能一次看全，不再把第三组「播放与跳过」截在滚动面板里。
    let more_drawer = state.player_more
        && !state.player_from_live
        && !compact
        && !pholix_ui::responsive::uses_leanback_nav();
    let mut more_groups = if state.player_more && !state.player_from_live {
        Some(
            col()
                .key("player-more-groups")
                .w_full()
                .gap(14.0)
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
    };
    let has_detail = state.detail.is_some() && state.player_back == Screen::Detail;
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
    let props = pholix_ui::player::PlayerChrome {
        position,
        duration,
        scrub_preview: state.scrub_preview,
        scrub_line: &scrub_text,
        playing: clip.state() == rune::PlayerState::Playing,
        live: state.player_from_live,
        muted,
        volume: if muted {
            0.0
        } else {
            clip.volume().clamp(0.0, 1.0)
        },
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
                    .gap(10.0)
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
    // 全屏：控制栏以半透明渐变层浮在舞台底部上层，不占舞台高度；
    // 非全屏：控制栏常驻在舞台下方，不自动隐藏。
    let controls_shown =
        state.player_controls_visible && state.error.is_none() && !state.player_locked;
    let mut dock = Some(dock);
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
    if state.player_controls_visible && !state.player_locked {
        let mut actions = row().key("player-top-actions").items_center().gap(8.0);
        actions = actions
            .child(stage_icon_button_el(
                pholix_ui::t!("cast.title"),
                cast_icon(),
                "player-cast",
                &theme,
                pholix_ui::Tap::PlayerCast,
            ))
            .child(stage_icon_button_el(
                pholix_ui::t!("player.info"),
                text("i")
                    .font(rune::TextStyle::new(17.0, 800.0))
                    .color(Color::WHITE),
                "player-info",
                &theme,
                pholix_ui::Tap::PlayerInfo,
            ));
        if !state.player_from_live && !state.history_key.is_empty() {
            actions = actions.child(stage_icon_button(
                if state.player_favorite {
                    pholix_ui::t!("detail.favorite_on")
                } else {
                    pholix_ui::t!("detail.favorite_off")
                },
                if state.player_favorite { "★" } else { "☆" },
                "player-favorite",
                &theme,
                pholix_ui::Tap::PlayerFavorite,
            ));
        }
        actions = actions
            .child(stage_icon_button(
                pholix_ui::t!("player.rotate"),
                "↻",
                "player-rotate",
                &theme,
                pholix_ui::Tap::PlayerRotate,
            ))
            .child(stage_icon_button_el(
                pholix_ui::t!("player.lock"),
                lock_icon(false),
                "player-lock",
                &theme,
                pholix_ui::Tap::PlayerLock,
            ));
        stage = stage
            .child(
                el().key("player-top-scrim")
                    .absolute(0.0, 0.0)
                    .w_full()
                    .h(72.0)
                    .gradient(Color::BLACK.alpha(0.68), Color::TRANSPARENT),
            )
            .child(
                row()
                    .key("player-topbar")
                    .absolute(0.0, 0.0)
                    .w_full()
                    .px(16.0)
                    .pt(10.0)
                    .gap(12.0)
                    .items_center()
                    .child(stage_icon_button(
                        &back_label,
                        "←",
                        "back",
                        &theme,
                        pholix_ui::Tap::Back,
                    ))
                    .child({
                        let mut heading = col()
                            .key("player-heading")
                            .grow(1.0)
                            .min_w(0.0)
                            .gap(1.0)
                            .child(
                                text(stage_title)
                                    .key("player-title")
                                    .max_lines(1)
                                    .font(pholix_ui::tv::section_style())
                                    .color(Color::WHITE),
                            );
                        if !stage_meta.is_empty() {
                            heading = heading.child(
                                text(stage_meta)
                                    .key("player-meta")
                                    .max_lines(1)
                                    .font(pholix_ui::tv::badge_style())
                                    .color(Color::WHITE.alpha(0.72)),
                            );
                        }
                        heading
                    })
                    .child(actions),
            );
    }
    if state.player_controls_visible
        && !state.player_locked
        && !state.player_from_live
        && !state.player_more
    {
        stage = stage.child(player_skip_marks(state, &theme, stage_height, stage_w));
    }
    if state.player_locked {
        stage = stage.child(
            row()
                .key("player-lock-bar")
                .absolute(0.0, 0.0)
                .w_full()
                .px(16.0)
                .pt(10.0)
                .justify_end()
                .child(stage_icon_button_el(
                    pholix_ui::t!("player.unlock"),
                    lock_icon(true),
                    "player-lock",
                    &theme,
                    pholix_ui::Tap::PlayerLock,
                )),
        );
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
    if state.player_danmaku_style {
        page = page.child(player_danmaku_style_sheet(state, &theme));
    }
    if state.player_skip_sheet {
        page = page.child(player_skip_sheet(state, &theme));
    }
    page
}

/// 桌面「更多设置」整屏上滑抽屉：标题栏（收起 + 片名）→ 选集/线路 → 三组设置一次看全。
/// 字幕文字颜色档位 → 颜色（0 白、1 黄、2 绿、3 蓝，色板）。
pub(super) fn subtitle_text_color(index: u8) -> Color {
    match index {
        1 => Color::srgb_u8(0xff, 0xe0, 0x82),
        2 => Color::srgb_u8(0xaa, 0xff, 0xbe),
        3 => Color::srgb_u8(0xaa, 0xd7, 0xff),
        _ => Color::WHITE,
    }
}

/// 字幕节点：文字 + 边线（描边/阴影）+ 可选半透明深色背景条。
/// `edge` 是边线档位：0 无、1 描边、2 阴影、3 描边+阴影。
fn subtitle_element(
    text_value: &str,
    style: rune::TextStyle,
    color: u8,
    background: bool,
    edge: u8,
) -> El {
    let mut label = text(text_value.to_owned())
        .key("player-subtitle")
        .font(style)
        .color(subtitle_text_color(color));
    if edge == 1 || edge == 3 {
        label = label.text_stroke(2.0, Color::BLACK.alpha(0.9));
    }
    if edge == 2 || edge == 3 {
        label = label.text_shadow(1.5, 1.5, 3.0, Color::BLACK.alpha(0.85));
    }
    if background {
        el().key("player-subtitle-bg")
            .px(10.0)
            .py(4.0)
            .radius(6.0)
            .fill(Color::BLACK.alpha(0.62))
            .child(label)
    } else {
        label
    }
}

/// 字幕样式浮层：字号、位置、颜色、背景与当前字体。
fn player_subtitle_style_sheet(state: &AppState, theme: &pholix_ui::Theme) -> El {
    let pal = theme.tv();
    let mut body = col()
        .key("subtitle-style-rows")
        .w_full()
        .grow(1.0)
        .min_h(0.0)
        .gap(14.0)
        .scroll(rune::ScrollSpec::default());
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
        body = body.child(
            row()
                .key(key)
                .w_full()
                .items_center()
                .gap(12.0)
                .child(
                    text(label)
                        .w(96.0)
                        .font(pholix_ui::tv::badge_style())
                        .color(pal.ink_muted),
                )
                .child(options.grow(1.0).min_w(0.0)),
        );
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
    col()
        .key("player-subtitle-style-sheet")
        .absolute(0.0, 0.0)
        .w_full()
        .h_full()
        .fill(pal.screen)
        .px(24.0)
        .pt(16.0)
        .pb(20.0)
        .gap(14.0)
        .transition(rune::Transition::move_edge(rune::Edge::Bottom))
        .transition_motion(
            rune::Curve::tween(0.22, rune::Easing::EASE_OUT),
            rune::Curve::tween(0.16, rune::Easing::EASE_IN),
        )
        .child(
            row()
                .key("subtitle-style-header")
                .w_full()
                .items_center()
                .gap(12.0)
                .child(stage_button(
                    &format!("← {}", pholix_ui::t!("player.info_close")),
                    "subtitle-style-close",
                    theme,
                    pholix_ui::Tap::PlayerSubtitleStyle,
                    StageTone::Glass,
                ))
                .child(
                    text(pholix_ui::t!("player.subtitle_style"))
                        .key("subtitle-style-title")
                        .grow(1.0)
                        .font(pholix_ui::tv::section_style())
                        .color(pal.ink),
                )
                .child(
                    pholix_ui::tap_button(
                        pholix_ui::t!("player.subtitle_style_reset"),
                        "subtitle-style-reset".to_owned(),
                        theme,
                        pholix_ui::Tap::SubtitleStyleReset,
                    )
                    .h(44.0),
                ),
        )
        .child(body)
}

/// 弹幕样式浮层：字号、不透明度、屏显时长、显示范围、边线与加粗。
fn player_danmaku_style_sheet(state: &AppState, theme: &pholix_ui::Theme) -> El {
    let pal = theme.tv();
    let mut body = col()
        .key("danmaku-style-rows")
        .w_full()
        .grow(1.0)
        .min_h(0.0)
        .gap(14.0)
        .scroll(rune::ScrollSpec::default());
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
        body = body.child(
            row()
                .key(key)
                .w_full()
                .items_center()
                .gap(12.0)
                .child(
                    text(label)
                        .w(96.0)
                        .font(pholix_ui::tv::badge_style())
                        .color(pal.ink_muted),
                )
                .child(options.grow(1.0).min_w(0.0)),
        );
    }
    col()
        .key("player-danmaku-style-sheet")
        .absolute(0.0, 0.0)
        .w_full()
        .h_full()
        .fill(pal.screen)
        .px(24.0)
        .pt(16.0)
        .pb(20.0)
        .gap(14.0)
        .transition(rune::Transition::move_edge(rune::Edge::Bottom))
        .transition_motion(
            rune::Curve::tween(0.22, rune::Easing::EASE_OUT),
            rune::Curve::tween(0.16, rune::Easing::EASE_IN),
        )
        .child(
            row()
                .key("danmaku-style-header")
                .w_full()
                .items_center()
                .gap(12.0)
                .child(stage_button(
                    &format!("← {}", pholix_ui::t!("player.info_close")),
                    "danmaku-style-close",
                    theme,
                    pholix_ui::Tap::PlayerDanmakuStyle,
                    StageTone::Glass,
                ))
                .child(
                    text(pholix_ui::t!("player.danmaku_style"))
                        .key("danmaku-style-title")
                        .grow(1.0)
                        .font(pholix_ui::tv::section_style())
                        .color(pal.ink),
                )
                .child(
                    pholix_ui::tap_button(
                        pholix_ui::t!("player.danmaku_style_reset"),
                        "danmaku-style-reset".to_owned(),
                        theme,
                        pholix_ui::Tap::DanmakuStyleReset,
                    )
                    .h(44.0),
                ),
        )
        .child(body)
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
    let pal = theme.tv();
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
    let mut body = col()
        .key("player-info-rows")
        .w_full()
        .grow(1.0)
        .min_h(0.0)
        .gap(10.0)
        .scroll(rune::ScrollSpec::default());
    for (id, label, value) in rows {
        body = body.child(info_row(id, label, &value, pal));
    }
    col()
        .key("player-info-sheet")
        .absolute(0.0, 0.0)
        .w_full()
        .h_full()
        .fill(pal.screen)
        .px(24.0)
        .pt(16.0)
        .pb(20.0)
        .gap(14.0)
        .transition(rune::Transition::move_edge(rune::Edge::Bottom))
        .transition_motion(
            rune::Curve::tween(0.22, rune::Easing::EASE_OUT),
            rune::Curve::tween(0.16, rune::Easing::EASE_IN),
        )
        .child(
            row()
                .key("player-info-header")
                .w_full()
                .items_center()
                .gap(12.0)
                .child(stage_button(
                    &format!("← {}", pholix_ui::t!("player.info_close")),
                    "player-info-close",
                    theme,
                    pholix_ui::Tap::PlayerInfo,
                    StageTone::Glass,
                ))
                .child(
                    text(pholix_ui::t!("player.info"))
                        .key("player-info-title")
                        .font(pholix_ui::tv::section_style())
                        .color(pal.ink),
                ),
        )
        .child(body)
}

/// 播放信息的一行：左侧灰标签、右侧内容。
fn info_row(id: &str, label: &str, value: &str, pal: pholix_ui::tv::Palette) -> El {
    row()
        .key(format!("player-info-{id}"))
        .w_full()
        .items_start()
        .gap(16.0)
        .child(
            text(label.to_owned())
                .w(120.0)
                .font(pholix_ui::tv::badge_style())
                .color(pal.ink_muted),
        )
        .child(
            text(value.to_owned())
                .grow(1.0)
                .min_w(0.0)
                .max_lines(3)
                .font(pholix_ui::tv::label_style())
                .color(pal.ink),
        )
}

/// 舞台右侧的片头/片尾标记图标：点击把当前进度设为片头/片尾，长按打开时长浮层。
fn player_skip_marks(
    state: &AppState,
    theme: &pholix_ui::Theme,
    stage_height: f32,
    window_w: f32,
) -> El {
    let top = (stage_height * 0.5 - 44.0).max(64.0);
    let left = (window_w - 16.0 - 40.0).max(0.0);
    col()
        .key("player-skip-marks")
        .absolute(left, top)
        .gap(8.0)
        .child(skip_mark_button(
            pholix_ui::t!("player.mark_opening"),
            "⇤",
            "player-mark-opening",
            state.skip_opening > 0,
            theme,
            pholix_ui::Tap::PlayerOpening,
        ))
        .child(skip_mark_button(
            pholix_ui::t!("player.mark_ending"),
            "⇥",
            "player-mark-ending",
            state.skip_ending > 0,
            theme,
            pholix_ui::Tap::PlayerEnding,
        ))
}

/// 单个片头/片尾标记按钮：手动设置时长后高亮；长按进入自定义时长浮层。
fn skip_mark_button(
    label: &str,
    glyph: &str,
    key: &str,
    active: bool,
    theme: &pholix_ui::Theme,
    tap: pholix_ui::Tap,
) -> El {
    let pal = theme.tv();
    let (fill, border, color) = if active {
        (pal.primary, pal.primary, pal.on_primary)
    } else {
        (
            Color::BLACK.alpha(0.42),
            Color::WHITE.alpha(0.18),
            Color::WHITE,
        )
    };
    el().key(key.to_owned())
        .w(40.0)
        .h(40.0)
        .radius(20.0)
        .fill(fill)
        .hover(if active {
            pal.primary.alpha(0.88)
        } else {
            Color::WHITE.alpha(0.16)
        })
        .border(1.0, border)
        .center()
        .role("button")
        .label(label.to_owned())
        .child(
            text(glyph.to_owned())
                .font(rune::TextStyle::new(20.0, 800.0))
                .color(color),
        )
        .on_press(theme.press(tap))
        .on_long_press_handler(theme.long_press(pholix_ui::Tap::PlayerSkipSheet))
}

/// 片头/片尾时长的一组控件对应哪一项。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum SkipField {
    Opening,
    Ending,
}

impl SkipField {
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

    fn access(self, state: &mut AppState) -> &mut TextEdit {
        match self {
            Self::Opening => &mut state.skip_opening_input,
            Self::Ending => &mut state.skip_ending_input,
        }
    }

    fn apply(self, state: &mut AppState) -> bool {
        match self {
            Self::Opening => state.apply_opening_input(),
            Self::Ending => state.apply_ending_input(),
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
    field: SkipField,
    label: &str,
    value_ms: i64,
    edit: &TextEdit,
    limit_secs: u16,
    theme: &pholix_ui::Theme,
) -> El {
    let pal = theme.tv();
    let prefix = field.prefix();
    let input = text_input(edit, pholix_ui::tv::caption_style().lh(24.0))
        .key(format!("{prefix}-input"))
        .single_line()
        .w_full()
        .color(pal.ink)
        .placeholder(
            pholix_ui::t!("player.skip_input_placeholder"),
            pal.ink_faint,
        )
        .on_edit_opt(move |state: &mut AppState| Some(field.access(state)))
        .on_input_key(
            move |state: &mut AppState, event: &KeyEvent, _tx: &mut Tx| match event.key {
                Key::Enter => field.apply(state),
                _ => false,
            },
        )
        .on_submit(move |state: &mut AppState, _tx: &mut Tx| {
            field.apply(state);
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
                field.apply_tap(),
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
                field.auto_tap(),
            )
            .h(44.0),
        )
        .child(
            pholix_ui::tap_button_selected(
                pholix_ui::t!("player.skip_off"),
                value_ms == 0,
                format!("{prefix}-off"),
                theme,
                field.off_tap(),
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
                field.duration_tap(secs),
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
                field.duration_tap(current_secs.saturating_sub(5)),
            )
            .h(44.0),
        )
        .child(
            pholix_ui::tap_button(
                pholix_ui::t!("player.skip_plus"),
                format!("{prefix}-plus"),
                theme,
                field.duration_tap(current_secs.saturating_add(5).min(limit_secs)),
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
    let mut body = col()
        .key("player-skip-rows")
        .w_full()
        .grow(1.0)
        .min_h(0.0)
        .gap(16.0)
        .scroll(rune::ScrollSpec::default())
        .child(skip_duration_row(
            SkipField::Opening,
            pholix_ui::t!("player.opening_duration"),
            state.skip_opening,
            &state.skip_opening_input,
            limit_secs,
            theme,
        ))
        .child(skip_duration_row(
            SkipField::Ending,
            pholix_ui::t!("player.ending_duration"),
            state.skip_ending,
            &state.skip_ending_input,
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
    col()
        .key("player-skip-sheet")
        .absolute(0.0, 0.0)
        .w_full()
        .h_full()
        .fill(pal.screen)
        .px(24.0)
        .pt(16.0)
        .pb(20.0)
        .gap(14.0)
        .transition(rune::Transition::move_edge(rune::Edge::Bottom))
        .transition_motion(
            rune::Curve::tween(0.22, rune::Easing::EASE_OUT),
            rune::Curve::tween(0.16, rune::Easing::EASE_IN),
        )
        .child(
            row()
                .key("player-skip-header")
                .w_full()
                .items_center()
                .gap(12.0)
                .child(stage_button(
                    &format!("← {}", pholix_ui::t!("player.info_close")),
                    "player-skip-close",
                    theme,
                    pholix_ui::Tap::PlayerSkipSheet,
                    StageTone::Glass,
                ))
                .child(
                    text(pholix_ui::t!("player.skip_sheet_title"))
                        .key("player-skip-title")
                        .grow(1.0)
                        .font(pholix_ui::tv::section_style())
                        .color(pal.ink),
                ),
        )
        .child(body)
}

fn player_more_drawer(state: &AppState, theme: &pholix_ui::Theme, title: &str, groups: El) -> El {
    let pal = theme.tv();
    let pad = pholix_ui::tv::PAGE_PAD;
    let mut sheet = col()
        .key("player-more-drawer")
        .absolute(0.0, 0.0)
        .w_full()
        .h_full()
        .fill(pal.screen)
        .px(pad)
        .pt(16.0)
        .pb(20.0)
        .gap(14.0)
        .transition(rune::Transition::move_edge(rune::Edge::Bottom))
        .transition_motion(
            rune::Curve::tween(0.22, rune::Easing::EASE_OUT),
            rune::Curve::tween(0.16, rune::Easing::EASE_IN),
        )
        .child(
            row()
                .key("player-more-header")
                .w_full()
                .items_center()
                .gap(12.0)
                .child(stage_button(
                    &format!("← {}", pholix_ui::t!("player.less")),
                    "player-more-close",
                    theme,
                    pholix_ui::Tap::PlayerMore,
                    StageTone::Glass,
                ))
                .child(
                    text(title.to_owned())
                        .key("player-more-title")
                        .grow(1.0)
                        .min_w(0.0)
                        .max_lines(1)
                        .font(pholix_ui::tv::section_style())
                        .color(pal.ink),
                ),
        );
    if let Some(order_controls) = player_order_controls(state, theme) {
        sheet = sheet.child(order_controls);
    }
    sheet.child(
        col()
            .key("player-more-body")
            .w_full()
            .grow(1.0)
            .min_h(0.0)
            .scroll(rune::ScrollSpec::default())
            .child(groups),
    )
}

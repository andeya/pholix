//! `plugins` 页面：列出 type 3 JS 插件站点及磁盘缓存状态，供用户清理后重新下载。

use pholix_ui::ListCursor;
use rune::{El, col, el, row, text};

/// 一个 JS 插件的展示状态；由宿主从站点配置与插件缓存读取。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PluginEntry {
    pub name: String,
    pub key: String,
    pub api: String,
    pub cached: bool,
    /// 在 24 小时有效期内。
    pub fresh: bool,
    /// `source.js` 字节数。
    pub size: u64,
}

impl PluginEntry {
    /// 一行的摘要：缓存状态与大小。
    #[must_use]
    pub fn status(&self) -> String {
        if !self.cached {
            return pholix_ui::t!("plugins.uncached").to_owned();
        }
        let size = format_size(self.size);
        if self.fresh {
            pholix_ui::tf!("plugins.cached", ("size", &size))
        } else {
            pholix_ui::tf!("plugins.stale", ("size", &size))
        }
    }

    /// 行标题只用站点名；内部 key 是配置细节，不展给普通用户。
    fn title(&self) -> String {
        if self.name.trim().is_empty() {
            self.key.clone()
        } else {
            self.name.clone()
        }
    }
}

/// 一条给用户看的插件错误：本地时间 · 站点名 · 一句话原因。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CrashRow {
    pub time: String,
    pub site: String,
    pub reason: String,
}

impl CrashRow {
    /// 一行展示文本。
    #[must_use]
    pub fn line(&self) -> String {
        format!("{} · {} · {}", self.time, self.site, self.reason)
    }
}

/// 插件管理页状态。
#[derive(Debug)]
pub struct PluginsState {
    entries: Vec<PluginEntry>,
    crashes: Vec<CrashRow>,
    cursor: ListCursor,
    note: String,
    /// 选中插件的「详情」是否展开（来源地址默认收起）。
    detail_open: bool,
}

/// 把原始崩溃行（`<unix秒> <api> <message>`）翻成用户能看懂的一条记录。
fn crash_row(line: &str, entries: &[PluginEntry]) -> CrashRow {
    let (raw_ts, rest) = line.split_once(' ').unwrap_or(("", line));
    let time = raw_ts
        .parse::<i64>()
        .ok()
        .and_then(|secs| chrono::DateTime::from_timestamp(secs, 0))
        .map_or_else(
            || "未知时间".to_owned(),
            |utc| {
                utc.with_timezone(&chrono::Local)
                    .format("%m-%d %H:%M")
                    .to_string()
            },
        );
    let (api, message) = rest.split_once(' ').unwrap_or(("", rest));
    CrashRow {
        time,
        site: site_name_for(api, entries),
        reason: human_reason(message),
    }
}

/// 站点名：优先用配置里的站点名，其次地址的主机名。
fn site_name_for(api: &str, entries: &[PluginEntry]) -> String {
    if let Some(entry) = entries.iter().find(|entry| entry.api == api) {
        return entry.name.clone();
    }
    let host = api
        .split_once("://")
        .map_or(api, |(_, rest)| rest)
        .split('/')
        .next()
        .unwrap_or("")
        .trim();
    if host.is_empty() {
        "未知站点".to_owned()
    } else {
        host.to_owned()
    }
}

/// 把引擎原文压成一句人话；不把 URL、英文堆栈和百分号编码端给用户。
fn human_reason(message: &str) -> String {
    let lower = message.to_ascii_lowercase();
    if message.contains("超时") || lower.contains("timeout") || lower.contains("timed out") {
        return "加载超时".to_owned();
    }
    if message.contains("Error converting from js 'module'") {
        return "插件脚本格式不兼容".to_owned();
    }
    if lower.contains("network") || message.contains("请求") || message.contains("连接") {
        return "网络请求失败".to_owned();
    }
    let plain: Vec<&str> = message
        .split_whitespace()
        .filter(|word| !word.starts_with("http://") && !word.starts_with("https://"))
        .collect();
    let summary = plain.join(" ");
    let summary = summary.trim();
    if summary.is_empty() {
        return "插件运行出错".to_owned();
    }
    let mut out: String = summary.chars().take(24).collect();
    if summary.chars().count() > 24 {
        out.push('…');
    }
    out
}

/// 插件崩溃日志里的长串没有空格；每 16 个非空白字符插入零宽断行点，避免撑破面板。
fn soft_wrap(line: &str) -> String {
    let mut out = String::with_capacity(line.len() + line.len() / 12);
    let mut run = 0usize;
    for ch in line.chars() {
        out.push(ch);
        if ch.is_whitespace() {
            run = 0;
            continue;
        }
        run += 1;
        if run >= 16 {
            out.push('\u{200B}');
            run = 0;
        }
    }
    out
}

impl PluginsState {
    #[must_use]
    pub fn new(entries: Vec<PluginEntry>, crashes: Vec<String>) -> Self {
        let rows = crashes
            .iter()
            .map(|line| crash_row(line, &entries))
            .collect();
        let cursor = ListCursor::new(entries.len());
        Self {
            entries,
            crashes: rows,
            cursor,
            note: String::new(),
            detail_open: false,
        }
    }

    #[must_use]
    pub fn len(&self) -> usize {
        self.entries.len()
    }

    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    #[must_use]
    pub fn selection_key(&self) -> Option<String> {
        self.cursor
            .selected()
            .map(|index| format!("plugin-{index}"))
    }

    #[must_use]
    pub fn selected(&self) -> Option<&PluginEntry> {
        self.entries.get(self.cursor.index())
    }

    pub fn move_down(&mut self) -> bool {
        let moved = self.cursor.move_next();
        if moved {
            self.detail_open = false;
        }
        moved
    }

    pub fn move_up(&mut self) -> bool {
        let moved = self.cursor.move_prev();
        if moved {
            self.detail_open = false;
        }
        moved
    }

    pub fn select(&mut self, index: usize) -> bool {
        let moved = self.cursor.select(index);
        if moved {
            self.detail_open = false;
        }
        moved
    }

    /// 展开/收起来源地址详情；没有插件时不可展开。
    pub fn toggle_detail(&mut self) -> bool {
        if self.selected().is_none() {
            return false;
        }
        self.detail_open = !self.detail_open;
        true
    }

    #[must_use]
    pub fn detail_open(&self) -> bool {
        self.detail_open
    }

    /// 标记选中项已清理；下次进入站点会重新下载源码。
    pub fn mark_cleared(&mut self) {
        if let Some(entry) = self.entries.get_mut(self.cursor.index()) {
            entry.cached = false;
            entry.fresh = false;
            entry.size = 0;
        }
        self.note = pholix_ui::t!("plugins.cleared").to_owned();
    }

    pub fn set_note(&mut self, note: impl Into<String>) {
        self.note = note.into();
    }

    #[must_use]
    pub fn view(&self, theme: &pholix_ui::Theme) -> El {
        let pal = theme.tv();
        let index = self.cursor.index();
        let mut body = col().w_full().max_w(760.0).gap(12.0);
        if self.entries.is_empty() {
            body = body.child(pholix_ui::empty_state(
                pholix_ui::EmptyState {
                    key: "plugins-empty",
                    icon: "◇",
                    title: pholix_ui::t!("plugins.empty_title"),
                    description: pholix_ui::t!("plugins.empty_desc"),
                    hint: pholix_ui::t!("plugins.empty"),
                    danger: false,
                },
                Vec::new(),
                theme,
            ));
        }
        let mut group_rows = Vec::new();
        for (row, entry) in self.entries.iter().enumerate() {
            group_rows.push(pholix_ui::setting_row_icon(
                &entry.title(),
                &entry.status(),
                pholix_ui::icons::cube(18.0, pal.ink_muted),
                row == index,
                pholix_ui::RowTone::Normal,
                format!("plugin-{row}"),
                theme,
                pholix_ui::Tap::Plugin(row),
            ));
        }
        if let Some(entry) = self.selected() {
            group_rows.push(pholix_ui::setting_row(
                pholix_ui::t!("plugins.detail"),
                if self.detail_open {
                    pholix_ui::t!("plugins.detail_hide")
                } else {
                    pholix_ui::t!("plugins.detail_show")
                },
                false,
                "plugin-detail".to_owned(),
                theme,
                pholix_ui::Tap::PluginDetail,
            ));
            if !group_rows.is_empty() {
                body = body.child(pholix_ui::card_group("plugins-list", group_rows, theme));
            }
            if self.detail_open {
                body = body.child(
                    el().w_full()
                        .px(16.0)
                        .py(12.0)
                        .radius(pholix_ui::tv::RADIUS_ITEM)
                        .fill(pal.fill_normal)
                        .child(
                            text(pholix_ui::tf!("plugins.source", ("url", &entry.api)))
                                .key("plugin-source")
                                .w_full()
                                .wrap()
                                .font(pholix_ui::tv::caption_style())
                                .color(pal.ink_muted),
                        ),
                );
            }
        }
        if !self.entries.is_empty() {
            body = body.child(row().w_full().child(pholix_ui::tap_button(
                pholix_ui::t!("plugins.clear"),
                "plugin-clear".to_owned(),
                theme,
                pholix_ui::Tap::PluginClear,
            )));
        }
        if !self.crashes.is_empty() {
            body = body.child(
                col()
                    .w_full()
                    .gap(8.0)
                    .child(
                        text(pholix_ui::t!("plugins.crashes"))
                            .key("plugin-crashes-title")
                            .font(pholix_ui::tv::group_style())
                            .color(pal.ink_muted),
                    )
                    .child({
                        // 同一站点同一原因反复失败（例如整晚离线）只保留最新一条并标次数，避免刷屏。
                        let mut crash_col = col()
                            .w_full()
                            .gap(8.0)
                            .px(16.0)
                            .py(12.0)
                            .radius(pholix_ui::tv::RADIUS_ITEM)
                            .fill(pal.fill_normal);
                        let mut index = 0;
                        while index < self.crashes.len() {
                            let crash = &self.crashes[index];
                            let mut count = 1_usize;
                            while self.crashes.get(index + count).is_some_and(|next| {
                                next.site == crash.site && next.reason == crash.reason
                            }) {
                                count += 1;
                            }
                            let line = if count > 1 {
                                format!("{} ×{count}", crash.line())
                            } else {
                                crash.line()
                            };
                            crash_col = crash_col.child(
                                text(soft_wrap(&line))
                                    .key(format!("plugin-crash-{index}"))
                                    .w_full()
                                    .wrap()
                                    .font(pholix_ui::tv::caption_style())
                                    .color(pal.ink_muted),
                            );
                            index += count;
                        }
                        crash_col
                    }),
            );
        }
        if pholix_ui::responsive::show_shortcuts() {
            body = body.child(
                text(pholix_ui::t!("plugins.help"))
                    .key("plugins-help")
                    .w_full()
                    .wrap()
                    .font(pholix_ui::tv::caption_style())
                    .color(pal.ink_faint),
            );
        }
        if !self.note.is_empty() {
            body = body.child(
                text(self.note.clone())
                    .key("plugins-note")
                    .w_full()
                    .wrap()
                    .font(pholix_ui::tv::label_style())
                    .color(pal.ink_muted),
            );
        }
        pholix_ui::page(pholix_ui::t!("settings.plugins"), theme, body)
    }
}

/// 缓存大小用日常单位：不到 10 KB 保留一位小数，其余取整，避免 `KiB` 这种开发者写法。
fn format_size(bytes: u64) -> String {
    if bytes >= 1024 * 1024 {
        format!("{:.1} MB", bytes as f64 / (1024.0 * 1024.0))
    } else if bytes >= 1024 {
        let kb = bytes as f64 / 1024.0;
        if kb >= 10.0 {
            format!("{kb:.0} KB")
        } else {
            format!("{kb:.1} KB")
        }
    } else {
        format!("{bytes} B")
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, reason = "测试断言用 unwrap 失败即失败")]

    use super::*;

    fn entry(cached: bool, fresh: bool, size: u64) -> PluginEntry {
        PluginEntry {
            name: "示例".to_owned(),
            key: "demo".to_owned(),
            api: "https://example.com/spider.js".to_owned(),
            cached,
            fresh,
            size,
        }
    }

    #[test]
    fn status_reports_cache_health_and_size() {
        assert_eq!(
            entry(false, false, 0).status(),
            pholix_ui::t!("plugins.uncached")
        );
        assert_eq!(
            entry(true, true, 2048).status(),
            pholix_ui::tf!("plugins.cached", ("size", &"2.0 KB"))
        );
        assert_eq!(format_size(20 * 1024), "20 KB");
        assert_eq!(format_size(3 * 1024 * 1024), "3.0 MB");
        assert_eq!(
            entry(true, false, 300).status(),
            pholix_ui::tf!("plugins.stale", ("size", &"300 B"))
        );
    }

    #[test]
    fn crash_rows_show_local_time_site_name_and_plain_reason() {
        let entries = vec![PluginEntry {
            name: "非凡影视".to_owned(),
            key: "ff".to_owned(),
            api: "https://example.com/spider.js".to_owned(),
            cached: false,
            fresh: false,
            size: 0,
        }];
        let timeout = crash_row(
            "1798298736 https://example.com/spider.js 插件启动超时（30s）",
            &entries,
        );
        assert_eq!(timeout.site, "非凡影视");
        assert_eq!(timeout.reason, "加载超时");
        assert!(!timeout.time.contains("1798298736"), "Unix 秒不直接展示");
        assert!(timeout.line().contains(" · 非凡影视 · 加载超时"));

        let module = crash_row(
            "1798298736 https://other.test/a.js Error converting from js 'module' into type 'http'",
            &entries,
        );
        assert_eq!(module.site, "other.test", "未匹配到站点时用主机名");
        assert_eq!(module.reason, "插件脚本格式不兼容");

        let long = crash_row(
            "1798298736 https://x.test/a.js something https://raw.example.com/a/very/long/path",
            &entries,
        );
        assert!(!long.reason.contains("http"), "原因里不带 URL");
        assert!(
            long.reason.chars().count() <= 25,
            "原因截短：{}",
            long.reason
        );

        let raw = crash_row("not-a-timestamp", &entries);
        assert_eq!(raw.time, "未知时间");
        assert_eq!(raw.site, "未知站点");
    }

    #[test]
    fn repeated_crashes_collapse_into_one_row() {
        let state = PluginsState::new(
            vec![entry(true, true, 10)],
            vec![
                "1798298736 https://a.test/x.js timeout".to_owned(),
                "1798298740 https://a.test/x.js timeout".to_owned(),
                "1798298741 https://b.test/y.js timeout".to_owned(),
            ],
        );
        let mut rt = rune::Runtime::new(
            state,
            |state: &PluginsState, _cx: &mut rune::Cx<PluginsState>| {
                state.view(&pholix_ui::Theme::new(true, &pholix_ui::Taps::new()))
            },
            (960.0, 600.0),
            rune::Env::new(true, 2.0),
        );
        rt.frame(0.0);
        assert!(rt.find("plugin-crash-0").is_some());
        assert!(
            rt.find("plugin-crash-1").is_none(),
            "连续相同的崩溃合并为一行并标次数"
        );
        assert!(rt.find("plugin-crash-2").is_some());
    }

    fn render(state: &PluginsState) -> (bool, bool) {
        fn view(
            state: &(PluginsState, pholix_ui::Taps),
            _cx: &mut rune::Cx<(PluginsState, pholix_ui::Taps)>,
        ) -> El {
            state.0.view(&pholix_ui::Theme::new(true, &state.1))
        }
        let state = (
            PluginsState {
                entries: state.entries.clone(),
                crashes: state.crashes.clone(),
                cursor: state.cursor,
                note: state.note.clone(),
                detail_open: state.detail_open,
            },
            pholix_ui::Taps::new(),
        );
        let mut rt = rune::Runtime::new(state, view, (960.0, 600.0), rune::Env::new(true, 2.0));
        rt.frame(0.0);
        (
            rt.find("plugin-detail").is_some(),
            rt.find("plugin-source").is_some(),
        )
    }

    #[test]
    fn detail_row_hides_source_url_until_expanded_and_resets_on_selection() {
        let mut state = PluginsState::new(
            vec![entry(true, true, 2048), entry(false, false, 0)],
            vec![],
        );
        assert_eq!(
            state.selected().unwrap().title(),
            "示例",
            "行标题不带内部 key"
        );
        assert_eq!(render(&state), (true, false), "默认收起来源地址");
        assert!(state.toggle_detail());
        assert!(state.detail_open());
        assert_eq!(render(&state), (true, true));
        assert!(state.move_down());
        assert!(!state.detail_open(), "换插件后详情自动收起");
        assert_eq!(render(&state), (true, false));
    }

    #[test]
    fn clearing_marks_the_selected_entry_uncached() {
        let mut state =
            PluginsState::new(vec![entry(true, true, 10), entry(true, false, 20)], vec![]);
        assert!(state.move_down());
        assert_eq!(state.selection_key().as_deref(), Some("plugin-1"));
        state.mark_cleared();
        assert_eq!(
            state.selected().unwrap().status(),
            pholix_ui::t!("plugins.uncached")
        );
        assert_eq!(state.note, pholix_ui::t!("plugins.cleared"));
    }
}

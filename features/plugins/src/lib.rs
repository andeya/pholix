//! `plugins` 页面：列出 type 3 JS 插件站点及磁盘缓存状态，供用户清理后重新下载。

use pholix_ui::ListCursor;
use rune::{El, col, row, text};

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

    fn title(&self) -> String {
        if self.key.is_empty() || self.key == self.name {
            self.name.clone()
        } else {
            format!("{} · {}", self.name, self.key)
        }
    }
}

/// 插件管理页状态。
#[derive(Debug)]
pub struct PluginsState {
    entries: Vec<PluginEntry>,
    crashes: Vec<String>,
    cursor: ListCursor,
    note: String,
}

/// 崩溃日志首列是 Unix 秒：显示成本地 `MM-DD HH:MM`，再交给 [`soft_wrap`] 断行。
fn humanize_crash(line: &str) -> String {
    let Some((raw_ts, rest)) = line.split_once(' ') else {
        return soft_wrap(line);
    };
    let Ok(secs) = raw_ts.parse::<i64>() else {
        return soft_wrap(line);
    };
    chrono::DateTime::from_timestamp(secs, 0).map_or_else(
        || soft_wrap(line),
        |utc| {
            soft_wrap(&format!(
                "{} {}",
                utc.with_timezone(&chrono::Local).format("%m-%d %H:%M"),
                rest
            ))
        },
    )
}

/// 插件崩溃日志里的 URL/堆栈没有空格；每 16 个非空白字符插入零宽断行点，避免撑破面板。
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
        let cursor = ListCursor::new(entries.len());
        Self {
            entries,
            crashes,
            cursor,
            note: String::new(),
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
        self.cursor.move_next()
    }

    pub fn move_up(&mut self) -> bool {
        self.cursor.move_prev()
    }

    pub fn select(&mut self, index: usize) -> bool {
        self.cursor.select(index)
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
        let mut body = col().w_full().gap(2.0);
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
        for (row, entry) in self.entries.iter().enumerate() {
            body = body.child(pholix_ui::setting_row(
                &entry.title(),
                &entry.status(),
                row == index,
                format!("plugin-{row}"),
                theme,
                pholix_ui::Tap::Plugin(row),
            ));
        }
        if let Some(entry) = self.selected() {
            body = body.child(
                text(pholix_ui::tf!("plugins.source", ("url", &entry.api)))
                    .key("plugin-source")
                    .w_full()
                    .wrap()
                    .font(pholix_ui::tv::label_style())
                    .color(pal.ink_muted),
            );
        }
        if !self.entries.is_empty() {
            body = body.child(row().w_full().justify_center().child(pholix_ui::tap_button(
                pholix_ui::t!("plugins.clear"),
                "plugin-clear".to_owned(),
                theme,
                pholix_ui::Tap::PluginClear,
            )));
        }
        if !self.crashes.is_empty() {
            body = body.child(
                text(pholix_ui::t!("plugins.crashes"))
                    .key("plugin-crashes-title")
                    .font(pholix_ui::tv::label_style())
                    .color(pal.ink_muted),
            );
            for (row, line) in self.crashes.iter().enumerate() {
                body = body.child(
                    text(humanize_crash(line))
                        .key(format!("plugin-crash-{row}"))
                        .w_full()
                        .wrap()
                        .font(pholix_ui::tv::label_style())
                        .color(pal.ink_muted),
                );
            }
        }
        if pholix_ui::responsive::show_shortcuts() {
            body = body.child(
                text(pholix_ui::t!("plugins.help"))
                    .key("plugins-help")
                    .w_full()
                    .wrap()
                    .font(pholix_ui::tv::label_style())
                    .color(pal.ink_muted),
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

fn format_size(bytes: u64) -> String {
    if bytes >= 1024 * 1024 {
        format!("{:.1} MiB", bytes as f64 / (1024.0 * 1024.0))
    } else if bytes >= 1024 {
        format!("{:.1} KiB", bytes as f64 / 1024.0)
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
            pholix_ui::tf!("plugins.cached", ("size", &"2.0 KiB"))
        );
        assert_eq!(
            entry(true, false, 300).status(),
            pholix_ui::tf!("plugins.stale", ("size", &"300 B"))
        );
    }

    #[test]
    fn crash_lines_show_local_time_and_break_long_urls() {
        let human = humanize_crash("1798298736 https://example.com/aaaa/bbbb");
        assert!(
            human
                .replace('\u{200B}', "")
                .contains("https://example.com/aaaa/bbbb"),
            "原文保留，只插入断行点"
        );
        assert!(!human.starts_with("1798298736"), "Unix 秒不再直接展示");
        assert!(human.contains('\u{200B}'), "长 URL 需要零宽断行点才能换行");
        let raw = humanize_crash("not-a-timestamp https://example.com/x");
        assert!(raw.starts_with("not-a-timestamp"));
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

//! 收藏/历史与节目单页面的状态机与渲染。
//!
//! 数据来源统一走 `pholix_store`；页面之间不互相持有引用。

use super::*;

/// 观看进度 0..1；没有总时长或还没开始看时为 0（不画进度条）。
pub(crate) fn history_progress(record: &pholix_store::model::HistoryRecord) -> f32 {
    if record.duration <= 0 || record.position <= 0 {
        return 0.0;
    }
    (record.position as f32 / record.duration as f32).clamp(0.0, 1.0)
}

/// 续播卡片副标题：剧集名 + 剩余时长；都缺失时退回已看时长。
pub(crate) fn history_subtitle(record: &pholix_store::model::HistoryRecord) -> String {
    let episode = record
        .episode_name
        .as_deref()
        .map(str::trim)
        .filter(|name| !name.is_empty());
    let remaining = (record.duration > 0 && record.position > 0).then(|| {
        let minutes = (record.duration - record.position).max(0) / 60_000;
        if minutes <= 0 {
            pholix_ui::t!("history.remaining_less").to_owned()
        } else {
            pholix_ui::tf!("history.remaining", ("minutes", &minutes.to_string()))
        }
    });
    let parts: Vec<&str> = episode.into_iter().chain(remaining.as_deref()).collect();
    if parts.is_empty() {
        format_seconds(record.position / 1000)
    } else {
        parts.join(" · ")
    }
}

/// 历史/收藏的时间分组粒度。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(crate) enum LibraryGroup {
    /// 按天（本地时区）。
    #[default]
    Day,
    /// 按月（本地时区）。
    Month,
}

/// 历史/收藏页共用的筛选、排序与分组状态。
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct LibraryFilter {
    /// 模糊搜索词：按空白拆成多个 token，全部命中片名/年份/类别/来源等字段才算匹配。
    pub(crate) query: TextEdit,
    /// 倒序（最新在前）；`false` 为正序（最早在前）。
    pub(crate) sort_desc: bool,
    /// 分组粒度：按天或按月。
    pub(crate) group: LibraryGroup,
}

impl Default for LibraryFilter {
    fn default() -> Self {
        Self {
            query: TextEdit::default(),
            sort_desc: true,
            group: LibraryGroup::Day,
        }
    }
}

impl LibraryFilter {
    /// 从应用配置恢复分组与排序偏好（搜索词不跨会话保留）。
    pub(crate) fn from_settings(settings: &Settings) -> Self {
        Self {
            query: TextEdit::default(),
            sort_desc: settings.library_sort_desc,
            group: if settings.library_group_month {
                LibraryGroup::Month
            } else {
                LibraryGroup::Day
            },
        }
    }

    /// 是否按月分组。
    pub(crate) fn group_month(&self) -> bool {
        self.group == LibraryGroup::Month
    }

    /// 查询词按空白拆 token（已转小写）；空查询返回 `None`，调用方跳过字段构造。
    fn query_tokens(&self) -> Option<Vec<String>> {
        let query = self.query.text.trim().to_lowercase();
        if query.is_empty() {
            return None;
        }
        Some(query.split_whitespace().map(str::to_owned).collect())
    }

    /// 大小写不敏感，每个 token 都要落在某个字段里。
    fn matches_tokens(tokens: &[String], fields: &[String]) -> bool {
        let values: Vec<String> = fields
            .iter()
            .map(|field| field.trim().to_lowercase())
            .filter(|field| !field.is_empty())
            .collect();
        tokens
            .iter()
            .all(|token| values.iter().any(|value| value.contains(token)))
    }

    /// 查询词按空白拆 token，大小写不敏感，每个 token 都要落在某个字段里。
    #[cfg(test)]
    fn matches(&self, fields: &[String]) -> bool {
        self.query_tokens()
            .is_none_or(|tokens| Self::matches_tokens(&tokens, fields))
    }
}

/// 本地时区相对 UTC 的偏移（毫秒）；未知时为 0（按 UTC）。
fn local_offset_ms(millis: i64) -> i64 {
    #[cfg(target_arch = "wasm32")]
    {
        let date = js_sys::Date::new(&wasm_bindgen::JsValue::from_f64(millis as f64));
        // getTimezoneOffset 返回「UTC 减本地」的分钟数（东八区为 -480）。
        -(date.get_timezone_offset() as i64) * 60_000
    }
    #[cfg(not(target_arch = "wasm32"))]
    {
        use chrono::{Offset as _, TimeZone};
        chrono::DateTime::from_timestamp_millis(millis).map_or(0, |utc| {
            i64::from(
                chrono::Local
                    .offset_from_utc_datetime(&utc.naive_utc())
                    .fix()
                    .local_minus_utc(),
            ) * 1000
        })
    }
}

/// 本地时间的年月日时分。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct LocalTime {
    year: i64,
    month: u32,
    day: u32,
    hour: u32,
    minute: u32,
}

/// 公历日期换算（Howard Hinnant 的 civil_from_days）：`days` 为 1970-01-01 起的天数。
fn civil_from_days(days: i64) -> (i64, u32, u32) {
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let year = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    (
        if month <= 2 { year + 1 } else { year },
        month as u32,
        day as u32,
    )
}

fn local_time(millis: i64) -> LocalTime {
    let local = millis + local_offset_ms(millis);
    let days = local.div_euclid(86_400_000);
    let rest = local.rem_euclid(86_400_000);
    let (year, month, day) = civil_from_days(days);
    LocalTime {
        year,
        month,
        day,
        hour: (rest / 3_600_000) as u32,
        minute: ((rest % 3_600_000) / 60_000) as u32,
    }
}

/// 本地日期序号（天）：按天分组的键。
fn local_day(millis: i64) -> i64 {
    (millis + local_offset_ms(millis)).div_euclid(86_400_000)
}

/// 按月分组的键（年 * 12 + 月 - 1）。
fn local_month(millis: i64) -> i64 {
    let time = local_time(millis);
    time.year * 12 + i64::from(time.month - 1)
}

/// 分组标题：按天显示今天/昨天/日期，按月显示年月。
pub(crate) fn library_group_label(millis: i64, group: LibraryGroup, now_ms: i64) -> String {
    match group {
        LibraryGroup::Day => {
            let day = local_day(millis);
            let today = local_day(now_ms);
            if day == today {
                return pholix_ui::t!("library.today").to_owned();
            }
            if day == today - 1 {
                return pholix_ui::t!("library.yesterday").to_owned();
            }
            let time = local_time(millis);
            pholix_ui::tf!(
                "library.day_label",
                ("year", &time.year.to_string()),
                ("month", &time.month.to_string()),
                ("day", &time.day.to_string())
            )
        }
        LibraryGroup::Month => {
            let time = local_time(millis);
            pholix_ui::tf!(
                "library.month_label",
                ("year", &time.year.to_string()),
                ("month", &time.month.to_string())
            )
        }
    }
}

/// 卡片上的记录时间：同年省略年份（`12-28 14:30`），跨年补年份；没有时间返回空串。
pub(crate) fn library_time_label(millis: i64, now_ms: i64) -> String {
    if millis <= 0 {
        return String::new();
    }
    let time = local_time(millis);
    let now = local_time(now_ms);
    if time.year == now.year {
        format!(
            "{:02}-{:02} {:02}:{:02}",
            time.month, time.day, time.hour, time.minute
        )
    } else {
        format!(
            "{:04}-{:02}-{:02} {:02}:{:02}",
            time.year, time.month, time.day, time.hour, time.minute
        )
    }
}

/// 把已排好序的可见位置切成连续分组（同一天/同一月的相邻项归为一组）。
fn library_groups(
    positions: &[usize],
    time_of: impl Fn(usize) -> i64,
    group: LibraryGroup,
) -> Vec<Vec<usize>> {
    let key_of = |millis: i64| match group {
        LibraryGroup::Day => local_day(millis),
        LibraryGroup::Month => local_month(millis),
    };
    let mut groups: Vec<Vec<usize>> = Vec::new();
    let mut current = None;
    for &position in positions {
        let key = key_of(time_of(position));
        if current != Some(key) {
            groups.push(Vec::new());
            current = Some(key);
        }
        if let Some(last) = groups.last_mut() {
            last.push(position);
        }
    }
    groups
}

/// 过滤并按时间排序后的可见下标（稳定排序，时间相同保持原顺序）。
///
/// 空查询不构造搜索字段；记录本来就按目标方向排好时跳过排序，避免每帧重复
/// 过滤/排序整份记录。
fn library_order<T>(
    records: &[T],
    filter: &LibraryFilter,
    time_of: impl Fn(&T) -> i64,
    fields_of: impl Fn(&T) -> Vec<String>,
) -> Vec<usize> {
    let tokens = filter.query_tokens();
    let mut indices: Vec<usize> = records
        .iter()
        .enumerate()
        .filter(|(_, record)| {
            tokens
                .as_ref()
                .is_none_or(|tokens| LibraryFilter::matches_tokens(tokens, &fields_of(record)))
        })
        .map(|(index, _)| index)
        .collect();
    let in_order = |indices: &[usize]| {
        indices.windows(2).all(|pair| {
            let (left, right) = (time_of(&records[pair[0]]), time_of(&records[pair[1]]));
            if filter.sort_desc {
                left >= right
            } else {
                left <= right
            }
        })
    };
    if !in_order(&indices) {
        indices.sort_by(|&a, &b| {
            let (left, right) = (time_of(&records[a]), time_of(&records[b]));
            if filter.sort_desc {
                right.cmp(&left)
            } else {
                left.cmp(&right)
            }
        });
    }
    indices
}

/// 历史记录参与模糊搜索的字段：片名、剧集、年份、类别、备注与内容源站点名。
fn history_fields(record: &pholix_store::model::HistoryRecord, sites: &[Site]) -> Vec<String> {
    let site = record
        .site_key
        .as_deref()
        .and_then(|key| sites.iter().find(|site| site.key == key))
        .map(|site| site.name.clone())
        .unwrap_or_default();
    vec![
        record.vod_name.clone().unwrap_or_default(),
        record.episode_name.clone().unwrap_or_default(),
        record.vod_year.clone().unwrap_or_default(),
        record.type_name.clone().unwrap_or_default(),
        record.vod_remarks.clone().unwrap_or_default(),
        site,
    ]
}

/// 收藏记录参与模糊搜索的字段：片名、年份、类别与内容源站点名。
fn favorite_fields(record: &pholix_store::model::KeepRecord) -> Vec<String> {
    vec![
        record.vod_name.clone().unwrap_or_default(),
        record.vod_year.clone().unwrap_or_default(),
        record.type_name.clone().unwrap_or_default(),
        record.site_name.clone().unwrap_or_default(),
    ]
}

impl HistoryState {
    pub(crate) fn new(records: Vec<pholix_store::model::HistoryRecord>, sites: Vec<Site>) -> Self {
        let cursor = pholix_ui::ListCursor::new(records.len());
        let covers = vec![None; records.len()];
        Self {
            records,
            sites,
            covers,
            cursor,
            filter: LibraryFilter::default(),
            delete_pending: None,
            clear_armed: false,
            undo: None,
        }
    }

    /// 封面按记录原下标存放（筛选排序只改可见顺序）。
    pub(crate) fn set_cover(&mut self, index: usize, cover: rune::Image) -> bool {
        let Some(slot) = self.covers.get_mut(index) else {
            return false;
        };
        *slot = Some(cover);
        true
    }

    /// 当前筛选与排序下的可见记录下标。
    fn visible(&self) -> Vec<usize> {
        library_order(
            &self.records,
            &self.filter,
            |record| record.create_time,
            |record| history_fields(record, &self.sites),
        )
    }

    /// 光标在可见列表里的位置；筛选后越界时为 `None`。
    pub(crate) fn selected_position(&self) -> Option<usize> {
        let len = self.visible().len();
        (self.cursor.index() < len).then_some(self.cursor.index())
    }

    pub(crate) fn move_down(&mut self) -> bool {
        let len = self.visible().len();
        self.cursor.reset(len);
        self.cursor.move_next()
    }

    pub(crate) fn move_up(&mut self) -> bool {
        let len = self.visible().len();
        self.cursor.reset(len);
        self.cursor.move_prev()
    }

    pub(crate) fn selected(&self) -> Option<&pholix_store::model::HistoryRecord> {
        let visible = self.visible();
        visible
            .get(self.cursor.index())
            .and_then(|&index| self.records.get(index))
    }

    pub(crate) fn selection_key(&self) -> Option<String> {
        self.selected_position()
            .map(|position| format!("history-{position}"))
    }

    /// 选中可见列表里的第 `position` 项。
    pub(crate) fn select(&mut self, position: usize) -> bool {
        let len = self.visible().len();
        self.cursor.reset(len);
        self.cursor.select(position)
    }

    /// 清空搜索词并把光标移回第一项；本来就没有搜索词时返回 `false`。
    pub(crate) fn clear_query(&mut self) -> bool {
        if self.filter.query.text.is_empty() {
            return false;
        }
        self.filter.query.text.clear();
        self.cursor.reset(self.visible().len());
        let _ = self.cursor.select(0);
        true
    }

    /// 切换倒序/正序，保持当前选中的记录不变。
    pub(crate) fn toggle_sort(&mut self) -> bool {
        let selected = self.selected().map(|record| record.key.clone());
        self.filter.sort_desc = !self.filter.sort_desc;
        self.reselect(selected.as_deref());
        self.clear_armed = false;
        true
    }

    /// 切换按天/按月分组。
    pub(crate) fn toggle_group(&mut self) -> bool {
        self.filter.group = match self.filter.group {
            LibraryGroup::Day => LibraryGroup::Month,
            LibraryGroup::Month => LibraryGroup::Day,
        };
        self.clear_armed = false;
        true
    }

    fn reselect(&mut self, key: Option<&str>) {
        let visible = self.visible();
        self.cursor.reset(visible.len());
        if let Some(key) = key
            && let Some(position) = visible
                .iter()
                .position(|&index| self.records[index].key == key)
        {
            let _ = self.cursor.select(position);
        }
    }

    /// 删除可见列表第 `position` 项并返回被删记录与原记录下标；光标落在原位。
    pub(crate) fn remove_at(
        &mut self,
        position: usize,
    ) -> Option<(pholix_store::model::HistoryRecord, usize)> {
        let visible = self.visible();
        let index = *visible.get(position)?;
        let record = self.records.remove(index);
        if index < self.covers.len() {
            self.covers.remove(index);
        }
        let len = self.visible().len();
        self.cursor.reset(len);
        if len > 0 {
            let _ = self.cursor.select(position.min(len - 1));
        }
        self.delete_pending = None;
        self.clear_armed = false;
        Some((record, index))
    }

    /// 撤销删除：把记录插回原下标并重新选中它。
    pub(crate) fn restore(&mut self, record: pholix_store::model::HistoryRecord, index: usize) {
        let key = record.key.clone();
        let index = index.min(self.records.len());
        self.records.insert(index, record);
        self.covers.insert(index.min(self.covers.len()), None);
        self.reselect(Some(&key));
        self.delete_pending = None;
        self.clear_armed = false;
    }

    /// 删除当前项并返回其 key（测试辅助）。
    #[cfg(test)]
    pub(crate) fn remove_selected(&mut self) -> Option<String> {
        let position = self.selected_position()?;
        self.remove_at(position).map(|(record, _)| record.key)
    }

    /// 历史页：`sites` 已存进状态，用来解析内容源标签与参与搜索。
    /// 历史以作品为粒度，不区分线路；同作品换线路/来源仍是同一条续播记录。
    pub(crate) fn view(&self, theme: &pholix_ui::Theme) -> El {
        if self.records.is_empty() {
            let empty = pholix_ui::empty_state(
                pholix_ui::EmptyState {
                    key: "history-empty",
                    icon: "▶",
                    title: pholix_ui::t!("history.empty_title"),
                    description: pholix_ui::t!("history.empty_desc"),
                    hint: pholix_ui::t!("history.empty"),
                    danger: false,
                },
                Vec::new(),
                theme,
            );
            let body = if let Some(undo) = &self.undo {
                col()
                    .key("history-empty-wrap")
                    .w_full()
                    .gap(16.0)
                    .child(library_undo_bar(history_undo_message(undo), theme))
                    .child(empty)
            } else {
                empty
            };
            return pholix_ui::tab_page(pholix_ui::t!("history.title"), theme, body);
        }
        let pal = theme.tv();
        let clear_label = if self.clear_armed {
            pholix_ui::t!("library.clear_confirm")
        } else {
            pholix_ui::t!("settings.clear_history")
        };
        let clear_icon = pholix_ui::icons::trash(
            18.0,
            if self.clear_armed {
                Color::WHITE
            } else {
                pal.danger
            },
        );
        let clear = pholix_ui::tap_icon_button_danger(
            clear_label,
            clear_icon,
            "history-clear".to_owned(),
            theme,
            pholix_ui::Tap::HistoryClear,
            self.clear_armed,
        );
        let mut body = col().key("history").gap(16.0);
        if let Some(undo) = &self.undo {
            body = body.child(library_undo_bar(history_undo_message(undo), theme));
        }
        body = body.child(library_toolbar(
            "history",
            &self.filter,
            theme,
            history_query,
            clear,
        ));
        let visible = self.visible();
        if visible.is_empty() {
            body = body.child(library_no_match("history", theme));
        } else {
            let now = now_millis();
            let selected = (self.cursor.index() < visible.len()).then_some(self.cursor.index());
            // 手机历史页一张卡占满内容宽；桌面用默认 300pt 横排。
            let card_width = pholix_ui::responsive::current().uses_bottom_nav().then(|| {
                rune::memo::window_size().map_or(358.0, |(width, _)| {
                    (width - 2.0 * pholix_ui::tv::PAGE_PAD_COMPACT).max(160.0)
                })
            });
            let positions: Vec<usize> = (0..visible.len()).collect();
            let groups = library_groups(
                &positions,
                |position| self.records[visible[position]].create_time,
                self.filter.group,
            );
            for (group_index, positions) in groups.iter().enumerate() {
                let first = self.records[visible[positions[0]]].create_time;
                let label = library_group_label(first, self.filter.group, now);
                body = body.child(library_group_header(
                    format!("history-group-{group_index}"),
                    &label,
                    positions.len(),
                    theme,
                ));
                let cards: Vec<El> = positions
                    .iter()
                    .map(|&position| {
                        let index = visible[position];
                        let record = &self.records[index];
                        let name = record
                            .vod_name
                            .as_deref()
                            .unwrap_or(pholix_ui::t!("history.unknown"));
                        let subtitle = history_subtitle(record);
                        let site = record
                            .site_key
                            .as_deref()
                            .and_then(|key| self.sites.iter().find(|site| site.key == key))
                            .map(|site| site.name.as_str());
                        let time_label = library_time_label(record.create_time, now);
                        pholix_ui::resume_card(
                            pholix_ui::ResumeCard {
                                title: name,
                                subtitle: &subtitle,
                                progress: history_progress(record),
                                cover: self.covers.get(index).and_then(Option::as_ref),
                                site,
                                time: (!time_label.is_empty()).then_some(time_label.as_str()),
                                width: card_width,
                                delete: Some(pholix_ui::CardAction {
                                    tap: pholix_ui::Tap::HistoryDeleteAt(position),
                                    label: pholix_ui::t!("library.delete_item"),
                                }),
                            },
                            selected == Some(position),
                            format!("history-{position}"),
                            theme,
                            pholix_ui::Tap::History(position),
                            // 历史页这一版卡片与角标同一动作：续播。首页卡片才区分「详情 / 续播」。
                            pholix_ui::Tap::History(position),
                        )
                    })
                    .collect();
                body = body.child(row().w_full().flex_wrap().gap(16.0).children(cards));
            }
        }
        if pholix_ui::responsive::show_shortcuts() {
            body = body.child(
                text(pholix_ui::t!("history.help"))
                    .key("history-help")
                    .w_full()
                    .wrap()
                    .font(pholix_ui::tv::label_style())
                    .color(pal.ink_faint),
            );
        }
        pholix_ui::tab_page(pholix_ui::t!("history.title"), theme, body)
    }
}

impl FavoritesState {
    pub(crate) fn new(records: Vec<pholix_store::model::KeepRecord>) -> Self {
        let cursor = pholix_ui::ListCursor::new(records.len());
        let covers = vec![None; records.len()];
        Self {
            records,
            covers,
            cursor,
            filter: LibraryFilter::default(),
            delete_pending: None,
            clear_armed: false,
            undo: None,
        }
    }

    pub(crate) fn set_cover(&mut self, index: usize, cover: rune::Image) -> bool {
        let Some(slot) = self.covers.get_mut(index) else {
            return false;
        };
        *slot = Some(cover);
        true
    }

    fn visible(&self) -> Vec<usize> {
        library_order(
            &self.records,
            &self.filter,
            |record| record.create_time,
            favorite_fields,
        )
    }

    pub(crate) fn selected_position(&self) -> Option<usize> {
        let len = self.visible().len();
        (self.cursor.index() < len).then_some(self.cursor.index())
    }

    pub(crate) fn selection_key(&self) -> Option<String> {
        self.selected_position()
            .map(|position| format!("favorite-{position}"))
    }

    pub(crate) fn move_down(&mut self) -> bool {
        let len = self.visible().len();
        self.cursor.reset(len);
        self.cursor.move_next()
    }

    pub(crate) fn move_up(&mut self) -> bool {
        let len = self.visible().len();
        self.cursor.reset(len);
        self.cursor.move_prev()
    }

    pub(crate) fn selected(&self) -> Option<&pholix_store::model::KeepRecord> {
        let visible = self.visible();
        visible
            .get(self.cursor.index())
            .and_then(|&index| self.records.get(index))
    }

    pub(crate) fn select(&mut self, position: usize) -> bool {
        let len = self.visible().len();
        self.cursor.reset(len);
        self.cursor.select(position)
    }

    pub(crate) fn clear_query(&mut self) -> bool {
        if self.filter.query.text.is_empty() {
            return false;
        }
        self.filter.query.text.clear();
        self.cursor.reset(self.visible().len());
        let _ = self.cursor.select(0);
        true
    }

    pub(crate) fn toggle_sort(&mut self) -> bool {
        let selected = self.selected().map(|record| record.key.clone());
        self.filter.sort_desc = !self.filter.sort_desc;
        self.reselect(selected.as_deref());
        self.clear_armed = false;
        true
    }

    pub(crate) fn toggle_group(&mut self) -> bool {
        self.filter.group = match self.filter.group {
            LibraryGroup::Day => LibraryGroup::Month,
            LibraryGroup::Month => LibraryGroup::Day,
        };
        self.clear_armed = false;
        true
    }

    fn reselect(&mut self, key: Option<&str>) {
        let visible = self.visible();
        self.cursor.reset(visible.len());
        if let Some(key) = key
            && let Some(position) = visible
                .iter()
                .position(|&index| self.records[index].key == key)
        {
            let _ = self.cursor.select(position);
        }
    }

    /// 删除可见列表第 `position` 项并返回被删记录与原记录下标；光标落在原位。
    pub(crate) fn remove_at(
        &mut self,
        position: usize,
    ) -> Option<(pholix_store::model::KeepRecord, usize)> {
        let visible = self.visible();
        let index = *visible.get(position)?;
        let record = self.records.remove(index);
        if index < self.covers.len() {
            self.covers.remove(index);
        }
        let len = self.visible().len();
        self.cursor.reset(len);
        if len > 0 {
            let _ = self.cursor.select(position.min(len - 1));
        }
        self.delete_pending = None;
        self.clear_armed = false;
        Some((record, index))
    }

    /// 撤销删除：把记录插回原下标并重新选中它。
    pub(crate) fn restore(&mut self, record: pholix_store::model::KeepRecord, index: usize) {
        let key = record.key.clone();
        let index = index.min(self.records.len());
        self.records.insert(index, record);
        self.covers.insert(index.min(self.covers.len()), None);
        self.reselect(Some(&key));
        self.delete_pending = None;
        self.clear_armed = false;
    }

    pub(crate) fn view(&self, theme: &pholix_ui::Theme) -> El {
        if self.records.is_empty() {
            let empty = pholix_ui::empty_state(
                pholix_ui::EmptyState {
                    key: "favorites-empty",
                    icon: "★",
                    title: pholix_ui::t!("favorites.empty_title"),
                    description: pholix_ui::t!("favorites.empty_desc"),
                    hint: pholix_ui::t!("favorites.empty"),
                    danger: false,
                },
                Vec::new(),
                theme,
            );
            let body = if let Some(undo) = &self.undo {
                col()
                    .key("favorites-empty-wrap")
                    .w_full()
                    .gap(16.0)
                    .child(library_undo_bar(favorite_undo_message(undo), theme))
                    .child(empty)
            } else {
                empty
            };
            return pholix_ui::tab_page(pholix_ui::t!("favorites.title"), theme, body);
        }
        let pal = theme.tv();
        let clear_label = if self.clear_armed {
            pholix_ui::t!("library.clear_confirm")
        } else {
            pholix_ui::t!("settings.clear_favorites")
        };
        let clear_icon = pholix_ui::icons::trash(
            18.0,
            if self.clear_armed {
                Color::WHITE
            } else {
                pal.danger
            },
        );
        let clear = pholix_ui::tap_icon_button_danger(
            clear_label,
            clear_icon,
            "favorites-clear".to_owned(),
            theme,
            pholix_ui::Tap::FavoriteClear,
            self.clear_armed,
        );
        let mut body = col().key("favorites").gap(16.0);
        if let Some(undo) = &self.undo {
            body = body.child(library_undo_bar(favorite_undo_message(undo), theme));
        }
        body = body.child(library_toolbar(
            "favorites",
            &self.filter,
            theme,
            favorites_query,
            clear,
        ));
        let visible = self.visible();
        if visible.is_empty() {
            body = body.child(library_no_match("favorites", theme));
        } else {
            let now = now_millis();
            let selected = (self.cursor.index() < visible.len()).then_some(self.cursor.index());
            let columns = pholix_ui::responsive::current_columns();
            let positions: Vec<usize> = (0..visible.len()).collect();
            let groups = library_groups(
                &positions,
                |position| self.records[visible[position]].create_time,
                self.filter.group,
            );
            for (group_index, positions) in groups.iter().enumerate() {
                let first = self.records[visible[positions[0]]].create_time;
                let label = library_group_label(first, self.filter.group, now);
                body = body.child(library_group_header(
                    format!("favorites-group-{group_index}"),
                    &label,
                    positions.len(),
                    theme,
                ));
                let cards: Vec<El> = positions
                    .iter()
                    .map(|&position| {
                        let index = visible[position];
                        let record = &self.records[index];
                        let name = record
                            .vod_name
                            .as_deref()
                            .unwrap_or(pholix_ui::t!("history.unknown"));
                        let time_label = library_time_label(record.create_time, now);
                        pholix_ui::vod_card(
                            pholix_ui::PosterCard {
                                title: name,
                                remark: None,
                                year: record.vod_year.as_deref(),
                                site: record.site_name.as_deref(),
                                time: (!time_label.is_empty()).then_some(time_label.as_str()),
                                cover: self.covers.get(index).and_then(Option::as_ref),
                                delete: Some(pholix_ui::CardAction {
                                    tap: pholix_ui::Tap::FavoriteDeleteAt(position),
                                    label: pholix_ui::t!("library.delete_item"),
                                }),
                                favorite: None,
                                favorite_tap: None,
                                long_press: None,
                                play_tap: Some(pholix_ui::Tap::CardPlay(position)),
                            },
                            selected == Some(position),
                            format!("favorite-{position}"),
                            theme,
                            pholix_ui::Tap::Favorite(position),
                        )
                    })
                    .collect();
                body = body.child(pholix_ui::poster_grid(cards, columns));
            }
        }
        if pholix_ui::responsive::show_shortcuts() {
            body = body.child(
                text(pholix_ui::t!("favorites.help"))
                    .key("favorites-help")
                    .w_full()
                    .wrap()
                    .font(pholix_ui::tv::label_style())
                    .color(pal.ink_faint),
            );
        }
        pholix_ui::tab_page(pholix_ui::t!("favorites.title"), theme, body)
    }
}

/// 历史页搜索框绑定的查询词。
fn history_query(state: &mut AppState) -> Option<&mut TextEdit> {
    state
        .history_state
        .as_mut()
        .map(|history| &mut history.filter.query)
}

/// 收藏页搜索框绑定的查询词。
fn favorites_query(state: &mut AppState) -> Option<&mut TextEdit> {
    state
        .favorites_state
        .as_mut()
        .map(|favorites| &mut favorites.filter.query)
}

/// 搜索框聚焦时上下键移动可见列表的选中项。
fn library_move_selection(state: &mut AppState, down: bool) -> bool {
    match state.screen {
        Screen::History => state.history_state.as_mut().is_some_and(|history| {
            if down {
                history.move_down()
            } else {
                history.move_up()
            }
        }),
        Screen::Favorites => state.favorites_state.as_mut().is_some_and(|favorites| {
            if down {
                favorites.move_down()
            } else {
                favorites.move_up()
            }
        }),
        _ => false,
    }
}

/// 搜索框里的 Esc：先清空搜索词，再按一次才退出页面。
fn library_clear_query(state: &mut AppState) -> bool {
    match state.screen {
        Screen::History => state
            .history_state
            .as_mut()
            .is_some_and(HistoryState::clear_query),
        Screen::Favorites => state
            .favorites_state
            .as_mut()
            .is_some_and(FavoritesState::clear_query),
        _ => false,
    }
}

/// 历史/收藏顶部工具条：搜索框 + 分组切换 + 正倒序切换 + 清空全部（二次确认）。
fn library_toolbar(
    page: &str,
    filter: &LibraryFilter,
    theme: &pholix_ui::Theme,
    access: fn(&mut AppState) -> Option<&mut TextEdit>,
    clear: El,
) -> El {
    let pal = theme.tv();
    let search = pholix_ui::field_box_state(
        text_input(&filter.query, pholix_ui::tv::caption_style().lh(24.0))
            .key(format!("{page}-search"))
            .single_line()
            .w_full()
            .label(pholix_ui::t!("library.search_placeholder"))
            .color(pal.ink)
            .placeholder(pholix_ui::t!("library.search_placeholder"), pal.ink_faint)
            .on_edit_opt(access)
            .on_input_key(
                |state: &mut AppState, event: &KeyEvent, _tx: &mut Tx| match event.key {
                    Key::Down => library_move_selection(state, true),
                    Key::Up => library_move_selection(state, false),
                    Key::Escape => library_clear_query(state),
                    _ => false,
                },
            )
            .on_submit(|state: &mut AppState, _tx: &mut Tx| {
                state.activate();
            }),
        theme,
        false,
    );
    let search_slot = row().grow(1.0).min_w(0.0).child(search);
    let group_label = match filter.group {
        LibraryGroup::Day => pholix_ui::t!("library.group_day"),
        LibraryGroup::Month => pholix_ui::t!("library.group_month"),
    };
    let sort_label = if filter.sort_desc {
        pholix_ui::t!("library.sort_desc")
    } else {
        pholix_ui::t!("library.sort_asc")
    };
    let mut controls = row().gap(8.0).items_center();
    if !filter.query.text.is_empty() {
        controls = controls.child(pholix_ui::tap_button(
            pholix_ui::t!("library.clear_search"),
            format!("{page}-clear-query"),
            theme,
            pholix_ui::Tap::LibraryClearQuery,
        ));
    }
    controls = controls
        .child(pholix_ui::tap_button(
            group_label,
            format!("{page}-group"),
            theme,
            pholix_ui::Tap::LibraryGroup,
        ))
        .child(pholix_ui::tap_button(
            sort_label,
            format!("{page}-sort"),
            theme,
            pholix_ui::Tap::LibrarySort,
        ));
    if pholix_ui::responsive::current().uses_bottom_nav() {
        col()
            .key(format!("{page}-toolbar"))
            .w_full()
            .max_w(760.0)
            .gap(8.0)
            .child(search_slot.w_full())
            .child(
                row()
                    .w_full()
                    .gap(8.0)
                    .items_center()
                    .child(controls.grow(1.0))
                    .child(clear),
            )
    } else {
        row()
            .key(format!("{page}-toolbar"))
            .w_full()
            .max_w(760.0)
            .gap(8.0)
            .items_center()
            .child(search_slot.min_w(220.0))
            .child(controls)
            .child(clear)
    }
}

/// 历史/收藏的日期分组标题：标题 + 细分隔线 + 数量。
fn library_group_header(key: String, label: &str, count: usize, theme: &pholix_ui::Theme) -> El {
    let pal = theme.tv();
    row()
        .key(key)
        .w_full()
        .items_center()
        .gap(12.0)
        .pt(8.0)
        .child(
            text(label.to_owned())
                .font(pholix_ui::tv::group_style())
                .color(pal.ink_muted)
                .max_lines(1),
        )
        .child(el().grow(1.0).h(1.0).fill(pal.hairline))
        .child(
            text(count.to_string())
                .font(pholix_ui::tv::badge_style())
                .color(pal.ink_faint),
        )
}

/// 搜索词没有命中任何记录时的提示与「清除搜索」按钮。
fn library_no_match(page: &str, theme: &pholix_ui::Theme) -> El {
    let pal = theme.tv();
    col()
        .key(format!("{page}-no-match"))
        .w_full()
        .items_center()
        .gap(12.0)
        .py(32.0)
        .child(
            text(pholix_ui::t!("library.no_match"))
                .font(pholix_ui::tv::body_style())
                .color(pal.ink_muted),
        )
        .child(pholix_ui::tap_button(
            pholix_ui::t!("library.clear_search"),
            format!("{page}-no-match-clear"),
            theme,
            pholix_ui::Tap::LibraryClearQuery,
        ))
}

/// 撤销条：左文右「撤销」按钮；删除后 6 秒内有效。
fn library_undo_bar(message: String, theme: &pholix_ui::Theme) -> El {
    let pal = theme.tv();
    row()
        .key("library-undo")
        .w_full()
        .max_w(760.0)
        .h(48.0)
        .px(16.0)
        .gap(12.0)
        .items_center()
        .radius(pholix_ui::tv::RADIUS_CARD)
        .continuous_corners()
        .fill(pal.fill_focus)
        .border(1.0, pal.stroke_soft)
        .child(
            text(message)
                .key("library-undo-text")
                .grow(1.0)
                .min_w(0.0)
                .font(pholix_ui::tv::label_style())
                .color(pal.ink)
                .max_lines(1),
        )
        .child(pholix_ui::tap_button(
            pholix_ui::t!("library.undo"),
            "library-undo-action".to_owned(),
            theme,
            pholix_ui::Tap::LibraryUndo,
        ))
}

fn history_undo_message(undo: &HistoryUndo) -> String {
    let title = undo
        .record
        .vod_name
        .as_deref()
        .map(str::trim)
        .filter(|name| !name.is_empty())
        .unwrap_or(pholix_ui::t!("history.unknown"));
    pholix_ui::tf!("library.undo_deleted", ("title", &title))
}

fn favorite_undo_message(undo: &FavoriteUndo) -> String {
    let title = undo
        .record
        .vod_name
        .as_deref()
        .map(str::trim)
        .filter(|name| !name.is_empty())
        .unwrap_or(pholix_ui::t!("history.unknown"));
    pholix_ui::tf!("library.undo_deleted", ("title", &title))
}

/// 节目单行的时间状态：已结束弱化、正在播出强调、未开始常规。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum EpgTone {
    Ended,
    Live,
    Upcoming,
}

/// 按当前时间给节目行分类；结束时刻算已结束，开始时刻算正在播出。
pub(crate) fn epg_tone(now_ms: i64, start_ms: i64, end_ms: i64) -> EpgTone {
    if now_ms >= end_ms {
        EpgTone::Ended
    } else if now_ms >= start_ms {
        EpgTone::Live
    } else {
        EpgTone::Upcoming
    }
}

/// 节目行的整体不透明度：已结束降低存在感，选中行保留可读性。
impl EpgState {
    pub(crate) fn selection_key(&self) -> Option<String> {
        self.cursor.selected().map(|index| format!("epg-{index}"))
    }

    pub(crate) fn new(
        channel: pholix_live::model::Channel,
        catchup: Option<pholix_live::model::Catchup>,
        epg: Option<&pholix_live::epg::EpgChannel>,
        now_ms: i64,
    ) -> Self {
        let rows: Vec<EpgRow> = epg
            .map(|epg| {
                epg.programs
                    .iter()
                    .map(|program| EpgRow {
                        title: program.title.clone(),
                        start_ms: program.start_ms,
                        end_ms: program.end_ms,
                    })
                    .collect()
            })
            .unwrap_or_default();
        let cursor = pholix_ui::ListCursor::new(rows.len());
        let mut state = Self {
            live_url: channel.urls.first().cloned().unwrap_or_default(),
            channel,
            catchup,
            rows,
            cursor,
            now_ms,
            pending: None,
        };
        if let Some(index) = state
            .rows
            .iter()
            .position(|row| row.start_ms <= now_ms && now_ms < row.end_ms)
        {
            let _ = state.cursor.select(index);
        }
        state
    }

    pub(crate) fn selected(&self) -> Option<&EpgRow> {
        self.cursor
            .selected()
            .and_then(|index| self.rows.get(index))
    }

    /// 频道级 EPG 到达后替换节目行；优先保留原选中节目，否则选中当前正在播的节目。
    pub(crate) fn apply_programs(&mut self, programs: Vec<pholix_live::epg::Program>) {
        self.now_ms = now_millis();
        let previous = self.selected().map(|row| (row.start_ms, row.title.clone()));
        self.rows = programs
            .into_iter()
            .map(|program| EpgRow {
                title: program.title,
                start_ms: program.start_ms,
                end_ms: program.end_ms,
            })
            .collect();
        self.cursor.reset(self.rows.len());
        let target = previous
            .and_then(|(start, title)| {
                self.rows
                    .iter()
                    .position(|row| row.start_ms == start && row.title == title)
            })
            .or_else(|| {
                self.rows
                    .iter()
                    .position(|row| row.start_ms <= self.now_ms && self.now_ms < row.end_ms)
            });
        if let Some(index) = target {
            let _ = self.cursor.select(index);
        }
    }

    pub(crate) fn move_down(&mut self) -> bool {
        self.cursor.move_next()
    }

    pub(crate) fn move_up(&mut self) -> bool {
        self.cursor.move_prev()
    }

    pub(crate) fn select(&mut self, index: usize) -> bool {
        self.cursor.select(index)
    }

    /// 已结束的节目需要时移模板；未配置时返回 `None`。
    pub(crate) fn catchup_url(&self, row: &EpgRow) -> Option<String> {
        let catchup = self.catchup.as_ref()?;
        if self.live_url.is_empty() {
            return None;
        }
        Some(catchup.format(&self.live_url, row.start_ms, row.end_ms))
    }

    pub(crate) fn view(&self, theme: &pholix_ui::Theme) -> El {
        let dark = theme.is_dark();
        let title = pholix_ui::tf!("epg.title", ("name", &self.channel.name));
        if self.rows.is_empty() {
            return pholix_ui::page(
                &title,
                theme,
                pholix_ui::empty_state(
                    pholix_ui::EmptyState {
                        key: "epg-empty",
                        icon: "▷",
                        title: pholix_ui::t!("epg.empty_title"),
                        description: pholix_ui::t!("epg.empty_desc"),
                        hint: pholix_ui::t!("app.epg_empty"),
                        danger: false,
                    },
                    Vec::new(),
                    theme,
                ),
            );
        }
        let mut body = col().key("epg").gap(8.0);
        let pal = theme.tv();
        for (index, program) in self.rows.iter().enumerate() {
            let tone = epg_tone(self.now_ms, program.start_ms, program.end_ms);
            let status = match tone {
                EpgTone::Upcoming => pholix_ui::t!("epg.not_started"),
                EpgTone::Ended if self.catchup.is_some() => pholix_ui::t!("epg.catchup"),
                EpgTone::Ended => pholix_ui::t!("epg.ended"),
                EpgTone::Live => pholix_ui::t!("epg.live"),
            };
            let time = format!(
                "{}–{}",
                pholix_live::epg::format_clock(program.start_ms),
                pholix_live::epg::format_clock(program.end_ms)
            );
            let selected = self.cursor.selected() == Some(index);
            // 已结束弱化只换文字/底色角色，不叠整行透明度：正文对比仍需 ≥4.5:1。
            let status_color = match tone {
                EpgTone::Live => pal.primary,
                EpgTone::Ended => pal.ink_faint,
                EpgTone::Upcoming => pal.ink_muted,
            };
            let fill = if selected {
                pal.fill_focus
            } else if tone == EpgTone::Live {
                pal.fill_active
            } else {
                pal.fill_normal
            };
            let title_color = if tone == EpgTone::Ended {
                pal.ink_muted
            } else {
                pal.ink
            };
            let status_style = if tone == EpgTone::Live {
                rune::TextStyle::new(14.0, 700.0)
            } else {
                pholix_ui::tv::label_style()
            };
            body = body.child(
                row()
                    .key(format!("epg-{index}"))
                    .w_full()
                    .h(44.0)
                    .px(16.0)
                    .gap(16.0)
                    .items_center()
                    .radius(pholix_ui::tv::RADIUS_ITEM)
                    .fill(fill)
                    .border(
                        pholix_ui::tv::Palette::focus_width(selected),
                        pal.stroke_focus,
                    )
                    .role("button")
                    .label(format!("{time} {} {status}", program.title))
                    .child(
                        text(time)
                            .font(pholix_ui::tv::label_style())
                            .color(pal.ink_muted)
                            .max_lines(1),
                    )
                    .child(
                        text(program.title.clone())
                            .grow(1.0)
                            .min_w(0.0)
                            .font(pholix_ui::tv::body_style())
                            .color(title_color)
                            .max_lines(1),
                    )
                    .child(
                        text(status.to_owned())
                            .font(status_style)
                            .color(status_color)
                            .max_lines(1),
                    )
                    .on_press(theme.press(pholix_ui::Tap::Epg(index))),
            );
        }
        let body = if pholix_ui::responsive::show_shortcuts() {
            let help = if self.catchup.is_some() {
                pholix_ui::t!("epg.help_catchup")
            } else {
                pholix_ui::t!("epg.help")
            };
            body.child(
                text(help)
                    .key("epg-help")
                    .font(pholix_ui::tv::badge_style())
                    .color(pholix_ui::tv::Palette::new(dark).ink_muted),
            )
        } else {
            body
        };
        pholix_ui::page(&title, theme, body)
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, reason = "测试断言用 unwrap 失败即失败")]

    use super::*;

    fn filter(query: &str, sort_desc: bool, group: LibraryGroup) -> LibraryFilter {
        LibraryFilter {
            query: TextEdit::new(query),
            sort_desc,
            group,
        }
    }

    #[test]
    fn fuzzy_query_requires_every_token_to_hit_some_field() {
        let all = filter("  ", true, LibraryGroup::Day);
        assert!(all.matches(&["示例影片".to_owned()]), "空查询全部匹配");
        let f = filter("2025 喜剧", true, LibraryGroup::Day);
        assert!(f.matches(&["示例影片".to_owned(), "2025".to_owned(), "喜剧".to_owned()]));
        assert!(
            !f.matches(&["示例影片".to_owned(), "2025".to_owned()]),
            "缺少任一 token 都不匹配"
        );
        let f = filter("abc", true, LibraryGroup::Day);
        assert!(f.matches(&["ABC 频道".to_owned()]), "大小写不敏感");
        assert!(!f.matches(&["".to_owned(), "   ".to_owned()]));
    }

    #[test]
    fn order_filters_and_sorts_by_time_both_ways() {
        let records = [
            (100_i64, "影片一", "2026", "剧情"),
            (300, "影片二", "2025", "喜剧"),
            (200, "影片三", "2024", "喜剧"),
        ];
        let fields = |record: &(i64, &str, &str, &str)| {
            vec![
                record.1.to_owned(),
                record.2.to_owned(),
                record.3.to_owned(),
            ]
        };
        let desc = filter("", true, LibraryGroup::Day);
        assert_eq!(
            library_order(&records, &desc, |r| r.0, fields),
            vec![1, 2, 0],
            "倒序：最新的在前"
        );
        let asc = filter("", false, LibraryGroup::Day);
        assert_eq!(
            library_order(&records, &asc, |r| r.0, fields),
            vec![0, 2, 1],
            "正序：最早的在前"
        );
        let comedy = filter("喜剧", true, LibraryGroup::Day);
        assert_eq!(
            library_order(&records, &comedy, |r| r.0, fields),
            vec![1, 2],
            "只保留命中模糊搜索的记录，并保持排序"
        );
    }

    #[test]
    fn groups_split_by_local_day_or_month() {
        let now = 1_800_000_000_000_i64;
        let day = 86_400_000_i64;
        let times = [now, now, now - 40 * day];
        let day_groups = library_groups(&[0, 1, 2], |position| times[position], LibraryGroup::Day);
        assert_eq!(day_groups, vec![vec![0, 1], vec![2]], "同一天合并为一组");
        let month_groups =
            library_groups(&[0, 1, 2], |position| times[position], LibraryGroup::Month);
        assert_eq!(month_groups.len(), 2, "40 天前必定落在更早的月份");
        assert_eq!(month_groups[0], vec![0, 1]);
    }

    #[test]
    fn group_labels_name_today_yesterday_and_dates() {
        let now = 1_800_000_000_000_i64;
        let day = 86_400_000_i64;
        assert_eq!(
            library_group_label(now, LibraryGroup::Day, now),
            pholix_ui::t!("library.today")
        );
        assert_eq!(
            library_group_label(now - day, LibraryGroup::Day, now),
            pholix_ui::t!("library.yesterday")
        );
        let old = now - 40 * day;
        let time = local_time(old);
        assert_eq!(
            library_group_label(old, LibraryGroup::Day, now),
            pholix_ui::tf!(
                "library.day_label",
                ("year", &time.year.to_string()),
                ("month", &time.month.to_string()),
                ("day", &time.day.to_string())
            )
        );
        assert_eq!(
            library_group_label(old, LibraryGroup::Month, now),
            pholix_ui::tf!(
                "library.month_label",
                ("year", &time.year.to_string()),
                ("month", &time.month.to_string())
            )
        );
    }

    #[test]
    fn time_label_omits_the_year_only_within_the_same_year() {
        let now = 1_800_000_000_000_i64;
        assert_eq!(library_time_label(0, now), "", "没有时间不显示角标");
        let same_year = library_time_label(now, now);
        let time = local_time(now);
        assert_eq!(
            same_year,
            format!(
                "{:02}-{:02} {:02}:{:02}",
                time.month, time.day, time.hour, time.minute
            )
        );
        let old = now - 400 * 86_400_000_i64;
        let old_time = local_time(old);
        assert!(
            library_time_label(old, now).starts_with(&format!("{}-", old_time.year)),
            "跨年补年份"
        );
    }
}

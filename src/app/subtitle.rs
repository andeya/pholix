//! 字幕与翻译：轨切换、在线搜索、本地/压缩包载入与翻译任务。

use super::*;

impl AppState {
    /// 字幕延迟 ±0.5s；夹在 ±30s，避免误按键后字幕彻底消失。
    pub(crate) fn adjust_subtitle_delay(&mut self, delta: f64) {
        let limit = pholix_subtitle::offset::MAX_OFFSET_MS as f64 / 1000.0;
        self.subtitle_delay = (self.subtitle_delay + delta).clamp(-limit, limit);
        self.subtitle_note.clear();
    }
    /// 当前时间应显示的字幕；关闭字幕时为空。
    pub(crate) fn subtitle_at(&self, time: f64) -> &str {
        if !self.subtitle_on {
            return "";
        }
        pholix_subtitle::active(&self.subtitles, time - self.subtitle_delay).unwrap_or_default()
    }
    /// 记录播放载荷里的字幕轨，并拉取第一条受支持的；失败静默。
    pub(crate) fn load_subtitles(&mut self, subs: &[pholix_core::model::Sub]) {
        self.local_subtitles.clear();
        self.resolved_subtitles.clear();
        self.sub_tracks = subs.to_vec();
        self.sub_index = self
            .sub_tracks
            .iter()
            .position(|sub| track_format(sub).is_some())
            .unwrap_or(0);
        self.fetch_subtitle();
    }
    /// 多条受支持字幕轨时给出「序号/总数」，供播放页按钮显示。
    pub(crate) fn subtitle_track_label(&self) -> Option<String> {
        let supported: Vec<usize> = self
            .sub_tracks
            .iter()
            .enumerate()
            .filter(|(_, sub)| track_format(sub).is_some())
            .map(|(index, _)| index)
            .collect();
        let position = supported
            .iter()
            .position(|index| *index == self.sub_index)?;
        (supported.len() > 1).then(|| {
            pholix_ui::tf!(
                "player.subtitle_track_n",
                ("index", &(position + 1)),
                ("total", &supported.len())
            )
        })
    }
    /// 切到下一条受支持的字幕轨；不足两条时返回 `false`。
    pub(crate) fn cycle_subtitle(&mut self) -> bool {
        let supported: Vec<usize> = self
            .sub_tracks
            .iter()
            .enumerate()
            .filter(|(_, sub)| track_format(sub).is_some())
            .map(|(index, _)| index)
            .collect();
        if supported.len() < 2 {
            return false;
        }
        let next = supported
            .iter()
            .position(|index| *index == self.sub_index)
            .map_or(0, |position| (position + 1) % supported.len());
        self.sub_index = supported[next];
        self.fetch_subtitle();
        true
    }
    /// 选择外部字体（字幕/弹幕）：读取字体文件后注册并落盘。
    pub(crate) fn pick_external_font(&mut self, slot: FontSlot, tx: &mut Tx) {
        let options = rune::FileDialogOptions {
            title: pholix_ui::tf!("font.pick_title", ("slot", &slot.label())),
            ..Default::default()
        }
        .filter(
            pholix_ui::t!("font.dialog_title"),
            &["ttf", "otf", "ttc", "otc"],
        );
        tx.pick_file(options, move |state: &mut Self, result, tx: &mut Tx| {
            let handle = match result {
                Ok(Some(handle)) => handle,
                Ok(None) => return,
                Err(error) => {
                    state.set_error(pholix_ui::tf!("font.err_pick_failed", ("error", &error)));
                    return;
                }
            };
            let name = handle.name().to_owned();
            if !is_font_file(&name) {
                state.set_error(pholix_ui::t!("font.err_unsupported_format"));
                return;
            }
            let bytes = match handle.read_bytes() {
                Ok(bytes) => bytes,
                Err(error) => {
                    state.set_error(pholix_ui::tf!("font.err_read_failed", ("error", &error)));
                    return;
                }
            };
            let dir = subtitle_font_dir();
            state.apply_external_font(slot, tx, &name, &bytes, dir.as_deref());
        });
    }
    /// 校验并注册外部字体：注册到 Rune、复制到 `dir` 并写入偏好。
    pub(crate) fn apply_external_font(
        &mut self,
        slot: FontSlot,
        tx: &mut Tx,
        name: &str,
        bytes: &[u8],
        dir: Option<&std::path::Path>,
    ) -> bool {
        if !is_font_file(name) {
            self.set_error(pholix_ui::t!("font.err_unsupported_format"));
            return false;
        }
        if bytes.is_empty() || bytes.len() > MAX_SUBTITLE_FONT_BYTES {
            self.set_error(pholix_ui::t!("font.err_empty_or_too_large"));
            return false;
        }
        let Some(family) = tx.add_font(bytes.to_vec()).first().cloned() else {
            self.set_error(pholix_ui::t!("font.err_unrecognized"));
            return false;
        };
        let file = subtitle_font_file_name(name);
        if let Err(error) = save_subtitle_font(dir, &file, bytes) {
            self.set_error(pholix_ui::tf!("font.err_save_failed", ("error", &error)));
            return false;
        }
        let mut prefs = self.settings.settings();
        let target = match slot {
            FontSlot::Subtitle => {
                prefs.subtitle_font_file = file.clone();
                &mut self.subtitle_font_family
            }
            FontSlot::Danmaku => {
                prefs.danmaku_font_file = file.clone();
                &mut self.danmaku_font_family
            }
        };
        *target = Some(family);
        self.settings.replace_settings(prefs.clone());
        save_settings(prefs);
        let note = pholix_ui::tf!("font.picked", ("slot", &slot.label()), ("file", &file));
        self.settings.set_note(note.clone());
        self.push_log(note);
        true
    }
    /// 从本地文件载入字幕：解析后作为最后一条轨道，并立即启用。
    pub(crate) fn pick_local_subtitle(&mut self, tx: &mut Tx) {
        let options = rune::FileDialogOptions {
            title: pholix_ui::t!("subtitle.pick_title").to_owned(),
            ..Default::default()
        }
        .filter(
            pholix_ui::t!("subtitle.filter"),
            &["srt", "vtt", "ass", "ssa"],
        );
        tx.pick_file(options, |state: &mut Self, result, _tx: &mut Tx| {
            let handle = match result {
                Ok(Some(handle)) => handle,
                Ok(None) => return,
                Err(error) => {
                    state.subtitle_note = pholix_ui::tf!("font.err_pick_failed", ("error", &error));
                    return;
                }
            };
            let name = handle.name().to_owned();
            let bytes = match handle.read_bytes() {
                Ok(bytes) => bytes,
                Err(error) => {
                    state.subtitle_note =
                        pholix_ui::tf!("subtitle.err_read_failed", ("error", &error));
                    return;
                }
            };
            match local_subtitle(&name, &bytes) {
                Ok(cues) => state.apply_local_subtitle(name, cues),
                Err(error) => state.subtitle_note = error,
            }
        });
    }
    /// 把当前字幕序列化为 SRT 并经保存对话框写出。
    ///
    /// 桌面/Web 由宿主保存对话框选位置；Android 等无路径对话框平台会提示无法打开。
    pub(crate) fn export_subtitle(&mut self, tx: &mut Tx) {
        if self.subtitles.is_empty() {
            self.subtitle_note = pholix_ui::t!("subtitle.err_nothing_to_export").to_owned();
            return;
        }
        let srt = pholix_subtitle::format_srt(&self.subtitles);
        let options = rune::FileDialogOptions {
            title: pholix_ui::t!("player.export_subtitle").to_owned(),
            file_name: Some(format!("{}.srt", subtitle_export_stem(&self.player_title))),
            ..Default::default()
        }
        .filter(pholix_ui::t!("subtitle.export_filter"), &["srt"]);
        tx.pick_save_file(options, move |state: &mut Self, result, _tx: &mut Tx| {
            let handle = match result {
                Ok(Some(handle)) => handle,
                Ok(None) => return,
                Err(error) => {
                    state.subtitle_note =
                        pholix_ui::tf!("subtitle.err_save_dialog", ("error", &error));
                    return;
                }
            };
            match handle.write_bytes(srt.as_bytes()) {
                Ok(()) => {
                    let note = pholix_ui::tf!("subtitle.exported", ("name", &handle.name()));
                    state.subtitle_note = note.clone();
                    state.push_log(note);
                }
                Err(error) => {
                    state.subtitle_note =
                        pholix_ui::tf!("subtitle.err_export_failed", ("error", &error));
                }
            }
        });
    }
    /// 分享当前播放地址：调起系统分享面板，结果写状态行与日志。
    pub(crate) fn share_playback(&mut self, tx: &mut Tx) {
        if !playable_media_url(&self.episode_url) {
            self.subtitle_note = pholix_ui::t!("subtitle.err_nothing_to_share").to_owned();
            return;
        }
        let title = if self.player_title.is_empty() {
            "Pholix".to_owned()
        } else if self.player_artist.is_empty() || self.player_artist == self.player_title {
            self.player_title.clone()
        } else {
            format!("{} {}", self.player_title, self.player_artist)
        };
        let share = rune::Share::new()
            .title(title)
            .url(self.episode_url.clone());
        tx.share(
            share,
            "player-share",
            |state: &mut Self, result, _tx: &mut Tx| {
                let note = match result {
                    Ok(Some(target)) => {
                        pholix_ui::tf!("subtitle.shared", ("target", &target))
                    }
                    Ok(None) => pholix_ui::t!("subtitle.share_cancelled").to_owned(),
                    Err(error) => pholix_ui::tf!("subtitle.share_failed", ("error", &error)),
                };
                state.subtitle_note = note.clone();
                state.push_log(note);
            },
        );
    }
    /// 把解析好的本地字幕挂到轨道末尾；同名旧轨先移除。
    pub(crate) fn apply_local_subtitle(&mut self, name: String, cues: Vec<pholix_subtitle::Cue>) {
        let url = format!("local:{name}");
        self.sub_tracks.retain(|sub| !sub.url.starts_with("local:"));
        self.sub_tracks.push(pholix_core::model::Sub {
            url: url.clone(),
            name: name.clone(),
            format: String::new(),
            ..Default::default()
        });
        self.sub_index = self.sub_tracks.len() - 1;
        self.local_subtitles.clear();
        self.local_subtitles.insert(url, cues.clone());
        self.subtitles = cues;
        self.cancel_translation_task();
        self.subtitle_pending = None;
        self.subtitle_on = true;
        self.subtitle_delay = 0.0;
        self.subtitle_note = pholix_ui::tf!("subtitle.local_loaded", ("name", &name));
        self.persist_play_prefs();
    }
    /// zip 字幕解压完成：把压缩包轨就地展开成包内每条文本轨并选中第一条。
    ///
    /// 返回是否有界面变化；包内没有可解析字幕时保留压缩包轨并提示。
    pub(crate) fn apply_archive_subtitles(
        &mut self,
        url: &str,
        entries: Vec<pholix_subtitle::archive::Extracted>,
    ) -> bool {
        let Some(index) = self
            .sub_tracks
            .iter()
            .position(|sub| is_zip_track(sub) && sub.url == url)
        else {
            return false;
        };
        let mut tracks = Vec::new();
        let mut prepared: Vec<(String, Vec<pholix_subtitle::Cue>)> = Vec::new();
        for (offset, entry) in entries.into_iter().enumerate() {
            let Ok(cues) = pholix_subtitle::parse(&entry.text, entry.format) else {
                continue;
            };
            if cues.is_empty() {
                continue;
            }
            let track_url = format!("local:{url}#{offset}");
            tracks.push(pholix_core::model::Sub {
                url: track_url.clone(),
                name: entry.name,
                format: format_name(entry.format).to_owned(),
                ..Default::default()
            });
            prepared.push((track_url, cues));
        }
        if tracks.is_empty() {
            self.subtitle_note = pholix_ui::t!("subtitle.archive_empty").to_owned();
            self.cancel_translation_task();
            self.subtitle_pending = None;
            return true;
        }
        let count = tracks.len();
        let first = prepared
            .first()
            .map(|(_, cues)| cues.clone())
            .unwrap_or_default();
        self.local_subtitles.extend(prepared);
        self.sub_tracks.splice(index..=index, tracks);
        self.sub_index = index;
        self.subtitles = first;
        self.cancel_translation_task();
        self.subtitle_pending = None;
        self.subtitle_on = true;
        self.subtitle_delay = 0.0;
        self.subtitle_note = if count > 1 {
            pholix_ui::tf!("subtitle.archive_tracks", ("count", &count))
        } else {
            pholix_ui::tf!(
                "subtitle.track_loaded",
                ("name", &self.sub_tracks[index].name)
            )
        };
        self.persist_play_prefs();
        true
    }
    /// 拉取当前字幕轨；结果由 `poll` 收下。
    pub(crate) fn fetch_subtitle(&mut self) {
        self.subtitles.clear();
        self.cancel_translation_task();
        self.subtitle_pending = None;
        let Some(sub) = self.sub_tracks.get(self.sub_index) else {
            return;
        };
        if sub.url.starts_with("local:") {
            if let Some(cues) = self.local_subtitles.get(&sub.url) {
                self.subtitles = cues.clone();
            }
            return;
        }
        if let Some(file_id) = pholix_subtitle::service::open_subtitles_file_id(&sub.url) {
            if let Some(link) = self.resolved_subtitles.get(&sub.url).cloned() {
                self.fetch_subtitle_text(link, pholix_subtitle::Format::Srt);
            } else {
                let key = self
                    .settings
                    .settings()
                    .subtitle_token(pholix_subtitle::service::Service::OpenSubtitles)
                    .trim()
                    .to_owned();
                let placeholder = sub.url.clone();
                let name = sub.name.clone();
                self.fetch_open_subtitles_subtitle(placeholder, file_id, key, name);
            }
            return;
        }
        if is_zip_track(sub) {
            self.fetch_subtitle_zip(sub.url.clone());
            return;
        }
        let Some(format) = track_format(sub) else {
            return;
        };
        self.fetch_subtitle_text(sub.url.clone(), format);
    }
    /// 按 URL 去重后追加字幕轨，返回新增条数。
    pub(crate) fn merge_online_subtitles(&mut self, subs: Vec<pholix_core::model::Sub>) -> usize {
        let mut added = 0;
        for sub in subs {
            if sub.url.is_empty() || self.sub_tracks.iter().any(|known| known.url == sub.url) {
                continue;
            }
            self.sub_tracks.push(sub);
            added += 1;
        }
        added
    }
    /// 收下在线字幕：按 URL 去重后追加到字幕轨，并切到第一条新轨道。
    pub(crate) fn accept_online_subtitles(&mut self, subs: Vec<pholix_core::model::Sub>) {
        let added = self.merge_online_subtitles(subs);
        if added == 0 {
            self.subtitle_note = if self.subtitle_more.is_some() {
                pholix_ui::t!("subtitle.no_new_online_next").to_owned()
            } else {
                pholix_ui::t!("subtitle.no_new_online").to_owned()
            };
            return;
        }
        let more = if self.subtitle_more.is_some() {
            pholix_ui::t!("subtitle.next_page_suffix")
        } else {
            ""
        };
        self.subtitle_note =
            pholix_ui::tf!("subtitle.online_added", ("added", &added), ("more", &more));
        self.sub_index = self.sub_tracks.len() - added;
        self.subtitle_on = true;
        self.persist_play_prefs();
        self.fetch_subtitle();
    }
    /// 用当前片名搜索免密字幕站；结果由 `poll` 收下。
    pub(crate) fn search_subtitles(&mut self) {
        if self.subtitle_search.is_some() {
            return;
        }
        let keyword = self.player_title.trim().to_owned();
        if keyword.is_empty() {
            self.subtitle_note = pholix_ui::t!("subtitle.err_no_title").to_owned();
            return;
        }
        self.subtitle_note = pholix_ui::t!("subtitle.searching").to_owned();
        self.subtitle_more = None;
        self.search_subtitles_async(subtitle_query(&keyword, &self.player_episode_label));
    }
    /// 继续拉 SubtitleDB 的下一页；只在首轮结果给出 `next_offset` 后可用。
    pub(crate) fn search_more_subtitles(&mut self) {
        if self.subtitle_search.is_some() {
            return;
        }
        let Some(cursor) = self.subtitle_more.take() else {
            self.subtitle_note = pholix_ui::t!("subtitle.no_more_online").to_owned();
            return;
        };
        let offset = match &cursor {
            SubtitleCursor::SubtitleDb(_, offset) | SubtitleCursor::Assrt(_, offset) => *offset,
        };
        self.subtitle_note = pholix_ui::tf!("subtitle.loading_more", ("offset", &offset));
        self.search_more_subtitles_async(cursor);
    }
    #[cfg(not(target_arch = "wasm32"))]
    pub(crate) fn search_more_subtitles_async(&mut self, cursor: SubtitleCursor) {
        let (tx, rx) = std::sync::mpsc::channel();
        let waker = self.wake.0.clone();
        let assrt_token = self
            .settings
            .settings()
            .subtitle_token(pholix_subtitle::service::Service::Assrt)
            .to_owned();
        std::thread::spawn(move || {
            let outcome = match cursor {
                SubtitleCursor::SubtitleDb(query, offset) => {
                    search_subtitle_db_page(&query, offset).map(|(items, next)| {
                        (
                            items.into_iter().map(sub_from_item).collect(),
                            next.map(|next| SubtitleCursor::SubtitleDb(query, next)),
                        )
                    })
                }
                SubtitleCursor::Assrt(query, offset) => {
                    search_assrt_page(&query, &assrt_token, offset).map(|(items, next)| {
                        (
                            items.into_iter().map(sub_from_item).collect(),
                            next.map(|next| SubtitleCursor::Assrt(query, next)),
                        )
                    })
                }
            };
            let _ = tx.send(outcome);
            if let Some(waker) = waker {
                waker();
            }
        });
        self.subtitle_search = Some(rx);
    }
    #[cfg(not(target_arch = "wasm32"))]
    pub(crate) fn search_subtitles_async(&mut self, query: pholix_subtitle::service::Query) {
        let (tx, rx) = std::sync::mpsc::channel();
        let waker = self.wake.0.clone();
        let settings = self.settings.settings();
        std::thread::spawn(move || {
            let _ = tx.send(fetch_online_subtitles(query, &settings));
            if let Some(waker) = waker {
                waker();
            }
        });
        self.subtitle_search = Some(rx);
    }
    #[cfg(not(target_arch = "wasm32"))]
    pub(crate) fn fetch_subtitle_text(&mut self, url: String, format: pholix_subtitle::Format) {
        let (tx, rx) = std::sync::mpsc::channel();
        let waker = self.wake.0.clone();
        let key = self
            .settings
            .settings()
            .subtitle_token(pholix_subtitle::service::Service::SubSource)
            .to_owned();
        std::thread::spawn(move || {
            let cues = fetch_subtitle_bytes(&url, &key)
                .and_then(|bytes| {
                    pholix_subtitle::parse(&String::from_utf8_lossy(&bytes), format)
                        .map_err(|error| error.to_string())
                })
                .unwrap_or_default();
            let _ = tx.send(SubtitlePayload::Cues(cues));
            if let Some(waker) = waker {
                waker();
            }
        });
        self.subtitle_pending = Some(rx);
    }
    /// 翻译当前字幕轨：目标语言取自设置；结果由 `poll` 追加为本地轨道。
    #[cfg(not(target_arch = "wasm32"))]
    pub(crate) fn translate_subtitles(&mut self) {
        if self.subtitles.is_empty() {
            self.subtitle_note = pholix_ui::t!("translate.err_nothing_to_translate").to_owned();
            return;
        }
        let settings = self.settings.settings();
        let backends = translation_backends(&settings, &self.chatgpt_account);
        if backends.is_empty() {
            self.subtitle_note = pholix_ui::t!("translate.err_services_disabled").to_owned();
            return;
        }
        if self.translation_task.is_some() {
            self.subtitle_note = pholix_ui::t!("translate.in_progress").to_owned();
            return;
        }
        let cues = self.subtitles.clone();
        let language = subtitle_translate_language(&settings);
        if let Some(translated) = self.cached_translation(&cues, &language, &backends) {
            self.apply_translated_subtitle(&language, translated);
            self.subtitle_note = pholix_ui::tf!("translate.done_cached", ("language", &language));
            return;
        }
        let task = Arc::new(TranslationTask::default());
        self.translation_task = Some(Arc::clone(&task));
        self.translation_progress_shown = (0, 0);
        let (tx, rx) = std::sync::mpsc::channel();
        let waker = self.wake.0.clone();
        std::thread::spawn(move || {
            let mut chatgpt = None;
            let payload = match translate_backends(&cues, &language, &backends, &task, &mut chatgpt)
            {
                Ok((translated, index)) => {
                    let cache_key = backends
                        .get(index)
                        .map(|backend| translation_backend_cache_key(backend, &language, &cues));
                    SubtitlePayload::Translated {
                        target: language,
                        cues: translated,
                        cache_key,
                        chatgpt,
                    }
                }
                Err(message) => {
                    SubtitlePayload::Failed(pholix_ui::tf!("translate.failed", ("error", &message)))
                }
            };
            let _ = tx.send(payload);
            if let Some(waker) = waker {
                waker();
            }
        });
        self.subtitle_pending = Some(rx);
        self.subtitle_note = pholix_ui::t!("translate.in_progress").to_owned();
    }
    /// 取消正在进行的字幕翻译并清空进度。
    pub(crate) fn cancel_translation_task(&mut self) {
        if let Some(task) = self.translation_task.take() {
            task.cancel.store(true, Ordering::Relaxed);
        }
        self.translation_progress_shown = (0, 0);
    }
    /// 把翻译线程上报的进度写进状态行。
    pub(crate) fn poll_translation_progress(&mut self) -> bool {
        let Some(task) = self.translation_task.as_ref() else {
            return false;
        };
        let (done, total) = task.progress();
        if done == 0 || (done, total) == self.translation_progress_shown {
            return false;
        }
        self.translation_progress_shown = (done, total);
        self.subtitle_note =
            pholix_ui::tf!("translate.progress", ("done", &done), ("total", &total));
        true
    }
    /// 命中翻译缓存时直接返回译文；未命中返回 `None`。
    pub(crate) fn cached_translation(
        &mut self,
        cues: &[pholix_subtitle::Cue],
        language: &str,
        backends: &[TranslationBackend],
    ) -> Option<Vec<pholix_subtitle::Cue>> {
        for backend in backends {
            let key = translation_backend_cache_key(backend, language, cues);
            if let Some((_, cached)) = self
                .translation_cache
                .iter()
                .find(|(cached_key, _)| cached_key == &key)
            {
                return Some(cached.clone());
            }
            if let Some(cached) = read_translation_cache(&key, cues.len()) {
                self.remember_translation_cache(key, &cached);
                return Some(cached);
            }
        }
        None
    }
    /// 记录一条翻译缓存；内存只保留最近几条。
    pub(crate) fn remember_translation_cache(
        &mut self,
        key: String,
        cues: &[pholix_subtitle::Cue],
    ) {
        self.translation_cache.retain(|(cached, _)| cached != &key);
        self.translation_cache.push((key, cues.to_vec()));
        if self.translation_cache.len() > TRANSLATION_CACHE_MEMORY {
            self.translation_cache.remove(0);
        }
    }
    /// 选中 zip 字幕时下载整包，解压全部文本轨交给 `apply_archive_subtitles` 展开。
    #[cfg(not(target_arch = "wasm32"))]
    pub(crate) fn fetch_subtitle_zip(&mut self, url: String) {
        let (tx, rx) = std::sync::mpsc::channel();
        let waker = self.wake.0.clone();
        let key = self
            .settings
            .settings()
            .subtitle_token(pholix_subtitle::service::Service::SubSource)
            .to_owned();
        std::thread::spawn(move || {
            let entries = fetch_subtitle_bytes(&url, &key)
                .ok()
                .and_then(|bytes| pholix_subtitle::archive::extract_all(&bytes).ok())
                .unwrap_or_default();
            let _ = tx.send(SubtitlePayload::Archive {
                url: url.clone(),
                entries,
            });
            if let Some(waker) = waker {
                waker();
            }
        });
        self.subtitle_pending = Some(rx);
    }
    /// OpenSubtitles 占位轨：先用下载接口换链接再取正文；解析结果连同链接交给 `poll` 缓存。
    #[cfg(not(target_arch = "wasm32"))]
    pub(crate) fn fetch_open_subtitles_subtitle(
        &mut self,
        placeholder: String,
        file_id: u64,
        key: String,
        name: String,
    ) {
        let (tx, rx) = std::sync::mpsc::channel();
        let waker = self.wake.0.clone();
        std::thread::spawn(move || {
            let payload = match resolve_open_subtitles_link(file_id, &key, &name) {
                Ok(link) => {
                    let cues = fetch_subtitle_bytes(&link, "")
                        .and_then(|bytes| {
                            pholix_subtitle::parse(
                                &pholix_subtitle::decode(&bytes),
                                pholix_subtitle::Format::Srt,
                            )
                            .map_err(|error| error.to_string())
                        })
                        .unwrap_or_default();
                    SubtitlePayload::Resolved {
                        placeholder,
                        link,
                        cues,
                    }
                }
                Err(message) => SubtitlePayload::Failed(message),
            };
            let _ = tx.send(payload);
            if let Some(waker) = waker {
                waker();
            }
        });
        self.subtitle_pending = Some(rx);
    }
    /// 收下一份字幕拉取结果；返回状态是否变化。
    pub(crate) fn apply_subtitle_payload(&mut self, payload: SubtitlePayload) -> bool {
        match payload {
            SubtitlePayload::Cues(cues) => {
                self.subtitles = cues;
                true
            }
            SubtitlePayload::Resolved {
                placeholder,
                link,
                cues,
            } => {
                self.resolved_subtitles.insert(placeholder, link);
                self.subtitles = cues;
                true
            }
            SubtitlePayload::Archive { url, entries } => {
                self.apply_archive_subtitles(&url, entries)
            }
            SubtitlePayload::Translated {
                target,
                cues,
                cache_key,
                chatgpt,
            } => {
                self.translation_task = None;
                self.translation_progress_shown = (0, 0);
                if let Some(account) = chatgpt {
                    self.chatgpt_account = account;
                    save_chatgpt_account(&self.chatgpt_account);
                    self.sync_chatgpt_views();
                }
                if let Some(key) = cache_key {
                    self.remember_translation_cache(key.clone(), &cues);
                    write_translation_cache(&key, &cues);
                }
                self.apply_translated_subtitle(&target, cues)
            }
            SubtitlePayload::Failed(message) => {
                self.translation_task = None;
                self.translation_progress_shown = (0, 0);
                self.subtitle_note = message;
                true
            }
        }
    }
    /// 把译文追加为一条本地字幕轨并选中；保留其它本地轨。
    pub(crate) fn apply_translated_subtitle(
        &mut self,
        target: &str,
        cues: Vec<pholix_subtitle::Cue>,
    ) -> bool {
        if cues.is_empty() {
            self.cancel_translation_task();
            self.subtitle_pending = None;
            self.subtitle_note = pholix_ui::t!("translate.err_empty").to_owned();
            return true;
        }
        let name = pholix_ui::tf!("translate.track_name", ("target", &target));
        let url = format!("local:translate-{target}.srt");
        self.sub_tracks.retain(|sub| sub.url != url);
        self.sub_tracks.push(pholix_core::model::Sub {
            url: url.clone(),
            name,
            format: "srt".to_owned(),
            ..Default::default()
        });
        self.sub_index = self.sub_tracks.len() - 1;
        self.local_subtitles.insert(url, cues.clone());
        self.subtitles = cues;
        self.cancel_translation_task();
        self.subtitle_pending = None;
        self.subtitle_on = true;
        self.subtitle_delay = 0.0;
        self.subtitle_note = pholix_ui::tf!("translate.done", ("target", &target));
        self.persist_play_prefs();
        true
    }
}

pub(crate) type SubtitleSearch = Box<
    dyn Fn(
            &pholix_subtitle::service::Query,
        ) -> Result<(Vec<pholix_subtitle::service::Item>, Option<u32>), String>
        + Send,
>;

/// 有分页的字幕站游标；`None` 表示没有更多。
#[derive(Debug, Clone)]
pub(crate) enum SubtitleCursor {
    SubtitleDb(pholix_subtitle::service::Query, u32),
    Assrt(pholix_subtitle::service::Query, u32),
}

pub(crate) type SubtitleMore = Option<SubtitleCursor>;

/// 一次在线字幕搜索的结果：字幕轨 + 下一页。
pub(crate) type SubtitleBatch = Result<(Vec<pholix_core::model::Sub>, SubtitleMore), String>;

/// 单条字幕轨拉取结果；zip 包返回包内全部文本轨，由宿主展开成多条轨道。
pub(crate) enum SubtitlePayload {
    Cues(Vec<pholix_subtitle::Cue>),
    /// OpenSubtitles 占位轨：解析出真实链接后顺带缓存，下次切换不再消耗下载配额。
    Resolved {
        placeholder: String,
        link: String,
        cues: Vec<pholix_subtitle::Cue>,
    },
    Archive {
        url: String,
        entries: Vec<pholix_subtitle::archive::Extracted>,
    },
    /// 翻译完成的字幕轨：目标语言与逐条译文（时间轴与原文一致）。
    Translated {
        target: String,
        cues: Vec<pholix_subtitle::Cue>,
        /// 成功服务对应的缓存键；测试/无配置时为 `None`。
        cache_key: Option<String>,
        /// ChatGPT 账号翻译后的最新账号状态（刷新令牌或作废时更新）。
        chatgpt: Option<pholix_subtitle::translate::chatgpt::AccountState>,
    },
    Failed(String),
}

/// 正在进行的字幕翻译：取消标志与进度（已完成/总数）。
#[derive(Debug, Default)]
pub(crate) struct TranslationTask {
    cancel: AtomicBool,
    progress: Mutex<(usize, usize)>,
}

impl TranslationTask {
    pub(crate) fn cancelled(&self) -> bool {
        self.cancel.load(Ordering::Relaxed)
    }

    pub(crate) fn report(&self, done: usize, total: usize) {
        *self
            .progress
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner) = (done, total);
    }

    pub(crate) fn progress(&self) -> (usize, usize) {
        *self
            .progress
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }
}

/// 其它站点只有一页；统一成「条目 + 下一页 offset」。
pub(crate) fn one_page(
    result: Result<Vec<pholix_subtitle::service::Item>, String>,
) -> Result<(Vec<pholix_subtitle::service::Item>, Option<u32>), String> {
    result.map(|items| (items, None))
}

/// 片名 + 剧集标签 → 字幕查询；标签无法识别时退回片名解析。
pub(crate) fn subtitle_query(
    keyword: &str,
    episode_label: &str,
) -> pholix_subtitle::service::Query {
    let query = pholix_subtitle::service::Query::from_keyword(keyword);
    if episode_label.trim().is_empty() {
        return query;
    }
    query
        .with_episode_input(episode_label)
        .unwrap_or_else(|_| query.clone())
}

/// 字幕站清单：按 TV 排序（中文名、免密优先）与设置里的启用开关筛选；免密站默认启用，
/// 付费站配置有效 token 才启用。ASSRT 有 token 走 API，没有 token 时退回免密镜像页。
pub(crate) fn subtitle_searches(settings: &Settings) -> Vec<(&'static str, SubtitleSearch)> {
    use pholix_subtitle::service::Service;

    let mut searches: Vec<(&'static str, SubtitleSearch)> = Vec::new();
    if settings.subtitle_service_enabled(Service::Shooter) {
        searches.push(("Shooter", Box::new(|query| one_page(search_shooter(query)))));
    }
    if settings.subtitle_service_enabled(Service::Assrt) {
        let token = settings.subtitle_token(Service::Assrt).trim().to_owned();
        if token.is_empty() {
            searches.push((
                "ASSRT",
                Box::new(|query| one_page(search_assrt_mirror(query))),
            ));
        } else {
            searches.push((
                "ASSRT",
                Box::new(move |query| search_assrt_page(query, &token, 0)),
            ));
        }
    }
    if settings.subtitle_service_enabled(Service::Xunlei) {
        searches.push(("迅雷", Box::new(|query| one_page(search_xunlei(query)))));
    }
    if settings.subtitle_service_enabled(Service::Gestdown) {
        searches.push((
            "Gestdown",
            Box::new(|query| one_page(search_gestdown(query))),
        ));
    }
    if settings.subtitle_service_enabled(Service::Subtis) {
        searches.push(("Subtis", Box::new(|query| one_page(search_subtis(query)))));
    }
    if settings.subtitle_service_enabled(Service::SubtitleDb) {
        searches.push((
            "SubtitleDB",
            Box::new(|query| search_subtitle_db_page(query, 0)),
        ));
    }
    if settings.subtitle_service_ready(Service::OpenSubtitles) {
        let key = settings
            .subtitle_token(Service::OpenSubtitles)
            .trim()
            .to_owned();
        searches.push((
            "OpenSubtitles",
            Box::new(move |query| one_page(search_open_subtitles(query, &key))),
        ));
    }
    if settings.subtitle_service_ready(Service::Subdl) {
        let key = settings.subtitle_token(Service::Subdl).trim().to_owned();
        searches.push((
            "SubDL",
            Box::new(move |query| one_page(search_subdl(query, &key))),
        ));
    }
    if settings.subtitle_service_ready(Service::SubSource) {
        let key = settings
            .subtitle_token(Service::SubSource)
            .trim()
            .to_owned();
        searches.push((
            "SubSource",
            Box::new(move |query| one_page(search_sub_source(query, &key))),
        ));
    }
    searches
}

/// 字幕站搜索：原生并行，浏览器单线程顺序执行。单站失败不影响其他站；结果按 URL 去重。
pub(crate) fn fetch_online_subtitles(
    query: pholix_subtitle::service::Query,
    settings: &Settings,
) -> SubtitleBatch {
    let searches = subtitle_searches(settings);
    if searches.is_empty() {
        return Err(pholix_ui::t!("subtitle.err_services_disabled").to_owned());
    }
    #[cfg(not(target_arch = "wasm32"))]
    let outcomes = std::thread::scope(|scope| {
        searches
            .into_iter()
            .map(|(name, search)| {
                let query = query.clone();
                let handle = scope.spawn(move || search(&query));
                (
                    name,
                    handle.join().unwrap_or_else(|_| {
                        Err(pholix_ui::t!("subtitle.err_thread_exited").to_owned())
                    }),
                )
            })
            .collect::<Vec<_>>()
    });
    #[cfg(target_arch = "wasm32")]
    let outcomes = searches
        .into_iter()
        .map(|(name, search)| (name, search(&query)))
        .collect::<Vec<_>>();

    let mut found = Vec::new();
    let mut errors = Vec::new();
    let mut more = None;
    let mut seen = std::collections::HashSet::new();
    for (name, outcome) in outcomes {
        match outcome {
            Ok((items, next)) => {
                if let Some(offset) = next {
                    more = Some(match name {
                        "ASSRT" => SubtitleCursor::Assrt(query.clone(), offset),
                        _ => SubtitleCursor::SubtitleDb(query.clone(), offset),
                    });
                }
                for item in items {
                    let sub = sub_from_item(item);
                    if sub.url.is_empty() || !seen.insert(sub.url.clone()) {
                        continue;
                    }
                    found.push(sub);
                }
            }
            Err(error) => {
                errors.push(pholix_ui::tf!(
                    "subtitle.err_site_error",
                    ("site", &name),
                    ("error", &error)
                ));
            }
        }
    }
    if found.is_empty() {
        return Err(if errors.is_empty() {
            pholix_ui::t!("subtitle.err_not_found").to_owned()
        } else {
            errors.join(pholix_ui::t!("app.error_separator"))
        });
    }
    Ok((found, more))
}

pub(crate) fn sub_from_item(item: pholix_subtitle::service::Item) -> pholix_core::model::Sub {
    let format = pholix_subtitle::Format::detect(&item.name)
        .or_else(|| pholix_subtitle::Format::detect(&item.url))
        .map(format_name)
        .unwrap_or_default()
        .to_owned();
    let url = if item.url.is_empty()
        && item.service == pholix_subtitle::service::Service::OpenSubtitles
        && item.id > 0
    {
        pholix_subtitle::service::open_subtitles_placeholder(item.id)
    } else {
        item.url
    };
    pholix_core::model::Sub {
        url,
        name: item.name,
        lang: item.language,
        format,
        flag: 0,
    }
}

//! 应用数据 / 数据源数据 / 全部数据的导入导出（JSON 文件）。
//!
//! 设置页只记录待处理的导出/导入范围，`poll` 拿到 `Tx` 后再弹保存或选择文件对话框。

use super::*;
use serde::{Deserialize, Serialize};

/// 导出文件格式标识。
const FORMAT: &str = "pholix-data";
/// 导出文件格式版本；格式不兼容时直接拒绝导入。
const VERSION: u32 = 1;

/// 导入导出范围。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum DataScope {
    /// 应用数据：应用设置（不含数据源相关项）、播放历史与收藏。
    App,
    /// 数据源数据：配置地址、停用的片源与缓存的源配置/站点/直播列表。
    Sources,
    /// 全部数据：应用数据 + 数据源数据。
    All,
}

impl DataScope {
    fn label(self) -> &'static str {
        match self {
            Self::App => pholix_ui::t!("data.scope_app"),
            Self::Sources => pholix_ui::t!("data.scope_sources"),
            Self::All => pholix_ui::t!("data.scope_all"),
        }
    }

    fn file_stem(self) -> &'static str {
        match self {
            Self::App => "pholix-app",
            Self::Sources => "pholix-sources",
            Self::All => "pholix-all",
        }
    }
}

/// 设置页请求的数据导入导出；由 `poll` 消费并弹出文件对话框。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct PendingDataTransfer {
    pub(crate) scope: DataScope,
    pub(crate) import: bool,
}

/// 导出文件：按范围只写对应分节。
#[derive(Debug, Serialize, Deserialize)]
struct DataFile {
    format: String,
    version: u32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    app: Option<AppSection>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    sources: Option<SourceSection>,
}

/// 应用数据：设置、历史与收藏（历史/收藏已带年份/类别元数据）。
#[derive(Debug, Serialize, Deserialize)]
struct AppSection {
    settings: Settings,
    #[serde(default)]
    history: Vec<pholix_store::model::HistoryRecord>,
    #[serde(default)]
    keep: Vec<pholix_store::model::KeepRecord>,
}

/// 数据源数据：配置地址、停用片源与缓存的源配置/站点/直播列表。
#[derive(Debug, Serialize, Deserialize, Default)]
struct SourceSection {
    #[serde(default)]
    config_url: String,
    #[serde(default)]
    disabled_sites: Vec<String>,
    #[serde(default)]
    configs: Vec<pholix_store::model::ConfigRecord>,
    #[serde(default)]
    sites: Vec<pholix_store::model::SiteRecord>,
    #[serde(default)]
    live: Vec<pholix_store::model::LiveRecord>,
}

impl AppState {
    /// 设置页数据行触发的导入导出：只入队，等 `poll` 拿到 `Tx` 再弹对话框。
    pub(crate) fn queue_data_transfer(&mut self, scope: DataScope, import: bool) -> bool {
        self.pending_data_transfer = Some(PendingDataTransfer { scope, import });
        true
    }

    /// 导出指定范围的数据为 JSON 文本。
    pub(crate) fn export_data(&self, scope: DataScope) -> Result<String, String> {
        self.require_db()?;
        let file = DataFile {
            format: FORMAT.to_owned(),
            version: VERSION,
            app: matches!(scope, DataScope::App | DataScope::All).then(|| self.app_section()),
            sources: matches!(scope, DataScope::Sources | DataScope::All)
                .then(|| self.source_section()),
        };
        serde_json::to_string_pretty(&file).map_err(|error| error.to_string())
    }

    /// 按范围导入 JSON 数据；格式或范围不符时返回可读错误且不改动本机数据。
    pub(crate) fn import_data(&mut self, scope: DataScope, bytes: &[u8]) -> Result<(), String> {
        let file = parse_data_file(bytes)?;
        match scope {
            DataScope::App => {
                let app = file
                    .app
                    .ok_or_else(|| pholix_ui::t!("data.missing_app").to_owned())?;
                self.apply_app_section(app)?;
            }
            DataScope::Sources => {
                let sources = file
                    .sources
                    .ok_or_else(|| pholix_ui::t!("data.missing_sources").to_owned())?;
                self.apply_source_section(sources);
            }
            DataScope::All => {
                let missing = || pholix_ui::t!("data.missing_all").to_owned();
                let app = file.app.ok_or_else(missing)?;
                let sources = file.sources.ok_or_else(missing)?;
                self.apply_app_section(app)?;
                self.apply_source_section(sources);
            }
        }
        Ok(())
    }

    /// 弹出保存/选择文件对话框执行导入导出；结果写到设置页提示与日志。
    pub(crate) fn start_data_transfer(
        &mut self,
        pending: PendingDataTransfer,
        tx: &mut Tx,
    ) -> bool {
        let label = pending.scope.label();
        if pending.import {
            let options = rune::FileDialogOptions {
                title: pholix_ui::tf!("data.import_dialog_title", ("scope", &label)),
                ..Default::default()
            }
            .filter(pholix_ui::t!("data.filter"), &["json"]);
            let scope = pending.scope;
            tx.pick_file(options, move |state: &mut Self, result, tx: &mut Tx| {
                let handle = match result {
                    Ok(Some(handle)) => handle,
                    Ok(None) => return,
                    Err(error) => {
                        state
                            .settings
                            .set_note(pholix_ui::tf!("data.open_dialog_failed", ("error", &error)));
                        return;
                    }
                };
                let name = handle.name().to_owned();
                let bytes = match handle.read_bytes() {
                    Ok(bytes) => bytes,
                    Err(error) => {
                        state
                            .settings
                            .set_note(pholix_ui::tf!("data.read_failed", ("error", &error)));
                        return;
                    }
                };
                match state.import_data(scope, &bytes) {
                    Ok(()) => {
                        let note =
                            pholix_ui::tf!("data.imported", ("scope", &label), ("name", &name));
                        state.settings.set_note(note.clone());
                        state.push_log(note);
                    }
                    Err(error) => state
                        .settings
                        .set_note(pholix_ui::tf!("data.import_failed", ("error", &error))),
                }
                tx.request_poll();
            });
            return true;
        }
        let text = match self.export_data(pending.scope) {
            Ok(text) => text,
            Err(error) => {
                self.settings
                    .set_note(pholix_ui::tf!("data.export_failed", ("error", &error)));
                return true;
            }
        };
        let options = rune::FileDialogOptions {
            title: pholix_ui::tf!("data.export_dialog_title", ("scope", &label)),
            file_name: Some(format!(
                "{}-{}.json",
                pending.scope.file_stem(),
                export_date()
            )),
            ..Default::default()
        }
        .filter(pholix_ui::t!("data.filter"), &["json"]);
        tx.pick_save_file(options, move |state: &mut Self, result, tx: &mut Tx| {
            let handle = match result {
                Ok(Some(handle)) => handle,
                Ok(None) => return,
                Err(error) => {
                    state
                        .settings
                        .set_note(pholix_ui::tf!("data.save_dialog_failed", ("error", &error)));
                    return;
                }
            };
            match handle.write_bytes(text.as_bytes()) {
                Ok(()) => {
                    let note = pholix_ui::tf!(
                        "data.exported",
                        ("scope", &label),
                        ("name", &handle.name())
                    );
                    state.settings.set_note(note.clone());
                    state.push_log(note);
                }
                Err(error) => state
                    .settings
                    .set_note(pholix_ui::tf!("data.write_failed", ("error", &error))),
            }
            tx.request_poll();
        });
        true
    }

    #[cfg(not(target_arch = "wasm32"))]
    fn require_db(&self) -> Result<(), String> {
        if self.history_db.0.is_none() {
            return Err(pholix_ui::t!("data.err_no_db").to_owned());
        }
        Ok(())
    }

    #[cfg(target_arch = "wasm32")]
    fn require_db(&self) -> Result<(), String> {
        Ok(())
    }

    fn app_section(&self) -> AppSection {
        let mut settings = self.settings.settings();
        // 数据源相关设置随「数据源数据」走，不写进应用数据。
        settings.config_url.clear();
        settings.disabled_sites.clear();
        settings.site_health.clear();
        AppSection {
            settings,
            history: self.history_db.all_histories(),
            keep: self.history_db.all_keeps(),
        }
    }

    fn source_section(&self) -> SourceSection {
        let settings = self.settings.settings();
        SourceSection {
            config_url: settings.config_url.clone(),
            disabled_sites: settings.disabled_sites.clone(),
            configs: self.history_db.all_configs(),
            sites: self.history_db.all_sites(),
            live: self.history_db.all_live(),
        }
    }

    fn apply_app_section(&mut self, app: AppSection) -> Result<(), String> {
        self.require_db()?;
        let local = self.settings.settings();
        let mut next = app.settings;
        // 应用数据不携带数据源设置：保留本机的配置地址、停用片源与运行时字段。
        next.config_url = local.config_url;
        next.disabled_sites = local.disabled_sites;
        next.site_health = local.site_health;
        next.config_subtitle_tokens = local.config_subtitle_tokens;
        next.config_translation = local.config_translation;
        self.settings.replace_settings(next);
        self.apply_settings_changed();
        self.history_db.replace_histories(&app.history);
        self.history_db.replace_keeps(&app.keep);
        self.history_state = None;
        self.favorites_state = None;
        self.sync_card_favorites();
        self.refresh_home_history();
        Ok(())
    }

    fn apply_source_section(&mut self, sources: SourceSection) {
        let mut settings = self.settings.settings();
        settings.config_url = sources.config_url;
        settings.disabled_sites = sources.disabled_sites;
        settings.site_health.clear();
        self.settings.replace_settings(settings.clone());
        save_settings(settings);
        self.history_db
            .replace_sources(&sources.configs, &sources.sites, &sources.live);
        #[cfg(not(target_arch = "wasm32"))]
        if let Some(config) = cached_config(&sources.configs, &self.settings.settings().config_url)
        {
            self.adopt_config(config);
            return;
        }
        self.reload_config();
    }
}

/// 解析并校验导出文件；先核对格式与版本，再解析正文。
fn parse_data_file(bytes: &[u8]) -> Result<DataFile, String> {
    let text =
        std::str::from_utf8(bytes).map_err(|_| pholix_ui::t!("data.invalid_format").to_owned())?;
    let value: serde_json::Value =
        serde_json::from_str(text).map_err(|_| pholix_ui::t!("data.invalid_format").to_owned())?;
    if value.get("format").and_then(serde_json::Value::as_str) != Some(FORMAT) {
        return Err(pholix_ui::t!("data.invalid_format").to_owned());
    }
    let version = value
        .get("version")
        .and_then(serde_json::Value::as_u64)
        .unwrap_or(0);
    if version != u64::from(VERSION) {
        return Err(pholix_ui::tf!(
            "data.unsupported_version",
            ("version", &version)
        ));
    }
    serde_json::from_value(value).map_err(|_| pholix_ui::t!("data.invalid_format").to_owned())
}

/// 导出文件名里的日期：`yyyy-MM-dd`。
#[cfg(not(target_arch = "wasm32"))]
fn export_date() -> String {
    pholix_store::backup_file::today()
}

/// 导出文件名里的日期：`yyyy-MM-dd`。
#[cfg(target_arch = "wasm32")]
fn export_date() -> String {
    let now = js_sys::Date::new_0();
    format!(
        "{:04}-{:02}-{:02}",
        now.get_full_year(),
        now.get_month() + 1,
        now.get_date()
    )
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, reason = "测试断言用 unwrap 失败即失败")]

    use super::*;
    use pholix_store::model::{ConfigRecord, HistoryRecord, KeepRecord, LiveRecord, SiteRecord};

    fn state_with(database: pholix_store::Database) -> AppState {
        AppState {
            history_db: LocalDb(Some(database)),
            ..AppState::default()
        }
    }

    fn source_config_json() -> String {
        serde_json::to_string(&VodConfig {
            sites: vec![Site {
                key: "demo".to_owned(),
                name: "演示".to_owned(),
                api: "https://example.com/api".to_owned(),
                ..Site::default()
            }],
            ..VodConfig::default()
        })
        .unwrap()
    }

    #[test]
    fn app_data_round_trips_settings_history_and_favorites_without_sources() {
        let db = pholix_store::Database::open_in_memory().unwrap();
        db.save_history(&HistoryRecord {
            key: "a".into(),
            vod_name: Some("影片".into()),
            create_time: 10,
            vod_year: Some("2025".into()),
            type_name: Some("剧情".into()),
            ..HistoryRecord::default()
        })
        .unwrap();
        db.save_keep(&KeepRecord {
            key: "k".into(),
            vod_name: Some("收藏".into()),
            create_time: 20,
            vod_year: Some("2024".into()),
            type_name: Some("喜剧".into()),
            ..KeepRecord::default()
        })
        .unwrap();
        db.save_config(&ConfigRecord {
            url: Some("https://source.example/c.json".into()),
            ..ConfigRecord::default()
        })
        .unwrap();
        let mut state = state_with(db);
        state.settings.replace_settings(Settings {
            theme: 2,
            danmaku: false,
            library_group_month: true,
            library_sort_desc: false,
            config_url: "https://source.example/c.json".into(),
            disabled_sites: vec!["s1".into()],
            site_health: std::collections::BTreeMap::from([("s1".to_owned(), true)]),
            config_subtitle_tokens: std::collections::BTreeMap::from([(
                "SUBDL".to_owned(),
                "token".to_owned(),
            )]),
            ..Settings::default()
        });

        let text = state.export_data(DataScope::App).unwrap();
        let json: serde_json::Value = serde_json::from_str(&text).unwrap();
        assert_eq!(json["format"], FORMAT);
        assert_eq!(json["version"], VERSION);
        assert!(json.get("sources").is_none(), "应用数据不带数据源分节");
        assert_eq!(
            json["app"]["settings"]["config_url"], "",
            "数据源设置不写进应用数据"
        );
        assert_eq!(
            json["app"]["settings"]["disabled_sites"],
            serde_json::json!([])
        );
        assert_eq!(json["app"]["history"][0]["vodYear"], "2025");
        assert_eq!(json["app"]["history"][0]["typeName"], "剧情");
        assert_eq!(json["app"]["keep"][0]["vodYear"], "2024");
        assert_eq!(json["app"]["keep"][0]["typeName"], "喜剧");

        // 导入到另一台设备：本机数据源设置与运行时字段保留。
        let target_db = pholix_store::Database::open_in_memory().unwrap();
        target_db
            .save_config(&ConfigRecord {
                url: Some("https://local.example/c.json".into()),
                ..ConfigRecord::default()
            })
            .unwrap();
        target_db
            .save_history(&HistoryRecord {
                key: "old".into(),
                vod_name: Some("旧历史".into()),
                create_time: 1,
                ..HistoryRecord::default()
            })
            .unwrap();
        let mut target = state_with(target_db);
        target.settings.replace_settings(Settings {
            config_url: "https://local.example/c.json".into(),
            disabled_sites: vec!["local".into()],
            site_health: std::collections::BTreeMap::from([("local".to_owned(), false)]),
            config_subtitle_tokens: std::collections::BTreeMap::from([(
                "SUBDL".to_owned(),
                "local-token".to_owned(),
            )]),
            ..Settings::default()
        });

        target.import_data(DataScope::App, text.as_bytes()).unwrap();
        let applied = target.settings.settings();
        assert_eq!(applied.theme, 2);
        assert!(!applied.danmaku);
        assert!(applied.library_group_month);
        assert!(!applied.library_sort_desc);
        assert_eq!(applied.config_url, "https://local.example/c.json");
        assert_eq!(applied.disabled_sites, vec!["local".to_owned()]);
        assert_eq!(
            applied
                .config_subtitle_tokens
                .get("SUBDL")
                .map(String::as_str),
            Some("local-token")
        );
        assert!(applied.site_health.contains_key("local"));
        let db = target.history_db.0.as_ref().unwrap();
        let histories = db.all_histories().unwrap();
        assert_eq!(histories.len(), 1);
        assert_eq!(histories[0].key, "a");
        assert_eq!(histories[0].vod_year.as_deref(), Some("2025"));
        assert_eq!(histories[0].type_name.as_deref(), Some("剧情"));
        let keeps = db.keeps().unwrap();
        assert_eq!(keeps.len(), 1);
        assert_eq!(keeps[0].key, "k");
        assert_eq!(keeps[0].vod_year.as_deref(), Some("2024"));
        assert_eq!(keeps[0].type_name.as_deref(), Some("喜剧"));
        let configs = db.all_configs().unwrap();
        assert_eq!(configs.len(), 1, "数据源缓存不被应用数据导入改动");
        assert_eq!(
            configs[0].url.as_deref(),
            Some("https://local.example/c.json")
        );
    }

    #[test]
    fn source_data_round_trips_sources_without_touching_app_data() {
        let db = pholix_store::Database::open_in_memory().unwrap();
        db.save_config(&ConfigRecord {
            url: Some("https://source.example/c.json".into()),
            json: Some(source_config_json()),
            name: Some("当前配置".into()),
            ..ConfigRecord::default()
        })
        .unwrap();
        db.save_site(&SiteRecord {
            key: "s1".into(),
            searchable: Some(1),
            changeable: Some(0),
        })
        .unwrap();
        db.save_live(&LiveRecord {
            name: "直播源".into(),
            keep: Some("https://live.example/list.m3u".into()),
            boot: true,
            pass: false,
        })
        .unwrap();
        db.save_history(&HistoryRecord {
            key: "h".into(),
            vod_name: Some("历史".into()),
            create_time: 5,
            ..HistoryRecord::default()
        })
        .unwrap();
        let mut state = state_with(db);
        state.settings.replace_settings(Settings {
            config_url: "https://source.example/c.json".into(),
            disabled_sites: vec!["s1".into()],
            theme: 1,
            ..Settings::default()
        });

        let text = state.export_data(DataScope::Sources).unwrap();
        let json: serde_json::Value = serde_json::from_str(&text).unwrap();
        assert!(json.get("app").is_none(), "数据源数据不带应用分节");
        assert_eq!(
            json["sources"]["config_url"],
            "https://source.example/c.json"
        );
        assert_eq!(json["sources"]["disabled_sites"], serde_json::json!(["s1"]));
        assert_eq!(
            json["sources"]["configs"][0]["url"],
            "https://source.example/c.json"
        );
        assert_eq!(json["sources"]["sites"][0]["key"], "s1");
        assert_eq!(json["sources"]["live"][0]["name"], "直播源");

        let target_db = pholix_store::Database::open_in_memory().unwrap();
        target_db
            .save_config(&ConfigRecord {
                url: Some("https://old.example/c.json".into()),
                ..ConfigRecord::default()
            })
            .unwrap();
        target_db
            .save_site(&SiteRecord {
                key: "old".into(),
                ..SiteRecord::default()
            })
            .unwrap();
        target_db
            .save_history(&HistoryRecord {
                key: "keep-me".into(),
                vod_name: Some("保留".into()),
                create_time: 6,
                ..HistoryRecord::default()
            })
            .unwrap();
        let mut target = state_with(target_db);
        target.settings.replace_settings(Settings {
            config_url: "https://old.example/c.json".into(),
            disabled_sites: vec!["old".into()],
            theme: 2,
            ..Settings::default()
        });

        target
            .import_data(DataScope::Sources, text.as_bytes())
            .unwrap();
        let applied = target.settings.settings();
        assert_eq!(applied.config_url, "https://source.example/c.json");
        assert_eq!(applied.disabled_sites, vec!["s1".to_owned()]);
        assert_eq!(applied.theme, 2, "应用设置不被数据源导入改动");
        let db = target.history_db.0.as_ref().unwrap();
        let configs = db.all_configs().unwrap();
        assert_eq!(configs.len(), 1);
        assert_eq!(
            configs[0].url.as_deref(),
            Some("https://source.example/c.json")
        );
        assert_eq!(db.all_sites().unwrap()[0].key, "s1");
        assert_eq!(db.all_live().unwrap()[0].name, "直播源");
        assert!(
            db.history("keep-me").unwrap().is_some(),
            "应用历史不被数据源导入改动"
        );
    }

    #[test]
    fn all_data_round_trips_both_sections() {
        let db = pholix_store::Database::open_in_memory().unwrap();
        db.save_config(&ConfigRecord {
            url: Some("https://source.example/c.json".into()),
            json: Some(source_config_json()),
            ..ConfigRecord::default()
        })
        .unwrap();
        db.save_history(&HistoryRecord {
            key: "h".into(),
            vod_name: Some("历史".into()),
            create_time: 5,
            vod_year: Some("2026".into()),
            type_name: Some("悬疑".into()),
            ..HistoryRecord::default()
        })
        .unwrap();
        let mut state = state_with(db);
        state.settings.replace_settings(Settings {
            config_url: "https://source.example/c.json".into(),
            disabled_sites: vec!["s1".into()],
            library_group_month: true,
            library_sort_desc: false,
            theme: 2,
            ..Settings::default()
        });

        let text = state.export_data(DataScope::All).unwrap();
        let json: serde_json::Value = serde_json::from_str(&text).unwrap();
        assert!(json.get("app").is_some());
        assert!(json.get("sources").is_some());

        let mut target = state_with(pholix_store::Database::open_in_memory().unwrap());
        target.import_data(DataScope::All, text.as_bytes()).unwrap();
        let applied = target.settings.settings();
        assert_eq!(applied.config_url, "https://source.example/c.json");
        assert_eq!(applied.disabled_sites, vec!["s1".to_owned()]);
        assert!(applied.library_group_month);
        assert!(!applied.library_sort_desc);
        assert_eq!(applied.theme, 2);
        let db = target.history_db.0.as_ref().unwrap();
        let histories = db.all_histories().unwrap();
        assert_eq!(histories.len(), 1);
        assert_eq!(histories[0].vod_year.as_deref(), Some("2026"));
        assert_eq!(histories[0].type_name.as_deref(), Some("悬疑"));
        assert_eq!(
            db.all_configs().unwrap()[0].url.as_deref(),
            Some("https://source.example/c.json")
        );
    }

    #[test]
    fn import_rejects_invalid_or_mismatched_files_without_changing_data() {
        let db = pholix_store::Database::open_in_memory().unwrap();
        db.save_history(&HistoryRecord {
            key: "h".into(),
            vod_name: Some("历史".into()),
            create_time: 5,
            ..HistoryRecord::default()
        })
        .unwrap();
        let mut state = state_with(db);

        let error = state.import_data(DataScope::App, b"not json").unwrap_err();
        assert_eq!(error, pholix_ui::t!("data.invalid_format"));
        let wrong_format = br#"{"format":"other","version":1,"app":{}}"#;
        assert_eq!(
            state.import_data(DataScope::App, wrong_format).unwrap_err(),
            pholix_ui::t!("data.invalid_format")
        );
        let wrong_version = br#"{"format":"pholix-data","version":99,"app":{}}"#;
        let error = state
            .import_data(DataScope::App, wrong_version)
            .unwrap_err();
        assert!(error.contains("99"), "版本错误提示带上版本号");

        let app_only = state.export_data(DataScope::App).unwrap();
        assert_eq!(
            state
                .import_data(DataScope::Sources, app_only.as_bytes())
                .unwrap_err(),
            pholix_ui::t!("data.missing_sources")
        );
        let sources_only = state.export_data(DataScope::Sources).unwrap();
        assert_eq!(
            state
                .import_data(DataScope::All, sources_only.as_bytes())
                .unwrap_err(),
            pholix_ui::t!("data.missing_all")
        );
        // 失败导入不能改动已有数据。
        let histories = state
            .history_db
            .0
            .as_ref()
            .unwrap()
            .all_histories()
            .unwrap();
        assert_eq!(histories.len(), 1);
        assert_eq!(histories[0].key, "h");
    }
}

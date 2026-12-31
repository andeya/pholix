//! 本地落盘：设置、备份与配置路径。

use super::*;

/// 偏好文件：`PHOLIX_SETTINGS` 优先，否则与数据库同目录。
#[cfg(not(target_arch = "wasm32"))]
pub(crate) fn settings_path() -> Option<std::path::PathBuf> {
    if cfg!(test) {
        return None;
    }
    if let Ok(path) = std::env::var("PHOLIX_SETTINGS")
        && !path.trim().is_empty()
    {
        return Some(path.into());
    }
    history_path().and_then(|path| path.parent().map(|parent| parent.join("settings.json")))
}
/// 备份目录：与数据库同级的 `backup/`。
#[cfg(not(target_arch = "wasm32"))]
pub(crate) fn backup_dir() -> Option<std::path::PathBuf> {
    history_path()?.parent().map(|parent| parent.join("backup"))
}
/// 把本机数据 POST 到目标设备：要求 200 且正文为 `OK`。
#[cfg(not(target_arch = "wasm32"))]
pub(crate) fn post_sync(
    device: &str,
    kind: pholix_remote::SyncKind,
    force: bool,
    form: &[(String, String)],
) -> Result<(), String> {
    let type_name = match kind {
        pholix_remote::SyncKind::History => "history",
        pholix_remote::SyncKind::Keep => "keep",
    };
    let mut url = format!("{device}/action?do=sync&mode=0&type={type_name}");
    if force {
        url.push_str("&force=true");
    }
    let client = pholix_net::http::HttpClient::new(&pholix_net::http::ClientConfig::default())
        .map_err(|error| error.to_string())?;
    let mut request = pholix_net::http::Request::new(url);
    request.options.method = "POST".to_owned();
    request.options.headers.insert(
        "Content-Type".to_owned(),
        "application/x-www-form-urlencoded".to_owned(),
    );
    request.options.body = Some(pholix_net::options::form_encode(form));
    let response = client
        .execute(&request)
        .map_err(|error| error.to_string())?;
    if !response.is_success() {
        return Err(format!("HTTP {}", response.status));
    }
    if response.text().trim() != "OK" {
        return Err(pholix_ui::t!("remote.invalid_sync_response").to_owned());
    }
    Ok(())
}
/// 把本地偏好映射成备份的 `prefers` 字段。
#[cfg(not(target_arch = "wasm32"))]
pub(crate) fn backup_prefs(
    settings: Settings,
) -> std::collections::BTreeMap<String, serde_json::Value> {
    use serde_json::Value;
    let mut prefs = std::collections::BTreeMap::new();
    prefs.insert("danmaku".to_owned(), Value::Bool(settings.danmaku));
    prefs.insert("subtitle".to_owned(), Value::Bool(settings.subtitle));
    prefs.insert(
        "speed".to_owned(),
        serde_json::Number::from_f64(f64::from(settings.speed)).map_or(Value::Null, Value::Number),
    );
    prefs.insert(
        "cast_receive".to_owned(),
        Value::Bool(settings.cast_receive),
    );
    prefs
}
/// 读取偏好；缺失、损坏或倍速越界时回落默认值。
pub(crate) fn load_settings() -> Settings {
    #[cfg(target_arch = "wasm32")]
    {
        let Some(text) =
            web_storage().and_then(|storage| storage.get_item(WEB_SETTINGS_KEY).ok().flatten())
        else {
            return Settings::default();
        };
        let mut settings: Settings = serde_json::from_str(&text).unwrap_or_default();
        if !settings.speed.is_finite()
            || !(pholix_feature_settings::SPEED_MIN..=pholix_feature_settings::SPEED_MAX)
                .contains(&settings.speed)
        {
            settings.speed = 1.0;
        }
        settings
    }
    #[cfg(not(target_arch = "wasm32"))]
    {
        let Some(text) = settings_path().and_then(|path| std::fs::read_to_string(path).ok()) else {
            return Settings::default();
        };
        let mut settings: Settings = serde_json::from_str(&text).unwrap_or_default();
        if !settings.speed.is_finite()
            || !(pholix_feature_settings::SPEED_MIN..=pholix_feature_settings::SPEED_MAX)
                .contains(&settings.speed)
        {
            settings.speed = 1.0;
        }
        settings
    }
}
/// 写入偏好；无路径或写入失败时保持静默，下一轮启动回落默认值。
#[cfg(not(target_arch = "wasm32"))]
pub(crate) fn save_settings(settings: Settings) {
    let Some(path) = settings_path() else {
        return;
    };
    if let Some(parent) = path.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    if let Ok(text) = serde_json::to_string_pretty(&settings) {
        let _ = std::fs::write(path, text);
    }
}
#[cfg(not(target_arch = "wasm32"))]
pub(crate) fn chatgpt_account_path() -> Option<std::path::PathBuf> {
    if cfg!(test) {
        return None;
    }
    catalog::data_dir().map(|dir| dir.join("chatgpt-account.json"))
}
/// 读取保存的 ChatGPT 账号；缺失或损坏时新建并落盘固定 host_id。
pub(crate) fn load_chatgpt_account() -> pholix_subtitle::translate::chatgpt::AccountState {
    use pholix_subtitle::translate::chatgpt::AccountState;
    #[cfg(not(target_arch = "wasm32"))]
    if let Some(path) = chatgpt_account_path()
        && let Ok(text) = std::fs::read_to_string(path)
        && let Some(state) = AccountState::from_json(&text)
    {
        return state;
    }
    #[cfg(target_arch = "wasm32")]
    if let Some(storage) = web_storage()
        && let Ok(Some(text)) = storage.get_item(WEB_CHATGPT_KEY)
        && let Some(state) = AccountState::from_json(&text)
    {
        return state;
    }
    let state = AccountState::new(&format!("urn:uuid:{}", new_chatgpt_host_id()));
    save_chatgpt_account(&state);
    state
}
pub(crate) fn save_chatgpt_account(state: &pholix_subtitle::translate::chatgpt::AccountState) {
    let text = state.to_json();
    #[cfg(not(target_arch = "wasm32"))]
    if let Some(path) = chatgpt_account_path() {
        if let Some(parent) = path.parent() {
            let _ = std::fs::create_dir_all(parent);
        }
        let temp = path.with_extension("json.tmp");
        if std::fs::write(&temp, &text).is_ok() {
            let _ = std::fs::rename(&temp, path);
        }
    }
    #[cfg(target_arch = "wasm32")]
    if let Some(storage) = web_storage() {
        let _ = storage.set_item(WEB_CHATGPT_KEY, &text);
    }
}

/// Web 历史与收藏：`localStorage` 里的 JSON 数组，语义对齐 SQLite 表。
#[cfg(target_arch = "wasm32")]
pub(crate) const WEB_HISTORY_KEY: &str = "pholix.history";
#[cfg(target_arch = "wasm32")]
pub(crate) const WEB_KEEPS_KEY: &str = "pholix.keeps";

#[cfg(target_arch = "wasm32")]
pub(crate) fn web_records<T: serde::de::DeserializeOwned>(key: &str) -> Vec<T> {
    web_storage()
        .and_then(|storage| storage.get_item(key).ok().flatten())
        .and_then(|text| serde_json::from_str(&text).ok())
        .unwrap_or_default()
}

#[cfg(target_arch = "wasm32")]
pub(crate) fn web_store_records<T: serde::Serialize>(key: &str, records: &[T]) {
    let Some(storage) = web_storage() else {
        return;
    };
    if let Ok(text) = serde_json::to_string(records) {
        let _ = storage.set_item(key, &text);
    }
}

/// 压缩包字幕：站点给的是 zip（SubDL/SubSource），需下载后解压。
pub(crate) fn is_zip_track(sub: &pholix_core::model::Sub) -> bool {
    sub.name.to_ascii_lowercase().ends_with(".zip")
        || sub.url.to_ascii_lowercase().ends_with(".zip")
}

/// 每次安装只生成一次的 DLNA UDN；缺 `uuid:` 前缀。
#[cfg(not(target_arch = "wasm32"))]
pub(crate) fn new_renderer_uuid() -> String {
    use std::hash::{BuildHasher, Hasher};

    let mut first = std::collections::hash_map::RandomState::new().build_hasher();
    first.write_u128(
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |value| value.as_nanos()),
    );
    first.write_u32(std::process::id());
    let seed = first.finish();
    let mut second = std::collections::hash_map::RandomState::new().build_hasher();
    second.write_u64(seed);
    format!("uuid:{seed:016x}-{:016x}", second.finish())
}

/// TV 遥控 `/remote` 的播放会话 key：每次起播生成 32 位小写十六进制。
#[cfg(not(target_arch = "wasm32"))]
pub(crate) fn new_media_key() -> String {
    use std::hash::{BuildHasher, Hasher};

    let mut first = std::collections::hash_map::RandomState::new().build_hasher();
    first.write_u128(
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |value| value.as_nanos()),
    );
    first.write_u32(std::process::id());
    let seed = first.finish();
    let mut second = std::collections::hash_map::RandomState::new().build_hasher();
    second.write_u64(seed);
    format!("{seed:016x}{:016x}", second.finish())
}

/// 毫秒时间戳；历史表保持一致用 Unix 毫秒。
/// 历史页只展示最近 60 天。
pub(crate) const HISTORY_RETENTION_MS: i64 = 60 * 24 * 60 * 60 * 1000;

/// wasm 没有系统时钟（`std::time::SystemTime` 直接 panic），改读浏览器 `Date`。
pub(crate) fn now_millis() -> i64 {
    #[cfg(target_arch = "wasm32")]
    {
        js_sys::Date::now() as i64
    }
    #[cfg(not(target_arch = "wasm32"))]
    {
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |value| {
                i64::try_from(value.as_millis()).unwrap_or(i64::MAX)
            })
    }
}

/// 数据库候选：显式环境变量，再用户数据目录，最后当前目录。
#[cfg(not(target_arch = "wasm32"))]
pub(crate) fn history_path() -> Option<std::path::PathBuf> {
    let mut paths = Vec::new();
    if let Ok(path) = std::env::var("PHOLIX_DB")
        && !path.trim().is_empty()
    {
        paths.push(std::path::PathBuf::from(path));
    }
    if let Ok(home) = std::env::var("HOME") {
        paths.push(
            std::path::PathBuf::from(home)
                .join(".local/share/pholix")
                .join("pholix.db"),
        );
    }
    paths.push(std::path::PathBuf::from(
        "/data/user/0/dev.pholix.app/files/pholix.db",
    ));
    paths.push(std::path::PathBuf::from("pholix.db"));
    paths.into_iter().find(|path| {
        if let Some(parent) = path.parent() {
            let _ = std::fs::create_dir_all(parent);
        }
        pholix_store::Database::open(path).is_ok()
    })
}

impl fmt::Debug for Wake {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Wake")
    }
}

#[cfg(not(target_arch = "wasm32"))]
pub(crate) struct LocalDb(pub(crate) Option<pholix_store::Database>);

#[cfg(target_arch = "wasm32")]
#[derive(Debug, Default)]
pub(crate) struct LocalDb;

#[cfg(not(target_arch = "wasm32"))]
impl fmt::Debug for LocalDb {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("LocalDb")
            .field("open", &self.0.is_some())
            .finish()
    }
}

impl LocalDb {
    #[cfg(not(target_arch = "wasm32"))]
    pub(crate) fn open() -> Self {
        if cfg!(test) {
            return Self(None);
        }
        let Some(path) = history_path() else {
            return Self(None);
        };
        Self(pholix_store::Database::open(&path).ok())
    }

    #[cfg(target_arch = "wasm32")]
    pub(crate) fn open() -> Self {
        Self
    }

    #[cfg(not(target_arch = "wasm32"))]
    pub(crate) fn load(&self, key: &str) -> Option<pholix_store::model::HistoryRecord> {
        self.0.as_ref()?.history(key).ok().flatten()
    }

    #[cfg(target_arch = "wasm32")]
    pub(crate) fn load(&self, key: &str) -> Option<pholix_store::model::HistoryRecord> {
        web_records::<pholix_store::model::HistoryRecord>(WEB_HISTORY_KEY)
            .into_iter()
            .find(|record| record.key == key)
    }

    #[cfg(not(target_arch = "wasm32"))]
    pub(crate) fn recent(&self) -> Option<Vec<pholix_store::model::HistoryRecord>> {
        let since = now_millis().saturating_sub(HISTORY_RETENTION_MS);
        self.0.as_ref()?.histories(0, since).ok()
    }

    #[cfg(target_arch = "wasm32")]
    pub(crate) fn recent(&self) -> Option<Vec<pholix_store::model::HistoryRecord>> {
        let since = now_millis().saturating_sub(HISTORY_RETENTION_MS);
        let mut records: Vec<_> =
            web_records::<pholix_store::model::HistoryRecord>(WEB_HISTORY_KEY)
                .into_iter()
                .filter(|record| record.cid == 0 && record.create_time >= since)
                .collect();
        records.sort_by_key(|record| std::cmp::Reverse(record.create_time));
        records.truncate(60);
        Some(records)
    }

    #[cfg(not(target_arch = "wasm32"))]
    pub(crate) fn recent_count(&self) -> Option<usize> {
        let since = now_millis().saturating_sub(HISTORY_RETENTION_MS);
        let count = self.0.as_ref()?.histories_count(0, since).ok()?;
        usize::try_from(count).ok()
    }

    #[cfg(target_arch = "wasm32")]
    pub(crate) fn recent_count(&self) -> Option<usize> {
        let since = now_millis().saturating_sub(HISTORY_RETENTION_MS);
        Some(
            web_records::<pholix_store::model::HistoryRecord>(WEB_HISTORY_KEY)
                .into_iter()
                .filter(|record| record.cid == 0 && record.create_time >= since)
                .take(60)
                .count(),
        )
    }

    #[cfg(not(target_arch = "wasm32"))]
    pub(crate) fn named(&self, name: &str) -> Vec<pholix_store::model::HistoryRecord> {
        self.0
            .as_ref()
            .and_then(|database| database.histories_named(0, name).ok())
            .unwrap_or_default()
    }

    #[cfg(target_arch = "wasm32")]
    pub(crate) fn named(&self, name: &str) -> Vec<pholix_store::model::HistoryRecord> {
        let mut records: Vec<_> =
            web_records::<pholix_store::model::HistoryRecord>(WEB_HISTORY_KEY)
                .into_iter()
                .filter(|record| record.cid == 0 && record.vod_name.as_deref() == Some(name))
                .collect();
        records.sort_by_key(|record| std::cmp::Reverse(record.create_time));
        records
    }

    #[cfg(not(target_arch = "wasm32"))]
    pub(crate) fn all_histories(&self) -> Vec<pholix_store::model::HistoryRecord> {
        self.0
            .as_ref()
            .and_then(|database| database.all_histories().ok())
            .unwrap_or_default()
    }

    #[cfg(target_arch = "wasm32")]
    pub(crate) fn all_histories(&self) -> Vec<pholix_store::model::HistoryRecord> {
        web_records::<pholix_store::model::HistoryRecord>(WEB_HISTORY_KEY)
    }

    /// 全部收藏（点播与直播），数据导出用。
    pub(crate) fn all_keeps(&self) -> Vec<pholix_store::model::KeepRecord> {
        #[cfg(not(target_arch = "wasm32"))]
        {
            self.0
                .as_ref()
                .and_then(|database| database.keeps().ok())
                .unwrap_or_default()
        }
        #[cfg(target_arch = "wasm32")]
        {
            web_records::<pholix_store::model::KeepRecord>(WEB_KEEPS_KEY)
        }
    }

    #[cfg(not(target_arch = "wasm32"))]
    pub(crate) fn all_vod_keeps(&self) -> Vec<pholix_store::model::KeepRecord> {
        self.0
            .as_ref()
            .and_then(|database| database.keeps().ok())
            .unwrap_or_default()
            .into_iter()
            .filter(|record| record.kind == 0)
            .collect()
    }

    #[cfg(not(target_arch = "wasm32"))]
    pub(crate) fn keeps(&self, kind: i32) -> Option<Vec<pholix_store::model::KeepRecord>> {
        Some(
            self.0
                .as_ref()?
                .keeps()
                .ok()?
                .into_iter()
                .filter(|record| record.kind == kind)
                .collect(),
        )
    }

    #[cfg(target_arch = "wasm32")]
    pub(crate) fn keeps(&self, kind: i32) -> Option<Vec<pholix_store::model::KeepRecord>> {
        let mut records: Vec<_> = web_records::<pholix_store::model::KeepRecord>(WEB_KEEPS_KEY)
            .into_iter()
            .filter(|record| record.kind == kind)
            .collect();
        records.sort_by_key(|record| std::cmp::Reverse(record.create_time));
        Some(records)
    }

    #[cfg(not(target_arch = "wasm32"))]
    pub(crate) fn keeps_count(&self, kind: i32) -> Option<usize> {
        let count = self.0.as_ref()?.keeps_count(kind).ok()?;
        usize::try_from(count).ok()
    }

    #[cfg(target_arch = "wasm32")]
    pub(crate) fn keeps_count(&self, kind: i32) -> Option<usize> {
        Some(
            web_records::<pholix_store::model::KeepRecord>(WEB_KEEPS_KEY)
                .into_iter()
                .filter(|record| record.kind == kind)
                .count(),
        )
    }

    #[cfg(not(target_arch = "wasm32"))]
    pub(crate) fn is_favorite(&self, key: &str) -> bool {
        self.0
            .as_ref()
            .is_some_and(|database| database.keep(key).ok().flatten().is_some())
    }

    #[cfg(target_arch = "wasm32")]
    pub(crate) fn is_favorite(&self, key: &str) -> bool {
        web_records::<pholix_store::model::KeepRecord>(WEB_KEEPS_KEY)
            .iter()
            .any(|record| record.key == key)
    }

    #[cfg(not(target_arch = "wasm32"))]
    pub(crate) fn set_favorite(&self, record: &pholix_store::model::KeepRecord) {
        if let Some(database) = self.0.as_ref() {
            let _ = database.save_keep(record);
        }
    }

    #[cfg(target_arch = "wasm32")]
    pub(crate) fn set_favorite(&self, record: &pholix_store::model::KeepRecord) {
        let mut records = web_records::<pholix_store::model::KeepRecord>(WEB_KEEPS_KEY);
        records.retain(|item| item.key != record.key);
        records.push(record.clone());
        web_store_records(WEB_KEEPS_KEY, &records);
    }

    #[cfg(not(target_arch = "wasm32"))]
    pub(crate) fn clear_favorite(&self, key: &str) {
        if let Some(database) = self.0.as_ref() {
            let _ = database.delete_keep(key);
        }
    }

    #[cfg(target_arch = "wasm32")]
    pub(crate) fn clear_favorite(&self, key: &str) {
        self.delete_keep(key);
    }

    #[cfg(not(target_arch = "wasm32"))]
    pub(crate) fn delete_history(&self, key: &str) {
        if let Some(database) = self.0.as_ref() {
            let _ = database.delete_history(0, key);
        }
    }

    #[cfg(target_arch = "wasm32")]
    pub(crate) fn delete_history(&self, key: &str) {
        let mut records = web_records::<pholix_store::model::HistoryRecord>(WEB_HISTORY_KEY);
        records.retain(|record| !(record.cid == 0 && record.key == key));
        web_store_records(WEB_HISTORY_KEY, &records);
    }

    #[cfg(not(target_arch = "wasm32"))]
    pub(crate) fn delete_keep(&self, key: &str) {
        if let Some(database) = self.0.as_ref() {
            let _ = database.delete_keep(key);
        }
    }

    #[cfg(target_arch = "wasm32")]
    pub(crate) fn delete_keep(&self, key: &str) {
        let mut records = web_records::<pholix_store::model::KeepRecord>(WEB_KEEPS_KEY);
        records.retain(|record| record.key != key);
        web_store_records(WEB_KEEPS_KEY, &records);
    }

    #[cfg(not(target_arch = "wasm32"))]
    pub(crate) fn clear_history(&self) {
        let Some(database) = self.0.as_ref() else {
            return;
        };
        let _ = database.clear_history();
    }

    #[cfg(target_arch = "wasm32")]
    pub(crate) fn clear_history(&self) {
        web_store_records::<pholix_store::model::HistoryRecord>(WEB_HISTORY_KEY, &[]);
    }

    #[cfg(not(target_arch = "wasm32"))]
    pub(crate) fn clear_favorites(&self) {
        let Some(database) = self.0.as_ref() else {
            return;
        };
        let _ = database.clear_keeps();
    }

    #[cfg(target_arch = "wasm32")]
    pub(crate) fn clear_favorites(&self) {
        web_store_records::<pholix_store::model::KeepRecord>(WEB_KEEPS_KEY, &[]);
    }

    /// 用导入的数据整体替换播放历史（含年份/类别元数据）。
    #[cfg(not(target_arch = "wasm32"))]
    pub(crate) fn replace_histories(&self, records: &[pholix_store::model::HistoryRecord]) {
        let Some(database) = self.0.as_ref() else {
            return;
        };
        let _ = database.clear_history();
        for record in records {
            let _ = database.save_history(record);
        }
    }

    /// 用导入的数据整体替换播放历史（含年份/类别元数据）。
    #[cfg(target_arch = "wasm32")]
    pub(crate) fn replace_histories(&self, records: &[pholix_store::model::HistoryRecord]) {
        web_store_records(WEB_HISTORY_KEY, records);
    }

    /// 用导入的数据整体替换收藏（含年份/类别元数据）。
    #[cfg(not(target_arch = "wasm32"))]
    pub(crate) fn replace_keeps(&self, records: &[pholix_store::model::KeepRecord]) {
        let Some(database) = self.0.as_ref() else {
            return;
        };
        let _ = database.clear_keeps();
        for record in records {
            let _ = database.save_keep(record);
        }
    }

    /// 用导入的数据整体替换收藏（含年份/类别元数据）。
    #[cfg(target_arch = "wasm32")]
    pub(crate) fn replace_keeps(&self, records: &[pholix_store::model::KeepRecord]) {
        web_store_records(WEB_KEEPS_KEY, records);
    }

    /// 全部订阅配置（数据源导出用）；Web 端没有 SQLite 源缓存。
    #[cfg(not(target_arch = "wasm32"))]
    pub(crate) fn all_configs(&self) -> Vec<pholix_store::model::ConfigRecord> {
        self.0
            .as_ref()
            .and_then(|database| database.all_configs().ok())
            .unwrap_or_default()
    }

    /// 全部订阅配置（数据源导出用）；Web 端没有 SQLite 源缓存。
    #[cfg(target_arch = "wasm32")]
    pub(crate) fn all_configs(&self) -> Vec<pholix_store::model::ConfigRecord> {
        Vec::new()
    }

    /// 全部站点记录（数据源导出用）；Web 端没有 SQLite 源缓存。
    #[cfg(not(target_arch = "wasm32"))]
    pub(crate) fn all_sites(&self) -> Vec<pholix_store::model::SiteRecord> {
        self.0
            .as_ref()
            .and_then(|database| database.all_sites().ok())
            .unwrap_or_default()
    }

    /// 全部站点记录（数据源导出用）；Web 端没有 SQLite 源缓存。
    #[cfg(target_arch = "wasm32")]
    pub(crate) fn all_sites(&self) -> Vec<pholix_store::model::SiteRecord> {
        Vec::new()
    }

    /// 全部直播源记录（数据源导出用）；Web 端没有 SQLite 源缓存。
    #[cfg(not(target_arch = "wasm32"))]
    pub(crate) fn all_live(&self) -> Vec<pholix_store::model::LiveRecord> {
        self.0
            .as_ref()
            .and_then(|database| database.all_live().ok())
            .unwrap_or_default()
    }

    /// 全部直播源记录（数据源导出用）；Web 端没有 SQLite 源缓存。
    #[cfg(target_arch = "wasm32")]
    pub(crate) fn all_live(&self) -> Vec<pholix_store::model::LiveRecord> {
        Vec::new()
    }

    /// 用导入的数据替换 `Config`/`Site`/`Live` 三张数据源表；Web 端没有这些表。
    #[cfg(not(target_arch = "wasm32"))]
    pub(crate) fn replace_sources(
        &self,
        configs: &[pholix_store::model::ConfigRecord],
        sites: &[pholix_store::model::SiteRecord],
        live: &[pholix_store::model::LiveRecord],
    ) {
        if let Some(database) = self.0.as_ref() {
            let _ = database.replace_sources(configs, sites, live);
        }
    }

    /// 用导入的数据替换 `Config`/`Site`/`Live` 三张数据源表；Web 端没有这些表。
    #[cfg(target_arch = "wasm32")]
    pub(crate) fn replace_sources(
        &self,
        _configs: &[pholix_store::model::ConfigRecord],
        _sites: &[pholix_store::model::SiteRecord],
        _live: &[pholix_store::model::LiveRecord],
    ) {
    }

    #[cfg(not(target_arch = "wasm32"))]
    pub(crate) fn sync_history(&self, records: &[pholix_store::model::HistoryRecord], force: bool) {
        if let Some(database) = self.0.as_ref() {
            let _ = database.sync_history(records, force);
        }
    }

    #[cfg(not(target_arch = "wasm32"))]
    pub(crate) fn sync_keeps(&self, records: &[pholix_store::model::KeepRecord], force: bool) {
        if let Some(database) = self.0.as_ref() {
            let _ = database.sync_keeps(records, force);
        }
    }

    #[cfg(not(target_arch = "wasm32"))]
    pub(crate) fn save(&self, record: &pholix_store::model::HistoryRecord) {
        if let Some(database) = &self.0 {
            let _ = database.save_history(record);
        }
    }

    #[cfg(target_arch = "wasm32")]
    pub(crate) fn save(&self, record: &pholix_store::model::HistoryRecord) {
        let mut records = web_records::<pholix_store::model::HistoryRecord>(WEB_HISTORY_KEY);
        records.retain(|item| item.key != record.key);
        records.push(record.clone());
        web_store_records(WEB_HISTORY_KEY, &records);
    }
}

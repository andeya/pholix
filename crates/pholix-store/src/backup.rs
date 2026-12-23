//! TV `.tv` 备份的 JSON 与 gzip 层。
//!
//! 字段名对齐 TV `bean/Backup.java`：`site`/`live`/`keep`/`config`/`history`/`prefers`。
//! 备份有效性以 `config` 非空判定，与 TV `BackupManager` 一致。

use std::collections::BTreeMap;
use std::io::{Read, Write};

use flate2::Compression;
use flate2::read::GzDecoder;
use flate2::write::GzEncoder;
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::model::{ConfigRecord, HistoryRecord, KeepRecord, LiveRecord, SiteRecord};
use crate::{Database, StoreError};

/// TV 备份文件扩展名。
pub const EXTENSION: &str = ".tv";

/// 一份完整备份；缺省字段按空集合处理。
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Backup {
    pub site: Vec<SiteRecord>,
    pub live: Vec<LiveRecord>,
    pub keep: Vec<KeepRecord>,
    pub config: Vec<ConfigRecord>,
    pub history: Vec<HistoryRecord>,
    pub prefers: BTreeMap<String, Value>,
}

/// 备份编解码错误。
#[derive(Debug)]
pub enum BackupError {
    Json(serde_json::Error),
    Io(std::io::Error),
    Utf8(std::string::FromUtf8Error),
}

impl std::fmt::Display for BackupError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Json(error) => write!(f, "backup json: {error}"),
            Self::Io(error) => write!(f, "backup io: {error}"),
            Self::Utf8(error) => write!(f, "backup utf8: {error}"),
        }
    }
}

impl std::error::Error for BackupError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Json(error) => Some(error),
            Self::Io(error) => Some(error),
            Self::Utf8(error) => Some(error),
        }
    }
}

impl From<serde_json::Error> for BackupError {
    fn from(error: serde_json::Error) -> Self {
        Self::Json(error)
    }
}

impl From<std::io::Error> for BackupError {
    fn from(error: std::io::Error) -> Self {
        Self::Io(error)
    }
}

impl From<std::string::FromUtf8Error> for BackupError {
    fn from(error: std::string::FromUtf8Error) -> Self {
        Self::Utf8(error)
    }
}

impl Backup {
    /// 有配置才算有效备份。
    #[must_use]
    pub fn is_valid(&self) -> bool {
        !self.config.is_empty()
    }

    /// 序列化为 TV 备份 JSON。
    ///
    /// # Errors
    /// 序列化失败（当前结构不会失败）。
    pub fn to_json(&self) -> Result<String, BackupError> {
        Ok(serde_json::to_string(self)?)
    }

    /// 解析 TV 备份 JSON；未知字段忽略，缺字段补空。
    ///
    /// # Errors
    /// JSON 语法错误或字段类型不符。
    pub fn from_json(text: &str) -> Result<Self, BackupError> {
        Ok(serde_json::from_str(text)?)
    }

    /// gzip 压缩成 `.tv` 文件内容。
    ///
    /// # Errors
    /// JSON 或 gzip 写入失败。
    pub fn to_gzip(&self) -> Result<Vec<u8>, BackupError> {
        let json = self.to_json()?;
        let mut encoder = GzEncoder::new(Vec::new(), Compression::default());
        encoder.write_all(json.as_bytes())?;
        Ok(encoder.finish()?)
    }

    /// 解压 `.tv` 文件并解析。
    ///
    /// # Errors
    /// gzip 损坏、内容非 UTF-8 或 JSON 非法。
    pub fn from_gzip(bytes: &[u8]) -> Result<Self, BackupError> {
        let mut decoder = GzDecoder::new(bytes);
        let mut json = String::new();
        decoder.read_to_string(&mut json)?;
        Self::from_json(&json)
    }
}

impl Database {
    /// 导出除 `prefers` 外的全部表；`prefers` 由调用方提供。
    ///
    /// # Errors
    /// 任一表查询失败。
    pub fn snapshot(&self, prefers: BTreeMap<String, Value>) -> Result<Backup, StoreError> {
        Ok(Backup {
            site: self.all_sites()?,
            live: self.all_live()?,
            keep: self.keeps()?,
            config: self.all_configs()?,
            history: self.all_histories()?,
            prefers,
        })
    }

    /// 清空所有表后写入备份；`Config.id` 重置为自增，避免恢复后新配置撞主键。
    ///
    /// # Errors
    /// 清表或任一写入失败；失败时库可能处于部分恢复状态。
    pub fn restore(&self, backup: &Backup) -> Result<(), StoreError> {
        self.clear_all()?;
        for record in &backup.site {
            self.save_site(record)?;
        }
        for record in &backup.live {
            self.save_live(record)?;
        }
        for record in &backup.keep {
            self.save_keep(record)?;
        }
        for record in &backup.config {
            let mut record = record.clone();
            record.id = 0;
            self.save_config(&record)?;
        }
        for record in &backup.history {
            self.save_history(record)?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, reason = "测试断言用 unwrap 失败即失败")]

    use super::*;
    use crate::model::HistoryRecord;
    use serde_json::json;

    fn database() -> Database {
        Database::open_in_memory().unwrap()
    }

    fn populated() -> Database {
        let db = database();
        db.save_site(&SiteRecord {
            key: "site-a".to_owned(),
            searchable: Some(0),
            changeable: Some(1),
        })
        .unwrap();
        db.save_live(&LiveRecord {
            name: "央视".to_owned(),
            keep: Some("http://live.example/list.m3u".to_owned()),
            boot: true,
            pass: false,
        })
        .unwrap();
        db.save_keep(&KeepRecord {
            key: "keep-a".to_owned(),
            site_name: Some("站点".to_owned()),
            vod_name: Some("剧".to_owned()),
            create_time: 7,
            kind: 1,
            cid: 0,
            ..KeepRecord::default()
        })
        .unwrap();
        db.save_config(&ConfigRecord {
            kind: 0,
            url: Some("http://cfg.example".to_owned()),
            time: 9,
            ..ConfigRecord::default()
        })
        .unwrap();
        db.save_history(&HistoryRecord {
            key: "history-a".to_owned(),
            vod_name: Some("剧".to_owned()),
            create_time: 11,
            position: 42,
            duration: 100,
            speed: 1.25,
            ..HistoryRecord::default()
        })
        .unwrap();
        db
    }

    #[test]
    fn json_backup_uses_tv_field_names_and_round_trips() {
        let db = populated();
        let mut prefers = BTreeMap::new();
        prefers.insert("danmaku".to_owned(), json!(true));
        let backup = db.snapshot(prefers.clone()).unwrap();
        assert!(backup.is_valid());
        let json = backup.to_json().unwrap();
        assert!(json.contains("\"site\""));
        assert!(json.contains("\"siteName\":\"站点\""));
        assert!(json.contains("\"createTime\":7"));
        assert!(json.contains("\"prefers\":{\"danmaku\":true}"));
        let parsed = Backup::from_json(&json).unwrap();
        assert_eq!(parsed, backup);
        assert_eq!(parsed.prefers, prefers);
    }

    #[test]
    fn gzip_backup_round_trips_and_rejects_garbage() {
        let backup = populated().snapshot(BTreeMap::new()).unwrap();
        let bytes = backup.to_gzip().unwrap();
        assert!(bytes.starts_with(&[0x1f, 0x8b]));
        assert_eq!(Backup::from_gzip(&bytes).unwrap(), backup);
        assert!(Backup::from_gzip(b"not gzip").is_err());
    }

    #[test]
    fn empty_config_is_not_a_valid_backup() {
        let backup = Backup::from_json(r#"{"site":[],"history":[]}"#).unwrap();
        assert!(!backup.is_valid());
        assert!(Backup::from_json("{").is_err());
    }

    #[test]
    fn restore_replaces_tables_and_resets_config_ids() {
        let source = populated().snapshot(BTreeMap::new()).unwrap();
        let target = database();
        target
            .save_site(&SiteRecord {
                key: "old".to_owned(),
                ..SiteRecord::default()
            })
            .unwrap();
        target
            .save_config(&ConfigRecord {
                id: 99,
                url: Some("http://old".to_owned()),
                ..ConfigRecord::default()
            })
            .unwrap();
        target.restore(&source).unwrap();
        assert_eq!(target.all_sites().unwrap(), source.site);
        assert_eq!(target.all_live().unwrap(), source.live);
        assert_eq!(target.keeps().unwrap(), source.keep);
        assert_eq!(target.all_histories().unwrap(), source.history);
        let configs = target.all_configs().unwrap();
        assert_eq!(configs.len(), 1);
        assert_eq!(configs[0].url.as_deref(), Some("http://cfg.example"));
        assert_ne!(configs[0].id, 0);
        assert!(
            target
                .all_sites()
                .unwrap()
                .iter()
                .all(|site| site.key != "old")
        );
    }
    #[test]
    fn record_json_uses_tv_field_names() {
        let keep = KeepRecord {
            key: "k".to_owned(),
            kind: 1,
            ..KeepRecord::default()
        };
        let json = serde_json::to_string(&keep).unwrap();
        assert!(json.contains("\"type\":1"), "{json}");
        assert!(!json.contains("\"kind\""), "{json}");
        let parsed: KeepRecord = serde_json::from_str(r#"{"key":"k","type":1}"#).unwrap();
        assert_eq!(parsed.kind, 1);
        let legacy: KeepRecord = serde_json::from_str(r#"{"key":"k","kind":1}"#).unwrap();
        assert_eq!(legacy.kind, 1);
        let live = LiveRecord {
            name: "live".to_owned(),
            boot: true,
            pass: false,
            ..LiveRecord::default()
        };
        let json = serde_json::to_string(&live).unwrap();
        assert!(json.contains("\"boot\":true"), "{json}");
        assert!(json.contains("\"pass\":false"), "{json}");
        let config = ConfigRecord {
            kind: 1,
            ..ConfigRecord::default()
        };
        assert!(
            serde_json::to_string(&config)
                .unwrap()
                .contains("\"type\":1")
        );
        let device = crate::model::DeviceRecord {
            kind: 2,
            ..crate::model::DeviceRecord::default()
        };
        assert!(
            serde_json::to_string(&device)
                .unwrap()
                .contains("\"type\":2")
        );
    }
}

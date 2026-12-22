//! TV `.tv` 备份文件的落盘、轮转与旧格式迁移。
//!
//! 对应 TV `db/BackupManager`：按 `yyyy-MM-dd.tv` 命名、原子写入、保留最近 7 份，
//! 并把旧版 `tv-<date>.bk.gz` 迁移到备份目录。文件选择与 UI 由宿主负责。

use std::collections::BTreeMap;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use serde_json::Value;

use crate::backup::{Backup, BackupError, EXTENSION};
use crate::{Database, StoreError};

/// TV `BackupManager.MAX_BACKUPS`。
pub const MAX_BACKUPS: usize = 7;
/// TV 旧备份前缀。
pub const LEGACY_PREFIX: &str = "tv-";
/// TV 旧备份后缀。
pub const LEGACY_SUFFIX: &str = ".bk.gz";

/// 备份文件操作失败。
#[derive(Debug)]
pub enum BackupFileError {
    Io(io::Error),
    Backup(BackupError),
    Store(StoreError),
    /// 快照没有配置，TV 不会写出空备份。
    EmptyBackup,
    /// 日期不是 `yyyy-MM-dd` 形状，拒绝拼进路径。
    InvalidDate,
}

impl std::fmt::Display for BackupFileError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Io(error) => write!(f, "backup file io: {error}"),
            Self::Backup(error) => write!(f, "backup file: {error}"),
            Self::Store(error) => write!(f, "backup snapshot: {error}"),
            Self::EmptyBackup => f.write_str("backup has no config"),
            Self::InvalidDate => f.write_str("backup date must be yyyy-MM-dd"),
        }
    }
}

impl std::error::Error for BackupFileError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Io(error) => Some(error),
            Self::Backup(error) => Some(error),
            Self::Store(error) => Some(error),
            Self::EmptyBackup | Self::InvalidDate => None,
        }
    }
}

impl From<io::Error> for BackupFileError {
    fn from(error: io::Error) -> Self {
        Self::Io(error)
    }
}

impl From<BackupError> for BackupFileError {
    fn from(error: BackupError) -> Self {
        Self::Backup(error)
    }
}

impl From<StoreError> for BackupFileError {
    fn from(error: StoreError) -> Self {
        Self::Store(error)
    }
}

/// 当前本地日期，格式 `yyyy-MM-dd`。
#[must_use]
pub fn today() -> String {
    let seconds = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |duration| duration.as_secs());
    date_from_unix(seconds)
}

/// 把 Unix 秒数格式化成 `yyyy-MM-dd`（UTC）。
#[must_use]
pub fn date_from_unix(seconds: u64) -> String {
    // Howard Hinnant 的 civil_from_days；只处理 1970 年之后的时间。
    let days = i64::try_from(seconds / 86_400).unwrap_or(i64::MAX);
    let z = days + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let day_of_era = z - era * 146_097;
    let year_of_era =
        (day_of_era - day_of_era / 1460 + day_of_era / 36_524 - day_of_era / 146_096) / 365;
    let year = year_of_era + era * 400;
    let day_of_year = day_of_era - (365 * year_of_era + year_of_era / 4 - year_of_era / 100);
    let month_index = (5 * day_of_year + 2) / 153;
    let day = day_of_year - (153 * month_index + 2) / 5 + 1;
    let month = if month_index < 10 {
        month_index + 3
    } else {
        month_index - 9
    };
    let year = if month <= 2 { year + 1 } else { year };
    format!("{year:04}-{month:02}-{day:02}")
}

/// TV 备份文件名：`<date>.tv`。
///
/// # Errors
/// `date` 不是 `yyyy-MM-dd` 形状。
pub fn file_name(date: &str) -> Result<String, BackupFileError> {
    if !is_date(date) {
        return Err(BackupFileError::InvalidDate);
    }
    Ok(format!("{date}{EXTENSION}"))
}

/// 备份目录内所有 `.tv` 文件，按修改时间倒序（最新在前）。
///
/// # Errors
/// 目录不可读。
pub fn files(dir: &Path) -> io::Result<Vec<PathBuf>> {
    let mut files = Vec::new();
    for entry in fs::read_dir(dir)? {
        let entry = entry?;
        let path = entry.path();
        if !path.is_file() || path.extension().and_then(|ext| ext.to_str()) != Some("tv") {
            continue;
        }
        files.push(path);
    }
    files.sort_by(|left, right| {
        let left_time = modified_at(left);
        let right_time = modified_at(right);
        right_time
            .cmp(&left_time)
            .then_with(|| right.file_name().cmp(&left.file_name()))
    });
    Ok(files)
}

/// 只保留最新 [`MAX_BACKUPS`] 份，返回删除数量。
///
/// # Errors
/// 目录不可读或删除失败。
pub fn trim(dir: &Path) -> io::Result<usize> {
    let files = files(dir)?;
    let mut removed = 0;
    for path in files.iter().skip(MAX_BACKUPS) {
        fs::remove_file(path)?;
        removed += 1;
    }
    Ok(removed)
}

/// 导出整库备份到 `<dir>/<date>.tv`，并轮转旧文件。
///
/// # Errors
/// 快照无配置、gzip/写入失败或目录不可写。
pub fn save(
    db: &Database,
    dir: &Path,
    date: &str,
    prefers: BTreeMap<String, Value>,
) -> Result<PathBuf, BackupFileError> {
    let name = file_name(date)?;
    let backup = db.snapshot(prefers)?;
    if !backup.is_valid() {
        return Err(BackupFileError::EmptyBackup);
    }
    fs::create_dir_all(dir)?;
    let target = dir.join(name);
    write_atomic(&target, &backup.to_gzip()?)?;
    trim(dir)?;
    Ok(target)
}

/// 从 `.tv` 文件恢复整库；返回已应用的备份。
///
/// # Errors
/// 读取、gzip/JSON 解码失败或备份无效。
pub fn restore(db: &Database, path: &Path) -> Result<Backup, BackupFileError> {
    let bytes = fs::read(path)?;
    let backup = Backup::from_gzip(&bytes)?;
    if !backup.is_valid() {
        return Err(BackupFileError::EmptyBackup);
    }
    db.restore(&backup)?;
    Ok(backup)
}

/// 把旧 `tv-<date>.bk.gz` 移到 `backup_dir`，返回已迁移的源路径。
///
/// 目标已存在时保留旧文件不动，与 TV `migrate` 一致。
///
/// # Errors
/// 扫描或重命名失败；单个文件失败时整体返回错误。
pub fn migrate_legacy(source_dir: &Path, backup_dir: &Path) -> io::Result<Vec<PathBuf>> {
    fs::create_dir_all(backup_dir)?;
    let mut migrated = Vec::new();
    for entry in fs::read_dir(source_dir)? {
        let entry = entry?;
        let path = entry.path();
        let Some(name) = path.file_name().and_then(|name| name.to_str()) else {
            continue;
        };
        if !path.is_file() || !name.starts_with(LEGACY_PREFIX) || !name.ends_with(LEGACY_SUFFIX) {
            continue;
        }
        let date = &name[LEGACY_PREFIX.len()..name.len() - LEGACY_SUFFIX.len()];
        if !is_date(date) {
            continue;
        }
        let target = backup_dir.join(format!("{date}{EXTENSION}"));
        if target.exists() {
            continue;
        }
        fs::rename(&path, &target)?;
        migrated.push(path);
    }
    Ok(migrated)
}

fn is_date(date: &str) -> bool {
    let bytes = date.as_bytes();
    bytes.len() == 10
        && bytes[4] == b'-'
        && bytes[7] == b'-'
        && bytes
            .iter()
            .enumerate()
            .all(|(index, byte)| index == 4 || index == 7 || byte.is_ascii_digit())
}

fn modified_at(path: &Path) -> SystemTime {
    fs::metadata(path)
        .and_then(|metadata| metadata.modified())
        .unwrap_or(UNIX_EPOCH)
}

fn write_atomic(target: &Path, bytes: &[u8]) -> io::Result<()> {
    let suffix = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |duration| duration.as_nanos());
    let mut temp = target.to_path_buf();
    temp.set_file_name(format!(
        ".{}.{}.{}.tmp",
        target
            .file_name()
            .and_then(|name| name.to_str())
            .unwrap_or("backup"),
        std::process::id(),
        suffix
    ));
    fs::write(&temp, bytes)?;
    fs::rename(&temp, target).inspect_err(|_| {
        let _ = fs::remove_file(&temp);
    })
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, reason = "测试断言用 unwrap 失败即失败")]

    use super::*;
    use crate::model::{ConfigRecord, SiteRecord};

    fn temp_dir(label: &str) -> PathBuf {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let dir = std::env::temp_dir().join(format!(
            "pholix-backup-{label}-{}-{nanos}",
            std::process::id()
        ));
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn database() -> Database {
        let db = Database::open_in_memory().unwrap();
        db.save_config(&ConfigRecord {
            url: Some("http://config.example".to_owned()),
            ..ConfigRecord::default()
        })
        .unwrap();
        db.save_site(&SiteRecord {
            key: "site".to_owned(),
            ..SiteRecord::default()
        })
        .unwrap();
        db
    }

    #[test]
    fn dates_come_from_unix_seconds() {
        assert_eq!(date_from_unix(0), "1970-01-01");
        assert_eq!(date_from_unix(86_400), "1970-01-02");
        assert_eq!(date_from_unix(1_767_225_600), "2026-01-01");
        assert_eq!(date_from_unix(1_797_897_600), "2026-12-22");
    }

    #[test]
    fn file_names_are_strict_dates() {
        assert_eq!(file_name("2026-12-22").unwrap(), "2026-12-22.tv");
        for invalid in ["2026-12-22/../x", "20261222", "2026-13-xx", ""] {
            assert!(matches!(
                file_name(invalid),
                Err(BackupFileError::InvalidDate)
            ));
        }
    }

    #[test]
    fn save_round_trips_and_keeps_only_seven_files() {
        let dir = temp_dir("trim");
        let db = database();
        for day in 1..=9 {
            save(&db, &dir, &format!("2026-12-{day:02}"), BTreeMap::new()).unwrap();
        }
        let files = files(&dir).unwrap();
        assert_eq!(files.len(), MAX_BACKUPS);
        let names: Vec<_> = files
            .iter()
            .filter_map(|path| path.file_name().and_then(|name| name.to_str()))
            .collect();
        assert!(!names.contains(&"2026-12-01.tv"));
        assert!(!names.contains(&"2026-12-02.tv"));
        assert!(names.contains(&"2026-12-09.tv"));

        let target = Database::open_in_memory().unwrap();
        let backup = restore(&target, &dir.join("2026-12-09.tv")).unwrap();
        assert_eq!(backup.config.len(), 1);
        assert_eq!(target.all_sites().unwrap()[0].key, "site");
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn empty_database_is_not_written() {
        let dir = temp_dir("empty");
        let db = Database::open_in_memory().unwrap();
        let error = save(&db, &dir, "2026-12-22", BTreeMap::new()).unwrap_err();
        assert!(matches!(error, BackupFileError::EmptyBackup));
        assert!(files(&dir).unwrap().is_empty());
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn legacy_backups_move_without_overwriting_newer_files() {
        let source = temp_dir("legacy-src");
        let target = temp_dir("legacy-dst");
        fs::write(source.join("tv-2026-12-20.bk.gz"), b"old").unwrap();
        fs::write(source.join("tv-2026-12-21.bk.gz"), b"kept").unwrap();
        fs::write(target.join("2026-12-21.tv"), b"new").unwrap();
        fs::write(source.join("tv-not-a-date.bk.gz"), b"ignored").unwrap();
        let migrated = migrate_legacy(&source, &target).unwrap();
        assert_eq!(migrated.len(), 1);
        assert_eq!(migrated[0].file_name().unwrap(), "tv-2026-12-20.bk.gz");
        assert!(target.join("2026-12-20.tv").exists());
        assert_eq!(fs::read(target.join("2026-12-21.tv")).unwrap(), b"new");
        assert!(source.join("tv-2026-12-21.bk.gz").exists());
        assert!(source.join("tv-not-a-date.bk.gz").exists());
        fs::remove_dir_all(source).unwrap();
        fs::remove_dir_all(target).unwrap();
    }
}

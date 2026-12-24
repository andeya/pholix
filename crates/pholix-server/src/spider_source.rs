//! 插件源码文件与版本历史（TV `SpiderSource`）。
//!
//! 只处理磁盘上的源码文件：严格 UTF-8 解码、保留 BOM 与 CRLF、保存前校验版本、
//! 版本快照存到 `<history_root>/<md5(规范路径)>/<版本 id>.bak`，最多保留 8 个。

use std::fmt;
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering as AtomicOrdering};

use base64::engine::general_purpose::STANDARD;
use base64::Engine as _;
use md5::{Digest as _, Md5};
use serde_json::{json, Value};
use sha2::Sha256;

/// 源码大小上限（TV `SpiderSource.MAX_BYTES`）。
pub const MAX_BYTES: usize = 2 * 1024 * 1024;
/// 保留的版本数（TV `checkpoint` 的 8）。
const MAX_VERSIONS: usize = 8;
/// 版本 id 长度（43 位 base64url 无填充的 SHA-256）。
const VERSION_ID_LEN: usize = 43;

/// 源码操作错误；`Display` 为 TV 的错误文案。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SourceError {
    /// 超过 2 MiB（`Source exceeds 2 MiB`）。
    TooLarge,
    /// 不是合法 UTF-8。
    InvalidEncoding,
    /// 文件只读（`File is read-only`）。
    ReadOnly,
    /// 文件在打开后被改动（`Source changed. Reopen the file before saving.`）。
    Changed,
    /// 恢复时选中的源码已变（`Selected source changed. Reopen the file before restoring.`）。
    ChangedSelection,
    /// 版本 id 格式非法（`Invalid source version`）。
    InvalidVersion,
    /// 版本快照不存在（`Source version is missing`）。
    MissingVersion,
    /// 版本快照内容与 id 不符（`Source version is corrupt`）。
    CorruptVersion,
    /// 版本快照删不掉（`Cannot prune source version`）。
    CannotPrune,
    /// 版本目录读不了（`Cannot read source versions`）。
    CannotReadVersions,
    /// 其它磁盘错误。
    Io(String),
}

impl SourceError {
    /// 对应的 HTTP 状态：非法参数 400、只读 403、并发改动 409，其余 500。
    #[must_use]
    pub const fn status(&self) -> u16 {
        match self {
            Self::InvalidVersion => 400,
            Self::ReadOnly => 403,
            Self::Changed | Self::ChangedSelection => 409,
            Self::TooLarge
            | Self::InvalidEncoding
            | Self::MissingVersion
            | Self::CorruptVersion
            | Self::CannotPrune
            | Self::CannotReadVersions
            | Self::Io(_) => 500,
        }
    }
}

impl fmt::Display for SourceError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::TooLarge => f.write_str("Source exceeds 2 MiB"),
            Self::InvalidEncoding => f.write_str("Invalid source encoding"),
            Self::ReadOnly => f.write_str("File is read-only"),
            Self::Changed => f.write_str("Source changed. Reopen the file before saving."),
            Self::ChangedSelection => {
                f.write_str("Selected source changed. Reopen the file before restoring.")
            }
            Self::InvalidVersion => f.write_str("Invalid source version"),
            Self::MissingVersion => f.write_str("Source version is missing"),
            Self::CorruptVersion => f.write_str("Source version is corrupt"),
            Self::CannotPrune => f.write_str("Cannot prune source version"),
            Self::CannotReadVersions => f.write_str("Cannot read source versions"),
            Self::Io(message) => f.write_str(message),
        }
    }
}

impl std::error::Error for SourceError {}

/// 打开的插件源码（TV `SpiderSource`）。
#[derive(Debug, Clone)]
pub struct SpiderSource {
    file: PathBuf,
    history: PathBuf,
    bom: bool,
    crlf: bool,
    backed_up: bool,
    data: Vec<u8>,
    version: String,
    text: String,
}

impl SpiderSource {
    /// 打开源码文件并把版本历史定位到 `history_root/<md5(规范路径)>`。
    ///
    /// # Errors
    /// 文件读不了、超过 2 MiB 或不是合法 UTF-8。
    pub fn open(file: &Path, history_root: &Path) -> Result<Self, SourceError> {
        let canonical = fs::canonicalize(file).map_err(io_error)?;
        let history = history_root.join(md5_hex(&canonical.to_string_lossy()));
        let data = read_limited(file)?;
        let mut source = Self {
            file: file.to_path_buf(),
            history,
            bom: false,
            crlf: false,
            backed_up: false,
            data: Vec::new(),
            version: String::new(),
            text: String::new(),
        };
        source.update(data)?;
        Ok(source)
    }

    /// 当前快照（TV `snapshot`）：`{name, path, text, version, writable}`。
    #[must_use]
    pub fn snapshot(&self) -> Value {
        let name = self
            .file
            .file_name()
            .map_or_else(String::new, |name| name.to_string_lossy().into_owned());
        json!({
            "name": name,
            "path": self.file.to_string_lossy(),
            "text": self.text,
            "version": self.version,
            "writable": self.writable(),
        })
    }

    /// 保存编辑后的文本（TV `save`）；首次保存前自动为原版本留快照。
    ///
    /// # Errors
    /// 文件已被改动（[`SourceError::Changed`]）、只读、超限或写盘失败。
    pub fn save(&mut self, expected_version: &str, value: &str) -> Result<Value, SourceError> {
        self.require_version(expected_version)?;
        if !self.writable() {
            return Err(SourceError::ReadOnly);
        }
        let normalized = value.replace("\r\n", "\n");
        let mut encoded = String::new();
        if self.bom {
            encoded.push('\u{FEFF}');
        }
        if self.crlf {
            encoded.push_str(&normalized.replace('\n', "\r\n"));
        } else {
            encoded.push_str(&normalized);
        }
        let bytes = encoded.into_bytes();
        if bytes.len() > MAX_BYTES {
            return Err(SourceError::TooLarge);
        }
        if !self.backed_up {
            self.checkpoint()?;
            self.backed_up = true;
        }
        write_atomic(&self.file, &bytes)?;
        self.text = normalized;
        self.version = fingerprint(&bytes);
        self.data = bytes;
        Ok(json!({"version": self.version}))
    }

    /// 为当前版本留快照并清理超出 8 个的旧快照，返回版本列表（TV `checkpoint`）。
    ///
    /// # Errors
    /// 文件已被改动、快照写不了或删不掉。
    pub fn checkpoint(&mut self) -> Result<Value, SourceError> {
        let version = self.version.clone();
        self.require_version(&version)?;
        let backup = self.history.join(format!("{}.bak", version_id(&version)));
        if !backup.is_file() {
            write_atomic(&backup, &self.data)?;
        }
        let mut files = self.backups()?;
        files.sort_by(|left, right| {
            let left_backup = left.0 == backup;
            let right_backup = right.0 == backup;
            right_backup
                .cmp(&left_backup)
                .then_with(|| right.1.cmp(&left.1))
                .then_with(|| left.0.cmp(&right.0))
        });
        for (path, _) in files.iter().skip(MAX_VERSIONS) {
            fs::remove_file(path).map_err(|_| SourceError::CannotPrune)?;
        }
        self.versions()
    }

    /// 版本列表（TV `versions`）：`[{id, time, size, current}]`，按修改时间倒序。
    ///
    /// # Errors
    /// 版本目录读不了。
    pub fn versions(&self) -> Result<Value, SourceError> {
        let current = format!("{}.bak", version_id(&self.version));
        let mut entries = Vec::new();
        for (path, modified) in self.backups()? {
            let name = path
                .file_name()
                .map_or_else(String::new, |name| name.to_string_lossy().into_owned());
            let id: String = name.chars().take(VERSION_ID_LEN).collect();
            let size = fs::metadata(&path).map_or(0, |metadata| metadata.len());
            entries.push(json!({
                "id": id,
                "time": modified,
                "size": size,
                "current": name == current,
            }));
        }
        Ok(Value::Array(entries))
    }

    /// 读取某个版本的历史文本（TV `version`）。
    ///
    /// # Errors
    /// 版本 id 非法、快照缺失或损坏。
    pub fn version(&self, id: &str) -> Result<Value, SourceError> {
        let bytes = self.read_version(id)?;
        let text = decode(&bytes)?;
        let text = text
            .strip_prefix('\u{FEFF}')
            .unwrap_or(&text)
            .replace("\r\n", "\n");
        Ok(json!({"id": id, "text": text}))
    }

    /// 恢复某个版本（TV `restore`）：先为当前版本留快照，再把历史内容写回文件。
    ///
    /// # Errors
    /// 选中的源码已变、文件被改动、只读、版本 id 非法或快照缺失/损坏。
    pub fn restore(
        &mut self,
        path: &str,
        expected_version: &str,
        id: &str,
    ) -> Result<Value, SourceError> {
        if self.file.to_string_lossy() != path {
            return Err(SourceError::ChangedSelection);
        }
        self.require_version(expected_version)?;
        if !self.writable() {
            return Err(SourceError::ReadOnly);
        }
        let bytes = self.read_version(id)?;
        self.checkpoint()?;
        self.require_version(expected_version)?;
        write_atomic(&self.file, &bytes)?;
        self.update(bytes)?;
        self.backed_up = false;
        Ok(self.snapshot())
    }

    fn update(&mut self, bytes: Vec<u8>) -> Result<(), SourceError> {
        let value = decode(&bytes)?;
        self.bom = value.starts_with('\u{FEFF}');
        self.crlf = value.contains("\r\n");
        let text = value.strip_prefix('\u{FEFF}').unwrap_or(&value);
        self.text = text.replace("\r\n", "\n");
        self.version = fingerprint(&bytes);
        self.data = bytes;
        Ok(())
    }

    fn writable(&self) -> bool {
        fs::metadata(&self.file).is_ok_and(|metadata| !metadata.permissions().readonly())
    }

    fn require_version(&self, expected: &str) -> Result<(), SourceError> {
        if self.version != expected || self.version != self.file_version()? {
            return Err(SourceError::Changed);
        }
        Ok(())
    }

    fn file_version(&self) -> Result<String, SourceError> {
        let bytes = fs::read(&self.file).map_err(io_error)?;
        Ok(fingerprint(&bytes))
    }

    fn read_version(&self, id: &str) -> Result<Vec<u8>, SourceError> {
        if !valid_id(id) {
            return Err(SourceError::InvalidVersion);
        }
        let backup = self.history.join(format!("{id}.bak"));
        if !backup.is_file() {
            return Err(SourceError::MissingVersion);
        }
        let bytes = read_limited(&backup)?;
        if version_id(&fingerprint(&bytes)) != id {
            return Err(SourceError::CorruptVersion);
        }
        Ok(bytes)
    }

    fn backups(&self) -> Result<Vec<(PathBuf, u64)>, SourceError> {
        if !self.history.exists() {
            return Ok(Vec::new());
        }
        let read = fs::read_dir(&self.history).map_err(|_| SourceError::CannotReadVersions)?;
        let mut files = Vec::new();
        for entry in read.flatten() {
            let name = entry.file_name().to_string_lossy().into_owned();
            let Some(id) = name.strip_suffix(".bak") else {
                continue;
            };
            if !valid_id(id) {
                continue;
            }
            let Ok(metadata) = entry.metadata() else {
                continue;
            };
            if !metadata.is_file() {
                continue;
            }
            let modified = metadata
                .modified()
                .ok()
                .and_then(|time| time.duration_since(std::time::UNIX_EPOCH).ok())
                .map_or(0, |duration| {
                    u64::try_from(duration.as_millis()).unwrap_or(u64::MAX)
                });
            files.push((entry.path(), modified));
        }
        files.sort_by(|left, right| right.1.cmp(&left.1).then_with(|| left.0.cmp(&right.0)));
        Ok(files)
    }
}

fn read_limited(file: &Path) -> Result<Vec<u8>, SourceError> {
    let metadata = fs::metadata(file).map_err(io_error)?;
    if metadata.len() > MAX_BYTES as u64 {
        return Err(SourceError::TooLarge);
    }
    let bytes = fs::read(file).map_err(io_error)?;
    if bytes.len() > MAX_BYTES {
        return Err(SourceError::TooLarge);
    }
    Ok(bytes)
}

fn decode(bytes: &[u8]) -> Result<String, SourceError> {
    std::str::from_utf8(bytes)
        .map(str::to_owned)
        .map_err(|_| SourceError::InvalidEncoding)
}

fn valid_id(id: &str) -> bool {
    id.len() == VERSION_ID_LEN
        && id
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || byte == b'-' || byte == b'_')
}

fn version_id(version: &str) -> String {
    version.replace('+', "-").replace('/', "_").replace('=', "")
}

fn fingerprint(bytes: &[u8]) -> String {
    STANDARD.encode(Sha256::digest(bytes))
}

fn md5_hex(input: &str) -> String {
    const DIGITS: &[u8; 16] = b"0123456789abcdef";
    let digest = Md5::digest(input.as_bytes());
    let mut out = String::with_capacity(digest.len() * 2);
    for byte in digest {
        out.push(char::from(DIGITS[usize::from(byte >> 4)]));
        out.push(char::from(DIGITS[usize::from(byte & 0x0f)]));
    }
    out
}

fn write_atomic(path: &Path, bytes: &[u8]) -> Result<(), SourceError> {
    let parent = path
        .parent()
        .ok_or_else(|| SourceError::Io("Unable to create source directory".to_owned()))?;
    fs::create_dir_all(parent).map_err(io_error)?;
    static COUNTER: AtomicU64 = AtomicU64::new(0);
    let count = COUNTER.fetch_add(1, AtomicOrdering::Relaxed);
    let temp = parent.join(format!(".write-{}-{count}.tmp", std::process::id()));
    let result = (|| -> std::io::Result<()> {
        let mut file = fs::File::create(&temp)?;
        file.write_all(bytes)?;
        file.sync_all()?;
        drop(file);
        match fs::rename(&temp, path) {
            Ok(()) => Ok(()),
            Err(error) => {
                if path.is_file() {
                    fs::remove_file(path)?;
                    fs::rename(&temp, path)
                } else {
                    Err(error)
                }
            }
        }
    })();
    if result.is_err() {
        let _ = fs::remove_file(&temp);
    }
    result.map_err(io_error)
}

fn io_error(error: std::io::Error) -> SourceError {
    SourceError::Io(error.to_string())
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, reason = "测试断言用 unwrap 失败即失败")]

    use super::*;

    fn workspace(label: &str) -> (PathBuf, PathBuf) {
        let base = std::env::temp_dir().join(format!(
            "pholix-spider-source-{}-{label}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&base);
        let history = base.join("history");
        let root = base.join("root");
        fs::create_dir_all(&root).unwrap();
        (root, history)
    }

    #[test]
    fn saves_source_preserving_bom_and_crlf() {
        let (root, history) = workspace("save");
        let file = root.join("crawler.js");
        fs::write(&file, "\u{FEFF}line1\r\nline2\r\n").unwrap();
        let mut source = SpiderSource::open(&file, &history).unwrap();
        let snapshot = source.snapshot();
        assert_eq!(snapshot["name"], "crawler.js");
        assert_eq!(snapshot["path"], file.to_string_lossy().as_ref());
        assert_eq!(snapshot["text"], "line1\nline2\n");
        assert_eq!(snapshot["writable"], true);
        let version = snapshot["version"].as_str().unwrap().to_owned();
        assert_eq!(version.len(), 44);
        assert!(version.ends_with('='));

        assert_eq!(source.save("wrong", "x"), Err(SourceError::Changed));
        let saved = source.save(&version, "a\r\nb").unwrap();
        let next = saved["version"].as_str().unwrap().to_owned();
        assert_ne!(next, version);
        assert_eq!(fs::read(&file).unwrap(), "\u{FEFF}a\r\nb".as_bytes());
        assert_eq!(source.snapshot()["text"], "a\nb");
        assert_eq!(source.snapshot()["version"], next.as_str());

        let versions = source.versions().unwrap();
        let versions = versions.as_array().unwrap();
        assert_eq!(versions.len(), 1);
        assert_eq!(versions[0]["id"], version_id(&version));
        assert_eq!(versions[0]["current"], false);

        let saved_again = source.save(&next, "c\nd").unwrap();
        assert_eq!(
            source.versions().unwrap().as_array().unwrap().len(),
            1,
            "only the pre-edit version is snapshotted per opened source"
        );
        assert_eq!(fs::read(&file).unwrap(), "\u{FEFF}c\r\nd".as_bytes());
        assert_ne!(saved_again["version"], saved["version"]);

        let _ = fs::remove_dir_all(root.parent().unwrap());
    }

    #[test]
    #[allow(
        clippy::permissions_set_readonly_false,
        reason = "测试结束后恢复可写权限以便清理临时目录"
    )]
    fn checkpoints_prunes_and_restores_versions() {
        let (root, history) = workspace("history");
        let file = root.join("crawler.js");
        fs::write(&file, "v1").unwrap();
        let mut source = SpiderSource::open(&file, &history).unwrap();
        let path = file.to_string_lossy().into_owned();
        let mut version = source.snapshot()["version"].as_str().unwrap().to_owned();
        let mut versions = vec![version.clone()];
        for index in 2..=11 {
            let saved = source.save(&version, &format!("v{index}")).unwrap();
            version = saved["version"].as_str().unwrap().to_owned();
            versions.push(version.clone());
            source.checkpoint().unwrap();
        }
        let listed = source.versions().unwrap();
        let listed = listed.as_array().unwrap();
        assert_eq!(listed.len(), MAX_VERSIONS);
        let current_id = version_id(&version);
        let current = listed
            .iter()
            .find(|entry| entry["id"] == current_id.as_str())
            .unwrap();
        assert_eq!(current["current"], true);
        let pruned_id = version_id(&versions[0]);
        assert!(
            !listed.iter().any(|entry| entry["id"] == pruned_id.as_str()),
            "oldest version is pruned"
        );

        let old_id = version_id(&versions[3]);
        let old = source.version(&old_id).unwrap();
        assert_eq!(old["text"], "v4");

        assert_eq!(
            source.restore(&format!("{path}.other"), &version, &old_id),
            Err(SourceError::ChangedSelection)
        );
        assert_eq!(
            source.restore(&path, "stale", &old_id),
            Err(SourceError::Changed)
        );
        let restored = source.restore(&path, &version, &old_id).unwrap();
        assert_eq!(restored["text"], "v4");
        assert_eq!(fs::read(&file).unwrap(), b"v4");
        assert_eq!(
            source.version("short").unwrap_err(),
            SourceError::InvalidVersion
        );
        let missing = "A".repeat(VERSION_ID_LEN);
        assert_eq!(
            source.version(&missing).unwrap_err(),
            SourceError::MissingVersion
        );
        let corrupt_id = version_id(&versions[5]);
        fs::write(
            source.history.join(format!("{corrupt_id}.bak")),
            b"tampered",
        )
        .unwrap();
        assert_eq!(
            source.version(&corrupt_id).unwrap_err(),
            SourceError::CorruptVersion
        );

        let mut permissions = fs::metadata(&file).unwrap().permissions();
        permissions.set_readonly(true);
        fs::set_permissions(&file, permissions).unwrap();
        let current = source.snapshot()["version"].as_str().unwrap().to_owned();
        assert_eq!(source.save(&current, "blocked"), Err(SourceError::ReadOnly));
        assert_eq!(
            source.restore(&path, &current, &old_id),
            Err(SourceError::ReadOnly)
        );
        let mut permissions = fs::metadata(&file).unwrap().permissions();
        permissions.set_readonly(false);
        fs::set_permissions(&file, permissions).unwrap();

        let _ = fs::remove_dir_all(root.parent().unwrap());
    }

    #[test]
    fn rejects_oversized_or_invalid_sources() {
        let (root, history) = workspace("limits");
        let big = root.join("big.js");
        fs::write(&big, vec![b'a'; MAX_BYTES + 1]).unwrap();
        assert_eq!(
            SpiderSource::open(&big, &history).unwrap_err(),
            SourceError::TooLarge
        );

        let binary = root.join("binary.js");
        fs::write(&binary, [0xff, 0xfe, 0x00]).unwrap();
        assert_eq!(
            SpiderSource::open(&binary, &history).unwrap_err(),
            SourceError::InvalidEncoding
        );

        let file = root.join("ok.js");
        fs::write(&file, "ok").unwrap();
        let mut source = SpiderSource::open(&file, &history).unwrap();
        let version = source.snapshot()["version"].as_str().unwrap().to_owned();
        let oversized = "a".repeat(MAX_BYTES + 1);
        assert_eq!(
            source.save(&version, &oversized),
            Err(SourceError::TooLarge)
        );
        assert_eq!(fs::read(&file).unwrap(), b"ok");

        let _ = fs::remove_dir_all(root.parent().unwrap());
    }
}

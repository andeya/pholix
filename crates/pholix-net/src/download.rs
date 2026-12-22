//! 断点续传下载：`.part` 文件 + `Range` 续传、大小上限、可选 SHA-256、失败重试。

use std::fs::OpenOptions;
use std::io::Write;
use std::path::{Path, PathBuf};

use sha2::{Digest, Sha256};

use crate::http::{HttpClient, NetError, Request};
use crate::options::RequestOptions;

/// 下载参数。
#[derive(Debug, Clone)]
pub struct DownloadSpec {
    pub url: String,
    pub target: PathBuf,
    /// 已落盘字节的硬上限。
    pub max_bytes: u64,
    /// 期望总长度；`None` 表示不校验。
    pub expected_size: Option<u64>,
    /// 期望的 SHA-256（32 字节）；`None` 表示不校验。
    pub sha256: Option<[u8; 32]>,
    pub retries: u32,
    /// 请求头/方法等；`Range` 由续传逻辑覆盖。
    pub options: RequestOptions,
}

impl DownloadSpec {
    #[must_use]
    pub fn new(url: impl Into<String>, target: impl Into<PathBuf>) -> Self {
        Self {
            url: url.into(),
            target: target.into(),
            max_bytes: u64::MAX,
            expected_size: None,
            sha256: None,
            retries: 3,
            options: RequestOptions::default(),
        }
    }
}

/// 下载结果。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DownloadReport {
    pub bytes: u64,
    pub resumed_from: u64,
    pub sha256: [u8; 32],
}

/// 下载失败。
#[derive(Debug)]
pub enum DownloadError {
    Net(NetError),
    Io(std::io::Error),
    TooLarge { limit: u64, received: u64 },
    SizeMismatch { expected: u64, actual: u64 },
    HashMismatch,
    NoBytes,
}

impl std::fmt::Display for DownloadError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Net(error) => write!(f, "{error}"),
            Self::Io(error) => write!(f, "{error}"),
            Self::TooLarge { limit, received } => {
                write!(f, "download exceeds {limit} bytes (received {received})")
            }
            Self::SizeMismatch { expected, actual } => {
                write!(
                    f,
                    "download size mismatch: expected {expected}, got {actual}"
                )
            }
            Self::HashMismatch => f.write_str("download SHA-256 mismatch"),
            Self::NoBytes => f.write_str("download produced no bytes"),
        }
    }
}

impl std::error::Error for DownloadError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Net(error) => Some(error),
            Self::Io(error) => Some(error),
            _ => None,
        }
    }
}

impl From<NetError> for DownloadError {
    fn from(error: NetError) -> Self {
        Self::Net(error)
    }
}

impl From<std::io::Error> for DownloadError {
    fn from(error: std::io::Error) -> Self {
        Self::Io(error)
    }
}

/// 下载到 `target`，保留 `.part` 以便下次续传。
///
/// # Errors
/// 网络、文件、上限、长度或哈希校验失败；重试耗尽后返回最后一次错误。
pub fn download(client: &HttpClient, spec: &DownloadSpec) -> Result<DownloadReport, DownloadError> {
    let part = part_path(&spec.target);
    if let Some(parent) = spec.target.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let mut last_error = None;
    for attempt in 0..=spec.retries {
        match attempt_once(client, spec, &part) {
            Ok(report) => return Ok(report),
            Err(error) => {
                last_error = Some(error);
                if attempt < spec.retries {
                    std::thread::sleep(std::time::Duration::from_millis(
                        250 * (1 + u64::from(attempt)),
                    ));
                }
            }
        }
    }
    Err(last_error.unwrap_or(DownloadError::NoBytes))
}

fn attempt_once(
    client: &HttpClient,
    spec: &DownloadSpec,
    part: &Path,
) -> Result<DownloadReport, DownloadError> {
    let offset = std::fs::metadata(part).map_or(0, |meta| meta.len());
    if spec.expected_size == Some(offset) && offset > 0 {
        return finalize(spec, part, offset, offset);
    }
    if offset > spec.max_bytes {
        return Err(DownloadError::TooLarge {
            limit: spec.max_bytes,
            received: offset,
        });
    }

    let mut options = spec.options.clone();
    if offset > 0 {
        options
            .headers
            .insert("Range".to_owned(), format!("bytes={offset}-"));
    }
    let response = client.execute(&Request {
        url: spec.url.clone(),
        options,
    })?;

    let append = offset > 0 && response.status == 206;
    let mut file = if append {
        OpenOptions::new().append(true).open(part)?
    } else {
        OpenOptions::new()
            .create(true)
            .truncate(true)
            .write(true)
            .open(part)?
    };
    let received = offset.saturating_add(response.body.len() as u64);
    if received > spec.max_bytes {
        return Err(DownloadError::TooLarge {
            limit: spec.max_bytes,
            received,
        });
    }
    if !response.is_success() && !append {
        return Err(DownloadError::Net(NetError::from_status(response.status)));
    }
    if response.body.is_empty() {
        return Err(DownloadError::NoBytes);
    }
    file.write_all(&response.body)?;
    file.flush()?;
    drop(file);

    let actual = std::fs::metadata(part)?.len();
    finalize(spec, part, actual, offset)
}

fn finalize(
    spec: &DownloadSpec,
    part: &Path,
    actual: u64,
    resumed_from: u64,
) -> Result<DownloadReport, DownloadError> {
    if let Some(expected) = spec.expected_size {
        if expected != actual {
            return Err(DownloadError::SizeMismatch { expected, actual });
        }
    }
    let bytes = std::fs::read(part)?;
    let digest: [u8; 32] = Sha256::digest(&bytes).into();
    if spec.sha256.is_some_and(|expected| expected != digest) {
        return Err(DownloadError::HashMismatch);
    }
    std::fs::rename(part, &spec.target)?;
    Ok(DownloadReport {
        bytes: actual,
        resumed_from,
        sha256: digest,
    })
}

#[must_use]
pub fn part_path(target: &Path) -> PathBuf {
    let mut name = target.as_os_str().to_owned();
    name.push(".part");
    PathBuf::from(name)
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, reason = "测试断言用 unwrap 失败即失败")]

    use super::*;

    #[test]
    fn part_path_appends_suffix() {
        assert_eq!(
            part_path(Path::new("/tmp/a.mp4")),
            PathBuf::from("/tmp/a.mp4.part")
        );
    }

    #[test]
    fn finalize_checks_size_and_hash_then_renames() {
        let root = std::env::temp_dir().join(format!("pholix-download-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(&root).unwrap();
        let target = root.join("file.bin");
        let part = part_path(&target);
        std::fs::write(&part, b"abc").unwrap();

        let mut spec = DownloadSpec::new("https://a.example/f", &target);
        spec.expected_size = Some(4);
        assert!(matches!(
            finalize(&spec, &part, 3, 0),
            Err(DownloadError::SizeMismatch { .. })
        ));

        let digest: [u8; 32] = Sha256::digest(b"abcd").into();
        spec.expected_size = Some(4);
        spec.sha256 = Some(digest);
        std::fs::write(&part, b"abcd").unwrap();
        let report = finalize(&spec, &part, 4, 0).unwrap();
        assert_eq!(report.bytes, 4);
        assert_eq!(std::fs::read(&target).unwrap(), b"abcd");
        assert!(!part.exists());

        std::fs::write(&part, b"abcd").unwrap();
        spec.sha256 = Some([0; 32]);
        assert!(matches!(
            finalize(&spec, &part, 4, 0),
            Err(DownloadError::HashMismatch)
        ));
        std::fs::remove_dir_all(root).unwrap();
    }
}

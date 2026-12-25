//! TV `Local.java` 文件服务与 Nano 静态资源兜底。
//!
//! - `/file`、`/file/<path>`：文件流（ETag、`If-None-Match`、Range/206/416）或目录列表 JSON；
//! - `/newFolder`、`/delFolder`、`/delFile`、`/rename`、`/move`、`/upload`：目录与文件管理；
//! - `StaticAssets`：内嵌静态资源（默认 `index.html`），对应 Nano 的 `getAssets`。
//!
//! 所有路径都限制在 `root` 内（含符号链接解析后的真实路径）；TV 对回环地址放开的
//! 任意路径读取在这里不开放，因为服务监听局域网。

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::time::UNIX_EPOCH;

use chrono::TimeZone;

use crate::{decode, parse_form, Request, Response};

const ZIP_ENTRY_LIMIT: usize = 4096;
const ZIP_BYTE_LIMIT: u64 = 512 * 1024 * 1024;

/// 根目录内的文件服务。
#[derive(Debug, Clone)]
pub struct LocalService {
    root: PathBuf,
}

impl LocalService {
    /// 以 `root` 为共享目录；目录不存在时各请求按 404 处理。
    #[must_use]
    pub fn new(root: impl Into<PathBuf>) -> Self {
        Self { root: root.into() }
    }

    /// 共享目录。
    #[must_use]
    pub fn root(&self) -> &Path {
        &self.root
    }

    /// 处理 Local 路由；不属于这些路径时返回 `None`。
    #[must_use]
    pub fn handle(&self, request: &Request) -> Option<Response> {
        let path = request.path.as_str();
        if path == "/file" || path.starts_with("/file/") {
            return Some(self.get_file(request));
        }
        match path {
            "/upload" => Some(self.upload(request)),
            "/newFolder" => Some(self.new_folder(request)),
            "/delFolder" | "/delFile" => Some(self.delete(request)),
            "/rename" => Some(self.rename(request)),
            "/move" => Some(self.move_entry(request)),
            _ => None,
        }
    }

    fn get_file(&self, request: &Request) -> Response {
        let raw = request.path.strip_prefix("/file").unwrap_or_default();
        let path = match self.resolve_read(raw) {
            Ok(path) => path,
            Err(response) => return response,
        };
        match fs::metadata(&path) {
            Ok(metadata) if metadata.is_dir() => self.list_directory(&path),
            Ok(_) => self.serve_file(request, &path),
            Err(_) => not_found("File not found"),
        }
    }

    fn serve_file(&self, request: &Request, path: &Path) -> Response {
        let Ok(metadata) = fs::metadata(path) else {
            return not_found("File not found");
        };
        let len = metadata.len();
        let etag = etag(path, &metadata);
        let mime = mime_for(path);
        if let Some(value) = request.headers.get("if-none-match") {
            let value = value.trim();
            if value == "*" || value == etag {
                return Response::bytes(304, mime, Vec::new());
            }
        }
        let if_range_matches = request
            .headers
            .get("if-range")
            .is_none_or(|value| value.trim() == etag);
        let range = if if_range_matches {
            request
                .headers
                .get("range")
                .map(|header| parse_range(header, len))
        } else {
            None
        };
        match range {
            Some(RangeOutcome::Invalid) => {
                let mut response = Response::bytes(416, "text/plain", Vec::new());
                response
                    .headers
                    .insert("Content-Range".to_owned(), format!("bytes */{len}"));
                response
            }
            Some(RangeOutcome::Partial(start, end)) => {
                let mut response =
                    Response::file(206, mime, path.to_path_buf(), start, end - start + 1);
                response
                    .headers
                    .insert("Accept-Ranges".to_owned(), "bytes".to_owned());
                response.headers.insert("ETag".to_owned(), etag);
                response.headers.insert(
                    "Content-Range".to_owned(),
                    format!("bytes {start}-{end}/{len}"),
                );
                response
            }
            _ => {
                let mut response = Response::file(200, mime, path.to_path_buf(), 0, len);
                response
                    .headers
                    .insert("Accept-Ranges".to_owned(), "bytes".to_owned());
                response.headers.insert("ETag".to_owned(), etag);
                response
            }
        }
    }

    fn list_directory(&self, directory: &Path) -> Response {
        let Ok(root) = self.canonical_root() else {
            return internal("Storage root not found");
        };
        let Ok(read) = fs::read_dir(directory) else {
            return internal("Unable to list directory");
        };
        let mut entries: Vec<(bool, String, fs::Metadata)> = Vec::new();
        for entry in read.flatten() {
            let Ok(metadata) = entry.metadata() else {
                continue;
            };
            let name = entry.file_name().to_string_lossy().into_owned();
            let is_dir = metadata.is_dir();
            if is_dir && name == ".tv-downloads" {
                continue;
            }
            entries.push((is_dir, name, metadata));
        }
        entries.sort_by(|a, b| {
            b.0.cmp(&a.0)
                .then_with(|| a.1.to_lowercase().cmp(&b.1.to_lowercase()))
        });
        let directory_path = display_path(directory, &root);
        let parent = if directory == root {
            ".".to_owned()
        } else {
            directory.parent().map_or_else(String::new, |parent| {
                if parent == root {
                    String::new()
                } else {
                    display_path(parent, &root)
                }
            })
        };
        let files: Vec<serde_json::Value> = entries
            .into_iter()
            .map(|(is_dir, name, metadata)| {
                serde_json::json!({
                    "name": name,
                    "path": format!("{directory_path}/{name}"),
                    "time": format_time(&metadata),
                    "dir": i32::from(is_dir),
                })
            })
            .collect();
        let info = serde_json::json!({ "parent": parent, "files": files });
        match serde_json::to_vec(&info) {
            Ok(body) => Response::bytes(200, "application/json", body),
            Err(_) => internal("Unable to encode listing"),
        }
    }

    fn upload(&self, request: &Request) -> Response {
        let result = (|| -> Result<(), Response> {
            let content_type = request
                .headers
                .get("content-type")
                .map(String::as_str)
                .unwrap_or_default();
            let parts = parse_multipart(content_type, &request.body)?;
            let mut files: Vec<(String, Vec<u8>)> = Vec::new();
            let mut directory = None;
            for part in parts {
                if let Some(filename) = part.filename {
                    files.push((filename, part.data));
                } else if part.name == "path" {
                    directory = Some(String::from_utf8_lossy(&part.data).into_owned());
                }
            }
            if files.is_empty() {
                return Err(bad_request("Missing upload file"));
            }
            let Some(path) = directory else {
                return Err(bad_request("Missing path"));
            };
            let directory = self.resolve_existing_dir(&path)?;
            for (name, data) in files {
                validate_name(&name)?;
                if name.to_ascii_lowercase().ends_with(".zip") {
                    extract_zip(&directory, std::io::Cursor::new(&data))?;
                } else {
                    write_atomically(&directory.join(&name), &data)
                        .map_err(|_| internal("Unable to store upload"))?;
                }
            }
            Ok(())
        })();
        finish(result)
    }

    fn new_folder(&self, request: &Request) -> Response {
        let params = params(request);
        let Some(path) = params.get("path") else {
            return bad_request("Missing path");
        };
        let Some(name) = params.get("name") else {
            return bad_request("Invalid file name");
        };
        let result = (|| -> Result<(), Response> {
            let directory = self.resolve_existing_dir(path)?;
            validate_name(name)?;
            let folder = directory.join(name);
            if !folder.is_dir() && fs::create_dir(&folder).is_err() {
                return Err(internal("Unable to create directory"));
            }
            Ok(())
        })();
        finish(result)
    }

    fn delete(&self, request: &Request) -> Response {
        let params = params(request);
        let Some(path) = params.get("path") else {
            return bad_request("Missing path");
        };
        let result = (|| -> Result<(), Response> {
            let target = self.resolve_existing(path)?;
            let root = self.canonical_root()?;
            if target == root {
                return Err(forbidden("Storage root cannot be deleted"));
            }
            remove_entry(&target).map_err(|_| internal("Unable to delete file"))
        })();
        finish(result)
    }

    fn rename(&self, request: &Request) -> Response {
        if !request.method.eq_ignore_ascii_case("POST") {
            return Response::text(405, "text/plain; charset=utf-8", "POST required");
        }
        let params = params(request);
        let Some(path) = params.get("path") else {
            return bad_request("Missing path");
        };
        let Some(name) = params.get("name") else {
            return bad_request("Invalid file name");
        };
        let result = (|| -> Result<(), Response> {
            let source = self.resolve_existing(path)?;
            let Some(directory) = source.parent() else {
                return Err(forbidden("Storage root cannot be moved"));
            };
            let directory = directory.to_path_buf();
            self.move_into(&source, &directory, name)
        })();
        finish(result)
    }

    fn move_entry(&self, request: &Request) -> Response {
        if !request.method.eq_ignore_ascii_case("POST") {
            return Response::text(405, "text/plain; charset=utf-8", "POST required");
        }
        let params = params(request);
        let Some(path) = params.get("path") else {
            return bad_request("Missing path");
        };
        let Some(target) = params.get("target") else {
            return bad_request("Missing target directory");
        };
        let result = (|| -> Result<(), Response> {
            let source = self.resolve_existing(path)?;
            let directory = self.resolve_existing_dir(target)?;
            let Some(name) = source.file_name().and_then(|name| name.to_str()) else {
                return Err(forbidden("Invalid file name"));
            };
            let name = name.to_owned();
            self.move_into(&source, &directory, &name)
        })();
        finish(result)
    }

    fn move_into(&self, source: &Path, directory: &Path, name: &str) -> Result<(), Response> {
        let root = self.canonical_root()?;
        if source == root {
            return Err(forbidden("Storage root cannot be moved"));
        }
        validate_name(name)?;
        let target = directory.join(name);
        if fs::symlink_metadata(&target).is_ok() {
            return Err(Response::text(
                409,
                "text/plain; charset=utf-8",
                "Target already exists",
            ));
        }
        if directory.starts_with(source) {
            return Err(bad_request("Cannot move into itself"));
        }
        fs::rename(source, &target).map_err(|_| internal("Unable to move file"))
    }

    pub(crate) fn canonical_root(&self) -> Result<PathBuf, Response> {
        fs::canonicalize(&self.root).map_err(|_| not_found("Storage root not found"))
    }

    /// `/file` 后的 URL 路径：百分号解码后相对根目录解析，拒绝逃出根目录。
    fn resolve_read(&self, raw: &str) -> Result<PathBuf, Response> {
        let root = self.canonical_root()?;
        let decoded = decode(raw);
        let relative = decoded.trim_start_matches('/');
        let canonical =
            fs::canonicalize(root.join(relative)).map_err(|_| not_found("File not found"))?;
        if !canonical.starts_with(&root) {
            return Err(forbidden("Path outside shared storage"));
        }
        Ok(canonical)
    }

    /// 表单里的相对路径（如 `sub/a.mp4`）：解析到已存在的真实路径。
    fn resolve_existing(&self, path: &str) -> Result<PathBuf, Response> {
        let root = self.canonical_root()?;
        let relative = path.trim_start_matches(['/', '\\']);
        let canonical =
            fs::canonicalize(root.join(relative)).map_err(|_| not_found("File not found"))?;
        if !canonical.starts_with(&root) {
            return Err(forbidden("Path outside shared storage"));
        }
        Ok(canonical)
    }

    pub(crate) fn resolve_existing_dir(&self, path: &str) -> Result<PathBuf, Response> {
        let directory = self.resolve_existing(path)?;
        if !directory.is_dir() {
            return Err(not_found("Directory not found"));
        }
        Ok(directory)
    }
}

/// Nano 的静态资源兜底：路径映射到内嵌文件，`/` 默认 `index.html`。
#[derive(Debug, Clone)]
pub struct StaticAssets {
    files: BTreeMap<String, Vec<u8>>,
    index: String,
}

impl StaticAssets {
    /// 用 `(路径, 文本)` 列表建表；路径可带前导 `/`。
    #[must_use]
    pub fn new(
        files: impl IntoIterator<Item = (&'static str, &'static str)>,
        index: impl Into<String>,
    ) -> Self {
        let mut assets = Self {
            files: BTreeMap::new(),
            index: index.into(),
        };
        for (name, body) in files {
            assets.files.insert(
                name.trim_start_matches('/').to_owned(),
                body.as_bytes().to_vec(),
            );
        }
        assets
    }

    /// 加入或覆盖一个静态资源。
    pub fn insert(&mut self, name: &str, body: impl Into<Vec<u8>>) {
        self.files
            .insert(name.trim_start_matches('/').to_owned(), body.into());
    }

    /// 处理一次请求；缺失资源返回 404 HTML（与 TV `getAssets` 一致）。
    #[must_use]
    pub fn serve(&self, request: &Request) -> Response {
        if !request.method.eq_ignore_ascii_case("GET")
            && !request.method.eq_ignore_ascii_case("HEAD")
        {
            return Response::text(405, "text/plain; charset=utf-8", "GET required");
        }
        let decoded = decode(&request.path);
        let name = decoded.trim_start_matches('/');
        let name = if name.is_empty() {
            self.index.as_str()
        } else {
            name
        };
        if name
            .split('/')
            .any(|part| part == ".." || part == "." || part.contains(['\\', '\0']))
        {
            return Response::bytes(404, "text/html", Vec::new());
        }
        match self.files.get(name) {
            Some(body) => Response::bytes(200, mime_for(Path::new(name)), body.clone()),
            None => Response::bytes(404, "text/html", Vec::new()),
        }
    }
}

enum RangeOutcome {
    Full,
    Partial(u64, u64),
    Invalid,
}

fn parse_range(header: &str, len: u64) -> RangeOutcome {
    let Some(spec) = header.strip_prefix("bytes=") else {
        return RangeOutcome::Full;
    };
    let spec = spec.trim();
    if spec.contains(',') {
        return RangeOutcome::Invalid;
    }
    let mut bounds = spec.split('-');
    let (Some(first), Some(last), None) = (bounds.next(), bounds.next(), bounds.next()) else {
        return RangeOutcome::Invalid;
    };
    let first = first.trim();
    let last = last.trim();
    if first.is_empty() {
        let Ok(suffix) = last.parse::<u64>() else {
            return RangeOutcome::Invalid;
        };
        if len == 0 || suffix == 0 {
            return RangeOutcome::Invalid;
        }
        let length = suffix.min(len);
        return RangeOutcome::Partial(len - length, len - 1);
    }
    let Ok(start) = first.parse::<u64>() else {
        return RangeOutcome::Invalid;
    };
    let end = if last.is_empty() {
        len.saturating_sub(1)
    } else {
        let Ok(end) = last.parse::<u64>() else {
            return RangeOutcome::Invalid;
        };
        end
    };
    if start >= len || end < start {
        return RangeOutcome::Invalid;
    }
    RangeOutcome::Partial(start, end.min(len - 1))
}

fn etag(path: &Path, metadata: &fs::Metadata) -> String {
    let modified = metadata
        .modified()
        .ok()
        .and_then(|time| time.duration_since(UNIX_EPOCH).ok())
        .map_or(0, |duration| duration.as_millis());
    let text = format!("{}{}{}", path.to_string_lossy(), modified, metadata.len());
    format!("{:x}", crc32(text.as_bytes()))
}

fn crc32(bytes: &[u8]) -> u32 {
    let mut crc = 0xffff_ffff_u32;
    for &byte in bytes {
        crc ^= u32::from(byte);
        for _ in 0..8 {
            let mask = (crc & 1).wrapping_neg();
            crc = (crc >> 1) ^ (0xedb8_8320 & mask);
        }
    }
    !crc
}

pub(crate) fn display_path(path: &Path, root: &Path) -> String {
    let relative = path.strip_prefix(root).unwrap_or(path);
    if relative.as_os_str().is_empty() {
        String::new()
    } else {
        format!("/{}", relative.to_string_lossy().replace('\\', "/"))
    }
}

fn format_time(metadata: &fs::Metadata) -> String {
    let millis = metadata
        .modified()
        .ok()
        .and_then(|time| time.duration_since(UNIX_EPOCH).ok())
        .and_then(|duration| i64::try_from(duration.as_millis()).ok())
        .unwrap_or(0);
    chrono::Local
        .timestamp_millis_opt(millis)
        .single()
        .map_or_else(String::new, |time| {
            time.format("%Y/%m/%d %H:%M:%S").to_string()
        })
}

fn mime_for(path: &Path) -> &'static str {
    let extension = path
        .extension()
        .and_then(|extension| extension.to_str())
        .unwrap_or_default()
        .to_ascii_lowercase();
    MIME_TABLE
        .iter()
        .find(|(names, _)| names.contains(&extension.as_str()))
        .map_or("application/octet-stream", |(_, mime)| *mime)
}

/// 扩展名 → 内容类型；同一类型的多个扩展名放一组，查找按组线性匹配。
const MIME_TABLE: &[(&[&str], &str)] = &[
    (&["html", "htm"], "text/html"),
    (&["css"], "text/css"),
    (&["js", "mjs"], "application/javascript"),
    (&["json"], "application/json"),
    (&["txt", "log", "m3u", "m3u8"], "text/plain"),
    (&["xml"], "application/xml"),
    (&["svg"], "image/svg+xml"),
    (&["png"], "image/png"),
    (&["jpg", "jpeg"], "image/jpeg"),
    (&["gif"], "image/gif"),
    (&["webp"], "image/webp"),
    (&["ico"], "image/x-icon"),
    (&["mp4", "m4v"], "video/mp4"),
    (&["mkv"], "video/x-matroska"),
    (&["webm"], "video/webm"),
    (&["ts"], "video/mp2t"),
    (&["mp3"], "audio/mpeg"),
    (&["aac"], "audio/aac"),
    (&["flac"], "audio/flac"),
    (&["srt"], "application/x-subrip"),
    (&["vtt"], "text/vtt"),
    (&["zip"], "application/zip"),
    (&["gz"], "application/gzip"),
    (&["apk"], "application/vnd.android.package-archive"),
    (&["pdf"], "application/pdf"),
    (&["wasm"], "application/wasm"),
];

pub(crate) fn params(request: &Request) -> BTreeMap<String, String> {
    let mut params = request.query.clone();
    if request.method.eq_ignore_ascii_case("POST") && !request.body.is_empty() {
        params.extend(parse_form(&request.body));
    }
    params
}

pub(crate) fn validate_name(name: &str) -> Result<(), Response> {
    if name.is_empty() || name == "." || name == ".." || name.contains(['/', '\\', '\0']) {
        return Err(bad_request("Invalid file name"));
    }
    Ok(())
}

fn remove_entry(path: &Path) -> std::io::Result<()> {
    let metadata = fs::symlink_metadata(path)?;
    if metadata.file_type().is_symlink() || !metadata.is_dir() {
        fs::remove_file(path)
    } else {
        fs::remove_dir_all(path)
    }
}

fn write_atomically(target: &Path, bytes: &[u8]) -> std::io::Result<()> {
    let parent = target
        .parent()
        .ok_or_else(|| std::io::Error::other("missing parent"))?;
    let name = target
        .file_name()
        .and_then(|name| name.to_str())
        .unwrap_or("upload");
    let temp = parent.join(format!(".{name}.upload"));
    let result = fs::write(&temp, bytes).and_then(|()| fs::rename(&temp, target));
    if result.is_err() {
        let _ = fs::remove_file(&temp);
    }
    result
}

pub(crate) struct Part {
    pub(crate) name: String,
    pub(crate) filename: Option<String>,
    pub(crate) data: Vec<u8>,
}

pub(crate) fn parse_multipart(content_type: &str, body: &[u8]) -> Result<Vec<Part>, Response> {
    let boundary =
        boundary_of(content_type).ok_or_else(|| bad_request("Missing multipart boundary"))?;
    let delimiter = format!("--{boundary}");
    let delimiter = delimiter.as_bytes();
    let start = find(body, delimiter, 0).ok_or_else(|| bad_request("Malformed multipart body"))?;
    let mut cursor = start + delimiter.len();
    let mut parts = Vec::new();
    let separator = format!("\r\n--{boundary}");
    let separator = separator.as_bytes();
    loop {
        if body.get(cursor..cursor + 2) == Some(b"--") {
            break;
        }
        if body.get(cursor..cursor + 2) != Some(b"\r\n") {
            return Err(bad_request("Malformed multipart body"));
        }
        cursor += 2;
        let head_end = find(body, b"\r\n\r\n", cursor)
            .ok_or_else(|| bad_request("Malformed multipart body"))?;
        let head = String::from_utf8_lossy(&body[cursor..head_end]).into_owned();
        let (name, filename) =
            parse_disposition(&head).ok_or_else(|| bad_request("Malformed multipart part"))?;
        let data_start = head_end + 4;
        let data_end = find(body, separator, data_start)
            .ok_or_else(|| bad_request("Malformed multipart body"))?;
        parts.push(Part {
            name,
            filename,
            data: body[data_start..data_end].to_vec(),
        });
        cursor = data_end + separator.len();
    }
    Ok(parts)
}

fn boundary_of(content_type: &str) -> Option<String> {
    let mut segments = content_type.split(';').map(str::trim);
    if !segments.next()?.eq_ignore_ascii_case("multipart/form-data") {
        return None;
    }
    segments.find_map(|segment| {
        let (key, value) = segment.split_once('=')?;
        if !key.trim().eq_ignore_ascii_case("boundary") {
            return None;
        }
        let value = value.trim().trim_matches('"');
        (!value.is_empty()).then(|| value.to_owned())
    })
}

fn parse_disposition(head: &str) -> Option<(String, Option<String>)> {
    let line = head.lines().find(|line| {
        line.trim_start()
            .to_ascii_lowercase()
            .starts_with("content-disposition:")
    })?;
    let name = disposition_param(line, "name")?;
    let filename = disposition_param(line, "filename");
    Some((name, filename))
}

fn disposition_param(line: &str, key: &str) -> Option<String> {
    let rest = line.split_once(':')?.1;
    for segment in rest.split(';').skip(1) {
        let Some((name, value)) = segment.split_once('=') else {
            continue;
        };
        if name.trim().eq_ignore_ascii_case(key) {
            let value = value.trim().trim_matches('"');
            return Some(value.to_owned());
        }
    }
    None
}

fn find(haystack: &[u8], needle: &[u8], from: usize) -> Option<usize> {
    if needle.is_empty() || from >= haystack.len() || needle.len() > haystack.len() - from {
        return None;
    }
    haystack[from..]
        .windows(needle.len())
        .position(|window| window == needle)
        .map(|index| index + from)
}

pub(crate) fn extract_zip<R: std::io::Read + std::io::Seek>(
    directory: &Path,
    reader: R,
) -> Result<(), Response> {
    let mut archive =
        zip::ZipArchive::new(reader).map_err(|_| bad_request("Unable to extract archive"))?;
    if archive.len() > ZIP_ENTRY_LIMIT {
        return Err(bad_request("Archive too large"));
    }
    let mut total = 0_u64;
    for index in 0..archive.len() {
        let mut entry = archive
            .by_index(index)
            .map_err(|_| bad_request("Unable to extract archive"))?;
        let Ok(raw_name) = entry.name() else {
            return Err(bad_request("Invalid archive entry"));
        };
        let relative = sanitize_archive_name(&raw_name)?;
        let target = directory.join(&relative);
        if entry.is_dir() {
            fs::create_dir_all(&target).map_err(|_| internal("Unable to extract archive"))?;
            continue;
        }
        total = total.saturating_add(entry.size());
        if total > ZIP_BYTE_LIMIT {
            return Err(bad_request("Archive too large"));
        }
        if let Some(parent) = target.parent() {
            fs::create_dir_all(parent).map_err(|_| internal("Unable to extract archive"))?;
        }
        let mut file =
            fs::File::create(&target).map_err(|_| internal("Unable to extract archive"))?;
        std::io::copy(&mut entry, &mut file).map_err(|_| internal("Unable to extract archive"))?;
    }
    Ok(())
}

fn sanitize_archive_name(name: &str) -> Result<PathBuf, Response> {
    let trimmed = name.trim_end_matches(['/', '\\']);
    if trimmed.is_empty() {
        return Err(bad_request("Invalid archive entry"));
    }
    let mut path = PathBuf::new();
    for component in trimmed.split(['/', '\\']) {
        if component.is_empty() || component == "." {
            continue;
        }
        if component == ".." || component.contains(':') {
            return Err(bad_request("Invalid archive entry"));
        }
        path.push(component);
    }
    if path.as_os_str().is_empty() {
        return Err(bad_request("Invalid archive entry"));
    }
    Ok(path)
}

fn finish(result: Result<(), Response>) -> Response {
    result.map_or_else(
        |response| response,
        |()| Response::text(200, "text/plain", "OK"),
    )
}

pub(crate) fn bad_request(message: &str) -> Response {
    Response::text(400, "text/plain; charset=utf-8", message)
}

pub(crate) fn forbidden(message: &str) -> Response {
    Response::text(403, "text/plain; charset=utf-8", message)
}

pub(crate) fn not_found(message: &str) -> Response {
    Response::text(404, "text/plain; charset=utf-8", message)
}

pub(crate) fn internal(message: &str) -> Response {
    Response::text(500, "text/plain; charset=utf-8", message)
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, reason = "测试断言用 unwrap 失败即失败")]

    use std::sync::atomic::{AtomicUsize, Ordering};

    use super::*;

    fn temp_root(name: &str) -> PathBuf {
        static COUNTER: AtomicUsize = AtomicUsize::new(0);
        let index = COUNTER.fetch_add(1, Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!(
            "pholix-server-{name}-{}-{index}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn get(path: &str) -> Request {
        Request {
            method: "GET".to_owned(),
            path: path.to_owned(),
            query: BTreeMap::new(),
            headers: BTreeMap::new(),
            body: Vec::new(),
            remote: None,
        }
    }

    fn with_header(mut request: Request, name: &str, value: &str) -> Request {
        request.headers.insert(name.to_owned(), value.to_owned());
        request
    }

    fn post(path: &str, form: &[(&str, &str)]) -> Request {
        let body = form
            .iter()
            .map(|(name, value)| format!("{name}={value}"))
            .collect::<Vec<_>>()
            .join("&");
        Request {
            method: "POST".to_owned(),
            path: path.to_owned(),
            query: BTreeMap::new(),
            headers: BTreeMap::new(),
            body: body.into_bytes(),
            remote: None,
        }
    }

    fn body_text(response: &Response) -> String {
        String::from_utf8_lossy(&response.body).into_owned()
    }

    #[test]
    fn serves_files_with_etag_range_and_not_modified() {
        let root = temp_root("serve");
        fs::write(root.join("a.txt"), b"hello world").unwrap();
        fs::write(root.join("My Video.mp4"), b"video").unwrap();
        let service = LocalService::new(&root);

        let full = service.handle(&get("/file/a.txt")).unwrap();
        assert_eq!(full.status, 200);
        assert_eq!(full.content_type, "text/plain");
        assert_eq!(
            full.headers.get("Accept-Ranges").map(String::as_str),
            Some("bytes")
        );
        let etag = full.headers.get("ETag").cloned().unwrap();
        assert!(!etag.is_empty());
        assert_eq!(full.file.as_ref().unwrap().length, 11);
        assert_eq!(full.file.as_ref().unwrap().offset, 0);

        let cached = service
            .handle(&with_header(get("/file/a.txt"), "if-none-match", &etag))
            .unwrap();
        assert_eq!(cached.status, 304);
        let wildcard = service
            .handle(&with_header(get("/file/a.txt"), "if-none-match", "*"))
            .unwrap();
        assert_eq!(wildcard.status, 304);

        let partial = service
            .handle(&with_header(get("/file/a.txt"), "range", "bytes=0-4"))
            .unwrap();
        assert_eq!(partial.status, 206);
        assert_eq!(
            partial.headers.get("Content-Range").map(String::as_str),
            Some("bytes 0-4/11")
        );
        let file = partial.file.as_ref().unwrap();
        assert_eq!((file.offset, file.length), (0, 5));

        let suffix = service
            .handle(&with_header(get("/file/a.txt"), "range", "bytes=-3"))
            .unwrap();
        assert_eq!(suffix.status, 206);
        assert_eq!(
            suffix.headers.get("Content-Range").map(String::as_str),
            Some("bytes 8-10/11")
        );

        let open = service
            .handle(&with_header(get("/file/a.txt"), "range", "bytes=5-"))
            .unwrap();
        assert_eq!(open.status, 206);
        assert_eq!(
            open.headers.get("Content-Range").map(String::as_str),
            Some("bytes 5-10/11")
        );

        let invalid = service
            .handle(&with_header(get("/file/a.txt"), "range", "bytes=20-30"))
            .unwrap();
        assert_eq!(invalid.status, 416);
        assert_eq!(
            invalid.headers.get("Content-Range").map(String::as_str),
            Some("bytes */11")
        );

        let stale = service
            .handle(&with_header(
                with_header(get("/file/a.txt"), "range", "bytes=0-4"),
                "if-range",
                "other",
            ))
            .unwrap();
        assert_eq!(stale.status, 200);
        assert_eq!(stale.file.as_ref().unwrap().length, 11);

        let encoded = service.handle(&get("/file/My%20Video.mp4")).unwrap();
        assert_eq!(encoded.status, 200);
        assert_eq!(encoded.content_type, "video/mp4");

        let missing = service.handle(&get("/file/none.txt")).unwrap();
        assert_eq!(missing.status, 404);
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn lists_directories_like_tv() {
        let root = temp_root("list");
        fs::create_dir_all(root.join("sub/nested")).unwrap();
        fs::create_dir_all(root.join(".tv-downloads")).unwrap();
        fs::write(root.join("b.txt"), b"b").unwrap();
        fs::write(root.join("A.txt"), b"a").unwrap();
        fs::write(root.join("sub/x.txt"), b"x").unwrap();
        let service = LocalService::new(&root);

        let listing = service.handle(&get("/file")).unwrap();
        assert_eq!(listing.status, 200);
        assert_eq!(listing.content_type, "application/json");
        let json: serde_json::Value = serde_json::from_slice(&listing.body).unwrap();
        assert_eq!(json["parent"], ".");
        let names: Vec<&str> = json["files"]
            .as_array()
            .unwrap()
            .iter()
            .map(|entry| entry["name"].as_str().unwrap())
            .collect();
        assert_eq!(names, ["sub", "A.txt", "b.txt"]);
        let first = &json["files"][0];
        assert_eq!(first["path"], "/sub");
        assert_eq!(first["dir"], 1);
        let time = first["time"].as_str().unwrap();
        assert_eq!(time.len(), 19, "{time}");
        assert!(time.contains('/') && time.contains(':'), "{time}");

        let sub = service.handle(&get("/file/sub")).unwrap();
        let json: serde_json::Value = serde_json::from_slice(&sub.body).unwrap();
        assert_eq!(json["parent"], "");
        assert_eq!(json["files"][0]["name"], "nested");
        assert_eq!(json["files"][1]["path"], "/sub/x.txt");

        let nested = service.handle(&get("/file/sub/nested")).unwrap();
        let json: serde_json::Value = serde_json::from_slice(&nested.body).unwrap();
        assert_eq!(json["parent"], "/sub");
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn blocks_paths_outside_the_root() {
        let root = temp_root("escape");
        let outside = root
            .parent()
            .unwrap()
            .join(format!("pholix-server-outside-{}.txt", std::process::id()));
        fs::write(&outside, b"secret").unwrap();
        let name = outside.file_name().unwrap().to_str().unwrap().to_owned();
        let service = LocalService::new(&root);

        let escaped = service.handle(&get(&format!("/file/../{name}"))).unwrap();
        assert_eq!(escaped.status, 403);
        let encoded = service
            .handle(&get(&format!("/file/%2e%2e/{name}")))
            .unwrap();
        assert_eq!(encoded.status, 403);

        #[cfg(unix)]
        {
            std::os::unix::fs::symlink(&outside, root.join("link.txt")).unwrap();
            let linked = service.handle(&get("/file/link.txt")).unwrap();
            assert_eq!(linked.status, 403);
        }
        let _ = fs::remove_file(&outside);
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn creates_deletes_renames_and_moves_entries() {
        let root = temp_root("manage");
        let service = LocalService::new(&root);

        let created = service.handle(&post("/newFolder", &[("path", ""), ("name", "docs")]));
        assert_eq!(created.unwrap().status, 200);
        assert!(root.join("docs").is_dir());

        let get_rename = service.handle(&get("/rename"));
        assert_eq!(get_rename.unwrap().status, 405);

        let renamed = service.handle(&post("/rename", &[("path", "docs"), ("name", "notes")]));
        assert_eq!(renamed.unwrap().status, 200);
        assert!(root.join("notes").is_dir());
        assert!(!root.join("docs").exists());

        let nested = service.handle(&post(
            "/newFolder",
            &[("path", "notes"), ("name", "nested")],
        ));
        assert_eq!(nested.unwrap().status, 200);
        fs::write(root.join("notes/a.txt"), b"a").unwrap();

        let moved = service.handle(&post(
            "/move",
            &[("path", "notes/a.txt"), ("target", "notes/nested")],
        ));
        assert_eq!(moved.unwrap().status, 200);
        assert!(root.join("notes/nested/a.txt").is_file());

        let conflict = service.handle(&post(
            "/move",
            &[("path", "notes/a.txt"), ("target", "notes/nested")],
        ));
        assert_eq!(conflict.unwrap().status, 404);

        let self_move = service.handle(&post(
            "/move",
            &[("path", "notes/nested"), ("target", "notes")],
        ));
        assert_eq!(self_move.unwrap().status, 409);
        let into_self = service.handle(&post(
            "/move",
            &[("path", "notes"), ("target", "notes/nested")],
        ));
        assert_eq!(into_self.unwrap().status, 400);

        let removed_file = service.handle(&post("/delFile", &[("path", "notes/nested/a.txt")]));
        assert_eq!(removed_file.unwrap().status, 200);
        assert!(!root.join("notes/nested/a.txt").exists());

        let removed_dir = service.handle(&post("/delFolder", &[("path", "notes")]));
        assert_eq!(removed_dir.unwrap().status, 200);
        assert!(!root.join("notes").exists());

        let root_delete = service.handle(&post("/delFolder", &[("path", "")]));
        assert_eq!(root_delete.unwrap().status, 403);

        let missing_parent =
            service.handle(&post("/newFolder", &[("path", "missing"), ("name", "x")]));
        assert_eq!(missing_parent.unwrap().status, 404);

        let bad_name = service.handle(&post("/newFolder", &[("path", ""), ("name", "../x")]));
        assert_eq!(bad_name.unwrap().status, 400);
        let _ = fs::remove_dir_all(&root);
    }

    fn multipart(boundary: &str, fields: &[(&str, Option<&str>, &[u8])]) -> Vec<u8> {
        let mut body = Vec::new();
        for (name, filename, data) in fields {
            body.extend_from_slice(format!("--{boundary}\r\n").as_bytes());
            match filename {
                Some(filename) => body.extend_from_slice(
                    format!(
                        "Content-Disposition: form-data; name=\"{name}\"; filename=\"{filename}\"\r\nContent-Type: application/octet-stream\r\n\r\n"
                    )
                    .as_bytes(),
                ),
                None => body.extend_from_slice(
                    format!("Content-Disposition: form-data; name=\"{name}\"\r\n\r\n").as_bytes(),
                ),
            }
            body.extend_from_slice(data);
            body.extend_from_slice(b"\r\n");
        }
        body.extend_from_slice(format!("--{boundary}--\r\n").as_bytes());
        body
    }

    fn zip_bytes(entries: &[(&str, &[u8])]) -> Vec<u8> {
        let mut buffer = std::io::Cursor::new(Vec::new());
        {
            let mut writer = zip::ZipWriter::new(&mut buffer);
            for (name, data) in entries {
                writer
                    .start_file(*name, zip::write::SimpleFileOptions::default())
                    .unwrap();
                std::io::Write::write_all(&mut writer, data).unwrap();
            }
            writer.finish().unwrap();
        }
        buffer.into_inner()
    }

    #[test]
    fn uploads_multipart_files_and_extracts_zips() {
        let root = temp_root("upload");
        let service = LocalService::new(&root);
        let boundary = "BOUNDARY123";
        let body = multipart(
            boundary,
            &[
                ("path", None, b""),
                ("file", Some("hello.txt"), b"hi there"),
            ],
        );
        let mut upload = Request {
            method: "POST".to_owned(),
            path: "/upload".to_owned(),
            query: BTreeMap::new(),
            headers: BTreeMap::new(),
            body,
            remote: None,
        };
        upload.headers.insert(
            "content-type".to_owned(),
            format!("multipart/form-data; boundary={boundary}"),
        );
        let response = service.handle(&upload).unwrap();
        assert_eq!(response.status, 200, "{}", body_text(&response));
        assert_eq!(fs::read(root.join("hello.txt")).unwrap(), b"hi there");

        let archive = zip_bytes(&[("dir/a.txt", b"alpha"), ("b.txt", b"beta")]);
        let body = multipart(
            boundary,
            &[
                ("path", None, b""),
                ("file", Some("bundle.zip"), archive.as_slice()),
            ],
        );
        let mut zip_upload = upload.clone();
        zip_upload.body = body;
        let response = service.handle(&zip_upload).unwrap();
        assert_eq!(response.status, 200, "{}", body_text(&response));
        assert_eq!(fs::read(root.join("dir/a.txt")).unwrap(), b"alpha");
        assert_eq!(fs::read(root.join("b.txt")).unwrap(), b"beta");

        let evil = zip_bytes(&[("../evil.txt", b"nope")]);
        let body = multipart(
            boundary,
            &[
                ("path", None, b""),
                ("file", Some("evil.zip"), evil.as_slice()),
            ],
        );
        let mut evil_upload = upload.clone();
        evil_upload.body = body;
        let response = service.handle(&evil_upload).unwrap();
        assert_eq!(response.status, 400);
        assert!(!root.parent().unwrap().join("evil.txt").exists());

        let mut empty = upload;
        empty.body = multipart(boundary, &[("path", None, b"")]);
        let response = service.handle(&empty).unwrap();
        assert_eq!(response.status, 400);
        assert_eq!(body_text(&response), "Missing upload file");
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn static_assets_serve_index_and_reject_traversal() {
        let assets = StaticAssets::new(
            [
                ("index.html", "<h1>hi</h1>"),
                ("js/lib/a.js", "console.log(1)"),
            ],
            "index.html",
        );
        let index = assets.serve(&get("/"));
        assert_eq!(index.status, 200);
        assert_eq!(index.content_type, "text/html");
        assert_eq!(body_text(&index), "<h1>hi</h1>");

        let script = assets.serve(&get("/js/lib/a.js"));
        assert_eq!(script.status, 200);
        assert_eq!(script.content_type, "application/javascript");

        let missing = assets.serve(&get("/missing"));
        assert_eq!(missing.status, 404);
        assert_eq!(missing.content_type, "text/html");
        assert!(missing.body.is_empty());

        let traversal = assets.serve(&get("/../index.html"));
        assert_eq!(traversal.status, 404);

        let post_index = Request {
            method: "POST".to_owned(),
            ..get("/")
        };
        assert_eq!(assets.serve(&post_index).status, 405);
    }
}

//! TV `Upload.java`：分块上传（`/upload/start|chunk|finish`）。
//!
//! 浏览器端先算整文件 sha256，再按 4 MiB 分块发送：
//! - `start` 登记目标路径/名字/大小/哈希；`parallel=true` 时分配 `revision` 并允许乱序分块，
//!   否则按偏移顺序追加到 `<id>.part`；
//! - `chunk` 校验偏移与块大小（并行模式按 `<id>.part.<revision>.<index>` 落盘，重复块内容必须一致）；
//! - `finish` 校验整文件哈希，`.zip` 解压到目标目录，其余原子改名到目标文件。
//!
//! 状态存 `<storage>/<id>.json`；响应 JSON 含 `offset`/`complete`/`chunkSize`，
//! 并行模式额外带 `chunks`/`threads`/`revision`，并加 `Cache-Control: no-store`。

use std::collections::{BTreeMap, BTreeSet};
use std::fs::{self, OpenOptions};
use std::io::{Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

use sha2::{Digest as _, Sha256};

use crate::local::{
    Part, bad_request, extract_zip, forbidden, internal, not_found, parse_multipart,
};
use crate::{Request, Response, parse_form};

/// 单块上限，与 TV 一致（4 MiB）；前端校验 `chunkSize <= 4 MiB`。
const CHUNK_SIZE: u64 = 4 * 1024 * 1024;
/// 未完成上传的保留时长：7 天。
const MAX_AGE_MILLIS: u64 = 7 * 24 * 60 * 60 * 1000;
/// 前端用 `Number.isSafeInteger` 校验 `size`/`offset`。
const MAX_FILE_SIZE: u64 = 9_007_199_254_740_991;
const COPY_BUFFER: usize = 64 * 1024;
const THREADS: u32 = 4;

/// 分块上传服务：目标文件写入共享根目录，暂存文件写入缓存目录。
#[derive(Debug)]
pub struct UploadService {
    root: PathBuf,
    storage: PathBuf,
    lock: Mutex<()>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
struct UploadInfo {
    path: String,
    name: String,
    size: u64,
    sha256: String,
    complete: bool,
    revision: Option<String>,
}

impl UploadInfo {
    fn is_empty(&self) -> bool {
        self.sha256.is_empty()
    }

    fn to_json(&self) -> serde_json::Value {
        serde_json::json!({
            "path": self.path,
            "name": self.name,
            "size": self.size,
            "sha256": self.sha256,
            "complete": self.complete,
            "revision": self.revision,
        })
    }

    fn from_json(value: &serde_json::Value) -> Option<Self> {
        let object = value.as_object()?;
        let text = |key: &str| {
            object
                .get(key)
                .and_then(serde_json::Value::as_str)
                .map(str::to_owned)
        };
        Some(Self {
            path: text("path")?,
            name: text("name")?,
            size: object.get("size")?.as_u64()?,
            sha256: text("sha256")?,
            complete: object.get("complete")?.as_bool()?,
            revision: object
                .get("revision")
                .and_then(serde_json::Value::as_str)
                .map(str::to_owned),
        })
    }
}

enum Route {
    Start,
    Chunk,
    Finish,
}

impl UploadService {
    /// `root` 是 `/file` 共享根目录，`storage` 存放未完成上传的状态与分块。
    #[must_use]
    pub fn new(root: impl Into<PathBuf>, storage: impl Into<PathBuf>) -> Self {
        Self {
            root: root.into(),
            storage: storage.into(),
            lock: Mutex::new(()),
        }
    }

    /// 处理分块上传路由；不属于这些路径时返回 `None`。
    #[must_use]
    pub fn handle(&self, request: &Request) -> Option<Response> {
        let route = match request.path.as_str() {
            "/upload/start" => Route::Start,
            "/upload/chunk" => Route::Chunk,
            "/upload/finish" => Route::Finish,
            _ => return None,
        };
        if !request.method.eq_ignore_ascii_case("POST") {
            return Some(Response::text(
                405,
                "text/plain; charset=utf-8",
                "POST required",
            ));
        }
        let _guard = self
            .lock
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        Some(self.dispatch(route, request))
    }

    fn dispatch(&self, route: Route, request: &Request) -> Response {
        let UploadParts {
            fields: params,
            files,
        } = match request_parts(request) {
            Ok(parts) => parts,
            Err(response) => return response,
        };
        let Some(id) = params.get("id").filter(|id| valid_id(id)) else {
            return bad_request("Invalid upload ID");
        };
        let meta = self.storage.join(format!("{id}.json"));
        let data = self.storage.join(format!("{id}.part"));
        let mut info = match load_info(&meta) {
            Ok(info) => info,
            Err(response) => return response,
        };
        let result = match route {
            Route::Start => self.start(&params, &mut info, &data, &meta),
            Route::Chunk => self.chunk(&params, &files, &info, &data, &meta),
            Route::Finish => self.finish_route(&params, &mut info, &data, &meta),
        };
        if let Err(response) = result {
            return response;
        }
        match self.state(&info, &data) {
            Ok(state) => {
                let mut response =
                    Response::bytes(200, "application/json", state.to_string().into_bytes());
                response
                    .headers
                    .insert("Cache-Control".to_owned(), "no-store".to_owned());
                response
            }
            Err(response) => response,
        }
    }

    fn chunk(
        &self,
        params: &BTreeMap<String, String>,
        files: &BTreeMap<String, Vec<u8>>,
        info: &UploadInfo,
        data: &Path,
        meta: &Path,
    ) -> Result<(), Response> {
        if info.is_empty() {
            return Err(not_found("Upload expired; select the file again"));
        }
        check_revision(info, params)?;
        if info.revision.is_some() {
            self.store_chunk(params, files, info, data, meta)
        } else {
            self.append(params, files, info, data)
        }
    }

    fn finish_route(
        &self,
        params: &BTreeMap<String, String>,
        info: &mut UploadInfo,
        data: &Path,
        meta: &Path,
    ) -> Result<(), Response> {
        if info.is_empty() {
            return Err(not_found("Upload expired; select the file again"));
        }
        check_revision(info, params)?;
        self.finish(info, data, meta)
    }

    fn start(
        &self,
        params: &BTreeMap<String, String>,
        info: &mut UploadInfo,
        data: &Path,
        meta: &Path,
    ) -> Result<(), Response> {
        let path = params
            .get("path")
            .ok_or_else(|| bad_request("Invalid upload path"))?;
        let name = params
            .get("name")
            .ok_or_else(|| bad_request("Invalid upload path"))?;
        let hash = params
            .get("sha256")
            .ok_or_else(|| bad_request("Invalid upload file"))?;
        let size = parse_number(params, "size", "Invalid upload file")?;
        self.target(path, name)?;
        if size > MAX_FILE_SIZE || !valid_sha256(hash) {
            return Err(bad_request("Invalid upload file"));
        }
        if !info.is_empty() {
            if info.path != *path || info.name != *name || info.sha256 != *hash || info.size != size
            {
                return Err(bad_request("Upload file changed"));
            }
            if info.revision.is_none() && !info.complete {
                if file_len(data) > size {
                    return Err(internal("Invalid saved upload size"));
                }
                if !data.exists() {
                    fs::File::create(data).map_err(|_| internal("Unable to create upload"))?;
                }
            }
        } else {
            fs::create_dir_all(&self.storage)
                .map_err(|_| internal("Unable to prepare upload storage"))?;
            self.cleanup();
            *info = UploadInfo {
                path: path.clone(),
                name: name.clone(),
                size,
                sha256: hash.clone(),
                complete: false,
                revision: params
                    .get("parallel")
                    .is_some_and(|value| value == "true")
                    .then(uuid_v4),
            };
            if info.revision.is_none() {
                let file =
                    fs::File::create(data).map_err(|_| internal("Unable to create upload"))?;
                file.sync_all()
                    .map_err(|_| internal("Unable to create upload"))?;
            }
        }
        self.save(info, meta)
    }

    fn store_chunk(
        &self,
        params: &BTreeMap<String, String>,
        files: &BTreeMap<String, Vec<u8>>,
        info: &UploadInfo,
        data: &Path,
        meta: &Path,
    ) -> Result<(), Response> {
        if info.complete {
            return Ok(());
        }
        let chunk = files
            .get("chunk")
            .ok_or_else(|| bad_request("Missing upload chunk"))?;
        let offset = parse_number(params, "offset", "Invalid upload chunk range")?;
        let size = parse_number(params, "size", "Invalid upload chunk range")?;
        let total = info.size;
        if offset >= total
            || offset % CHUNK_SIZE != 0
            || size != CHUNK_SIZE.min(total - offset)
            || size != chunk.len() as u64
        {
            return Err(bad_request("Invalid upload chunk range"));
        }
        let revision = info
            .revision
            .as_deref()
            .ok_or_else(|| bad_request("Upload revision changed; resume the file"))?;
        let index = offset / CHUNK_SIZE;
        let target = chunk_path(data, revision, index);
        let staged = temp_path(&self.storage, ".chunk-");
        if let Err(error) = write_synced(&staged, chunk) {
            let _ = fs::remove_file(&staged);
            return Err(internal(&format!("Unable to stage upload chunk: {error}")));
        }
        let result = (|| -> Result<(), Response> {
            if target.is_file() {
                let existing =
                    fs::read(&target).map_err(|_| internal("Unable to read upload chunk"))?;
                if existing.len() as u64 != size || sha256_hex(&existing) != sha256_hex(chunk) {
                    return Err(bad_request("Upload chunk changed"));
                }
            } else {
                fs::rename(&staged, &target)
                    .map_err(|_| internal("Unable to store upload chunk"))?;
            }
            self.save(info, meta)
        })();
        let _ = fs::remove_file(&staged);
        result
    }

    fn append(
        &self,
        params: &BTreeMap<String, String>,
        files: &BTreeMap<String, Vec<u8>>,
        info: &UploadInfo,
        data: &Path,
    ) -> Result<(), Response> {
        if info.complete {
            return Err(bad_request("Upload already completed"));
        }
        let chunk = files
            .get("chunk")
            .ok_or_else(|| bad_request("Missing upload chunk"))?;
        let offset = parse_number(params, "offset", "Invalid upload chunk range")?;
        let size = parse_number(params, "size", "Invalid upload chunk range")?;
        let total = info.size;
        if offset != file_len(data)
            || size == 0
            || size > CHUNK_SIZE
            || size != chunk.len() as u64
            || offset > total.saturating_sub(size)
        {
            return Err(bad_request("Invalid upload chunk range"));
        }
        let result = (|| -> std::io::Result<()> {
            let mut file = OpenOptions::new().create(true).append(true).open(data)?;
            file.write_all(chunk)?;
            file.sync_all()
        })();
        if result.is_err() {
            let _ = truncate_file(data, offset);
            return Err(internal("Unable to store upload chunk"));
        }
        Ok(())
    }

    fn finish(&self, info: &mut UploadInfo, data: &Path, meta: &Path) -> Result<(), Response> {
        if info.complete {
            return Ok(());
        }
        let target = self.target(&info.path, &info.name)?;
        let size = info.size;
        let parallel = info.revision.clone();
        if parallel.is_none() && (!data.is_file() || file_len(data) != size) {
            return Err(internal("Upload is incomplete"));
        }
        let parent = target
            .parent()
            .ok_or_else(|| internal("Upload directory not found"))?;
        let staged = temp_path(parent, "upload-");
        let result = (|| -> Result<(), Response> {
            let digest = match &parallel {
                Some(revision) => assemble_chunks(info, data, revision, &staged)?,
                None => sha256_file(data)?,
            };
            if digest != info.sha256 {
                self.reset_failed_upload(info, data, meta, parallel.is_some())?;
                return Err(internal(
                    "Upload checksum mismatch; resume to resend the file",
                ));
            }
            publish(&target, data, &staged, parallel.is_some())
        })();
        let _ = fs::remove_file(&staged);
        result?;
        info.complete = true;
        self.save(info, meta)?;
        let _ = fs::remove_file(data);
        if let Some(revision) = &parallel {
            delete_chunks(data, revision);
        }
        Ok(())
    }

    fn reset_failed_upload(
        &self,
        info: &mut UploadInfo,
        data: &Path,
        meta: &Path,
        parallel: bool,
    ) -> Result<(), Response> {
        if parallel {
            let previous = info.revision.take();
            info.revision = Some(uuid_v4());
            self.save(info, meta)?;
            if let Some(revision) = previous {
                delete_chunks(data, &revision);
            }
        } else if truncate_file(data, 0).is_err() {
            return Err(internal("Unable to reset upload"));
        }
        Ok(())
    }

    fn state(&self, info: &UploadInfo, data: &Path) -> Result<serde_json::Value, Response> {
        let total = info.size;
        let mut offset = if info.complete { total } else { file_len(data) };
        let mut result = serde_json::Map::new();
        if let Some(revision) = &info.revision {
            let saved = self.saved_chunks(data, revision, total, info.complete)?;
            let mut next = 0_u64;
            while saved.contains(&(next / CHUNK_SIZE)) && next < total {
                next += CHUNK_SIZE.min(total - next);
            }
            offset = if info.complete { total } else { next };
            let chunks: Vec<u64> = saved.into_iter().collect();
            result.insert("chunks".to_owned(), serde_json::json!(chunks));
            result.insert("threads".to_owned(), serde_json::json!(THREADS));
            result.insert("revision".to_owned(), serde_json::json!(revision));
        }
        result.insert("offset".to_owned(), serde_json::json!(offset));
        result.insert("complete".to_owned(), serde_json::json!(info.complete));
        result.insert("chunkSize".to_owned(), serde_json::json!(CHUNK_SIZE));
        Ok(serde_json::Value::Object(result))
    }

    fn saved_chunks(
        &self,
        data: &Path,
        revision: &str,
        total: u64,
        complete: bool,
    ) -> Result<BTreeSet<u64>, Response> {
        let mut saved = BTreeSet::new();
        if complete {
            return Ok(saved);
        }
        let Some(name) = data.file_name().and_then(|name| name.to_str()) else {
            return Err(internal("Invalid saved upload chunk"));
        };
        let prefix = format!("{name}.{revision}.");
        let entries =
            fs::read_dir(&self.storage).map_err(|_| internal("Unable to read upload storage"))?;
        for entry in entries.flatten() {
            let file_name = entry.file_name();
            let Some(file_name) = file_name.to_str() else {
                continue;
            };
            let Some(index) = file_name.strip_prefix(&prefix) else {
                continue;
            };
            if !valid_chunk_index(index) {
                continue;
            }
            let value: u64 = index
                .parse()
                .map_err(|_| internal("Invalid saved upload chunk"))?;
            let start = value
                .checked_mul(CHUNK_SIZE)
                .ok_or_else(|| internal("Invalid saved upload chunk"))?;
            let expected = CHUNK_SIZE.min(total.saturating_sub(start));
            let length = entry.metadata().map(|meta| meta.len()).unwrap_or(0);
            if start >= total || length != expected {
                return Err(internal("Invalid saved upload chunk"));
            }
            saved.insert(value);
        }
        Ok(saved)
    }

    fn target(&self, path: &str, name: &str) -> Result<PathBuf, Response> {
        if name.is_empty() || name == "." || name == ".." || name.contains(['/', '\\', '\0']) {
            return Err(bad_request("Invalid upload path"));
        }
        let root = fs::canonicalize(&self.root).map_err(|_| not_found("Storage root not found"))?;
        let directory = fs::canonicalize(root.join(path.trim_start_matches('/')))
            .map_err(|_| not_found("Upload directory not found"))?;
        if !directory.starts_with(&root) {
            return Err(forbidden("Path outside upload directory"));
        }
        if !directory.is_dir() {
            return Err(not_found("Upload directory not found"));
        }
        Ok(directory.join(name))
    }

    fn save(&self, info: &UploadInfo, meta: &Path) -> Result<(), Response> {
        let bytes = info.to_json().to_string().into_bytes();
        let staged = meta.with_extension("json.tmp");
        if write_synced(&staged, &bytes).is_err() {
            let _ = fs::remove_file(&staged);
            return Err(internal("Unable to save upload state"));
        }
        let result = move_replace(&staged, meta);
        let _ = fs::remove_file(&staged);
        result.map_err(|_| internal("Unable to save upload state"))
    }

    fn cleanup(&self) {
        let Ok(entries) = fs::read_dir(&self.storage) else {
            return;
        };
        let now = now_millis();
        let cutoff = now.saturating_sub(MAX_AGE_MILLIS);
        for entry in entries.flatten() {
            let Ok(metadata) = entry.metadata() else {
                continue;
            };
            if !metadata.is_file() || modified_millis(&metadata) >= cutoff {
                continue;
            }
            let file_name = entry.file_name();
            let Some(file_name) = file_name.to_str() else {
                continue;
            };
            let id = file_name.split('.').next().unwrap_or_default();
            let meta = self.storage.join(format!("{id}.json"));
            let meta_fresh = fs::metadata(&meta)
                .ok()
                .is_some_and(|meta| modified_millis(&meta) >= cutoff);
            if !meta_fresh {
                let _ = fs::remove_file(entry.path());
            }
        }
    }
}

struct UploadParts {
    fields: BTreeMap<String, String>,
    files: BTreeMap<String, Vec<u8>>,
}

fn request_parts(request: &Request) -> Result<UploadParts, Response> {
    let mut fields = request.query.clone();
    let mut files = BTreeMap::new();
    if request.body.is_empty() {
        return Ok(UploadParts { fields, files });
    }
    let content_type = request
        .headers
        .get("content-type")
        .map(String::as_str)
        .unwrap_or_default();
    if content_type
        .trim_start()
        .to_ascii_lowercase()
        .starts_with("multipart/form-data")
    {
        for Part {
            name,
            filename,
            data,
        } in parse_multipart(content_type, &request.body)?
        {
            if filename.is_some() {
                files.insert(name, data);
            } else {
                fields.insert(name, String::from_utf8_lossy(&data).into_owned());
            }
        }
    } else {
        fields.extend(parse_form(&request.body));
    }
    Ok(UploadParts { fields, files })
}

fn check_revision(info: &UploadInfo, params: &BTreeMap<String, String>) -> Result<(), Response> {
    if let Some(revision) = &info.revision {
        if params.get("revision").map(String::as_str) != Some(revision.as_str()) {
            return Err(bad_request("Upload revision changed; resume the file"));
        }
    }
    Ok(())
}

fn load_info(meta: &Path) -> Result<UploadInfo, Response> {
    match fs::read(meta) {
        Ok(bytes) => {
            let value: serde_json::Value = serde_json::from_slice(&bytes)
                .map_err(|_| internal("Unable to read upload state"))?;
            UploadInfo::from_json(&value).ok_or_else(|| internal("Unable to read upload state"))
        }
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(UploadInfo::default()),
        Err(_) => Err(internal("Unable to read upload state")),
    }
}

fn parse_number(
    params: &BTreeMap<String, String>,
    key: &str,
    message: &str,
) -> Result<u64, Response> {
    params
        .get(key)
        .and_then(|value| value.parse().ok())
        .ok_or_else(|| bad_request(message))
}

fn valid_id(id: &str) -> bool {
    id.len() == 32
        && id
            .bytes()
            .all(|byte| matches!(byte, b'0'..=b'9' | b'a'..=b'f'))
}

fn valid_sha256(hash: &str) -> bool {
    hash.len() == 64
        && hash
            .bytes()
            .all(|byte| matches!(byte, b'0'..=b'9' | b'a'..=b'f'))
}

fn valid_chunk_index(index: &str) -> bool {
    if index == "0" {
        return true;
    }
    !index.is_empty()
        && index.len() <= 10
        && !index.starts_with('0')
        && index.bytes().all(|byte| byte.is_ascii_digit())
}

fn file_len(path: &Path) -> u64 {
    fs::metadata(path).map_or(0, |meta| meta.len())
}

fn chunk_path(data: &Path, revision: &str, index: u64) -> PathBuf {
    let name = data
        .file_name()
        .and_then(|name| name.to_str())
        .unwrap_or("upload.part");
    data.with_file_name(format!("{name}.{revision}.{index}"))
}

fn delete_chunks(data: &Path, revision: &str) {
    let Some(parent) = data.parent() else {
        return;
    };
    let Some(name) = data.file_name().and_then(|name| name.to_str()) else {
        return;
    };
    let prefix = format!("{name}.{revision}.");
    let Ok(entries) = fs::read_dir(parent) else {
        return;
    };
    for entry in entries.flatten() {
        if entry
            .file_name()
            .to_str()
            .is_some_and(|file_name| file_name.starts_with(&prefix))
        {
            let _ = fs::remove_file(entry.path());
        }
    }
}

fn assemble_chunks(
    info: &UploadInfo,
    data: &Path,
    revision: &str,
    staged: &Path,
) -> Result<String, Response> {
    let total = info.size;
    let mut output = fs::File::create(staged).map_err(|_| internal("Unable to assemble upload"))?;
    let mut hasher = Sha256::new();
    let mut buffer = vec![0_u8; COPY_BUFFER];
    let mut offset = 0_u64;
    while offset < total {
        let expected = CHUNK_SIZE.min(total - offset);
        let chunk = chunk_path(data, revision, offset / CHUNK_SIZE);
        let metadata = fs::metadata(&chunk).map_err(|_| internal("Upload is incomplete"))?;
        if metadata.len() != expected {
            return Err(internal("Upload is incomplete"));
        }
        let mut input = fs::File::open(&chunk).map_err(|_| internal("Upload is incomplete"))?;
        copy_hashing(&mut input, &mut output, &mut hasher, &mut buffer)
            .map_err(|_| internal("Unable to assemble upload"))?;
        offset += expected;
    }
    output
        .sync_all()
        .map_err(|_| internal("Unable to assemble upload"))?;
    Ok(hex(&hasher.finalize()))
}

fn copy_hashing(
    input: &mut fs::File,
    output: &mut fs::File,
    hasher: &mut Sha256,
    buffer: &mut [u8],
) -> std::io::Result<()> {
    loop {
        let read = input.read(buffer)?;
        if read == 0 {
            return Ok(());
        }
        hasher.update(&buffer[..read]);
        output.write_all(&buffer[..read])?;
    }
}

fn sha256_file(path: &Path) -> Result<String, Response> {
    let mut input = fs::File::open(path).map_err(|_| internal("Upload is incomplete"))?;
    let mut hasher = Sha256::new();
    let mut buffer = vec![0_u8; COPY_BUFFER];
    loop {
        let read = input
            .read(&mut buffer)
            .map_err(|_| internal("Unable to read upload"))?;
        if read == 0 {
            break;
        }
        hasher.update(&buffer[..read]);
    }
    Ok(hex(&hasher.finalize()))
}

fn publish(target: &Path, data: &Path, staged: &Path, parallel: bool) -> Result<(), Response> {
    let name = target
        .file_name()
        .and_then(|name| name.to_str())
        .unwrap_or_default();
    if name.to_ascii_lowercase().ends_with(".zip") {
        let parent = target
            .parent()
            .ok_or_else(|| internal("Upload directory not found"))?;
        let source = if parallel { staged } else { data };
        let file = fs::File::open(source).map_err(|_| internal("Unable to extract archive"))?;
        return extract_zip(parent, file).map_err(|_| internal("Unable to extract archive"));
    }
    if !parallel {
        let source = fs::File::open(data).map_err(|_| internal("Upload is incomplete"))?;
        let mut output =
            fs::File::create(staged).map_err(|_| internal("Unable to store upload"))?;
        let mut source = source;
        std::io::copy(&mut source, &mut output).map_err(|_| internal("Unable to store upload"))?;
        output
            .sync_all()
            .map_err(|_| internal("Unable to store upload"))?;
    }
    move_replace(staged, target).map_err(|_| internal("Unable to store upload"))
}

fn write_synced(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    let mut file = fs::File::create(path)?;
    file.write_all(bytes)?;
    file.sync_all()
}

fn move_replace(source: &Path, target: &Path) -> std::io::Result<()> {
    match fs::rename(source, target) {
        Ok(()) => Ok(()),
        Err(error) => {
            if target.is_file() {
                fs::remove_file(target)?;
                fs::rename(source, target)
            } else {
                Err(error)
            }
        }
    }
}

fn truncate_file(path: &Path, length: u64) -> std::io::Result<()> {
    let mut file = OpenOptions::new().write(true).open(path)?;
    file.seek(SeekFrom::Start(0))?;
    file.set_len(length)
}

fn temp_path(directory: &Path, prefix: &str) -> PathBuf {
    static COUNTER: AtomicU64 = AtomicU64::new(0);
    let count = COUNTER.fetch_add(1, Ordering::Relaxed);
    directory.join(format!("{prefix}{}-{count}.tmp", std::process::id()))
}

fn sha256_hex(bytes: &[u8]) -> String {
    let mut hasher = Sha256::new();
    hasher.update(bytes);
    hex(&hasher.finalize())
}

fn hex(bytes: &[u8]) -> String {
    const DIGITS: &[u8; 16] = b"0123456789abcdef";
    let mut out = String::with_capacity(bytes.len() * 2);
    for &byte in bytes {
        out.push(char::from(DIGITS[usize::from(byte >> 4)]));
        out.push(char::from(DIGITS[usize::from(byte & 0x0f)]));
    }
    out
}

fn uuid_v4() -> String {
    static COUNTER: AtomicU64 = AtomicU64::new(0);
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |duration| duration.as_nanos());
    let count = COUNTER.fetch_add(1, Ordering::Relaxed);
    let mut hasher = Sha256::new();
    hasher.update(nanos.to_le_bytes());
    hasher.update(std::process::id().to_le_bytes());
    hasher.update(count.to_le_bytes());
    let mut bytes = [0_u8; 16];
    bytes.copy_from_slice(&hasher.finalize()[..16]);
    bytes[6] = (bytes[6] & 0x0f) | 0x40;
    bytes[8] = (bytes[8] & 0x3f) | 0x80;
    format!(
        "{}-{}-{}-{}-{}",
        hex(&bytes[0..4]),
        hex(&bytes[4..6]),
        hex(&bytes[6..8]),
        hex(&bytes[8..10]),
        hex(&bytes[10..16])
    )
}

fn now_millis() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |duration| {
            u64::try_from(duration.as_millis()).unwrap_or(u64::MAX)
        })
}

fn modified_millis(metadata: &fs::Metadata) -> u64 {
    metadata
        .modified()
        .ok()
        .and_then(|time| time.duration_since(UNIX_EPOCH).ok())
        .map_or(0, |duration| {
            u64::try_from(duration.as_millis()).unwrap_or(u64::MAX)
        })
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, reason = "测试断言用 unwrap 失败即失败")]

    use super::*;

    const BOUNDARY: &str = "----pholix-upload";
    const ID: &str = "0123456789abcdef0123456789abcdef";

    fn temp_dir(name: &str) -> PathBuf {
        static COUNTER: AtomicU64 = AtomicU64::new(0);
        let index = COUNTER.fetch_add(1, Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!(
            "pholix-upload-{name}-{}-{index}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn service(name: &str) -> (UploadService, PathBuf, PathBuf) {
        let base = temp_dir(name);
        let root = base.join("root");
        let storage = base.join("storage");
        fs::create_dir_all(&root).unwrap();
        (
            UploadService::new(root.clone(), storage.clone()),
            root,
            storage,
        )
    }

    fn multipart(fields: &[(&str, &str)], chunk: Option<&[u8]>) -> Vec<u8> {
        let mut body = Vec::new();
        for (name, value) in fields {
            body.extend_from_slice(format!("--{BOUNDARY}\r\n").as_bytes());
            body.extend_from_slice(
                format!("Content-Disposition: form-data; name=\"{name}\"\r\n\r\n").as_bytes(),
            );
            body.extend_from_slice(value.as_bytes());
            body.extend_from_slice(b"\r\n");
        }
        if let Some(data) = chunk {
            body.extend_from_slice(format!("--{BOUNDARY}\r\n").as_bytes());
            body.extend_from_slice(
                b"Content-Disposition: form-data; name=\"chunk\"; filename=\"chunk\"\r\nContent-Type: application/octet-stream\r\n\r\n",
            );
            body.extend_from_slice(data);
            body.extend_from_slice(b"\r\n");
        }
        body.extend_from_slice(format!("--{BOUNDARY}--\r\n").as_bytes());
        body
    }

    fn post(path: &str, fields: &[(&str, &str)], chunk: Option<&[u8]>) -> Request {
        let mut headers = BTreeMap::new();
        headers.insert(
            "content-type".to_owned(),
            format!("multipart/form-data; boundary={BOUNDARY}"),
        );
        Request {
            method: "POST".to_owned(),
            path: path.to_owned(),
            query: BTreeMap::new(),
            headers,
            body: multipart(fields, chunk),
            remote: None,
        }
    }

    fn json(response: Response) -> serde_json::Value {
        assert_eq!(
            response.status,
            200,
            "{}",
            String::from_utf8_lossy(&response.body)
        );
        assert_eq!(
            response.headers.get("Cache-Control").map(String::as_str),
            Some("no-store")
        );
        serde_json::from_slice(&response.body).unwrap()
    }

    fn start_fields<'a>(content: &'a [u8], parallel: &'a str) -> Vec<(&'a str, String)> {
        vec![
            ("id", ID.to_owned()),
            ("path", "/".to_owned()),
            ("name", "movie.bin".to_owned()),
            ("size", content.len().to_string()),
            ("sha256", sha256_hex(content)),
            ("parallel", parallel.to_owned()),
        ]
    }

    fn as_fields<'a>(pairs: &'a [(&'a str, String)]) -> Vec<(&'a str, &'a str)> {
        pairs
            .iter()
            .map(|(name, value)| (*name, value.as_str()))
            .collect()
    }

    #[test]
    fn sequential_upload_appends_chunks_and_finishes() {
        let (service, root, storage) = service("sequential");
        let content = b"hello world";
        let fields = start_fields(content, "false");
        let state = json(
            service
                .handle(&post("/upload/start", &as_fields(&fields), None))
                .unwrap(),
        );
        assert_eq!(state["offset"], 0);
        assert_eq!(state["complete"], false);
        assert_eq!(state["chunkSize"], 4 * 1024 * 1024);
        assert!(state.get("revision").is_none());

        let state = json(
            service
                .handle(&post(
                    "/upload/chunk",
                    &[("id", ID), ("offset", "0"), ("size", "5")],
                    Some(&content[..5]),
                ))
                .unwrap(),
        );
        assert_eq!(state["offset"], 5);
        let state = json(
            service
                .handle(&post(
                    "/upload/chunk",
                    &[("id", ID), ("offset", "5"), ("size", "6")],
                    Some(&content[5..]),
                ))
                .unwrap(),
        );
        assert_eq!(state["offset"], 11);

        let state = json(
            service
                .handle(&post("/upload/finish", &[("id", ID)], None))
                .unwrap(),
        );
        assert_eq!(state["complete"], true);
        assert_eq!(state["offset"], 11);
        assert_eq!(fs::read(root.join("movie.bin")).unwrap(), content);
        assert!(!storage.join(format!("{ID}.part")).exists());
    }

    #[test]
    fn parallel_upload_tracks_chunks_and_assembles() {
        let (service, root, storage) = service("parallel");
        let content = b"abcdef";
        let fields = start_fields(content, "true");
        let state = json(
            service
                .handle(&post("/upload/start", &as_fields(&fields), None))
                .unwrap(),
        );
        let revision = state["revision"].as_str().unwrap().to_owned();
        assert_eq!(revision.len(), 36);
        assert_eq!(revision.matches('-').count(), 4);
        assert_eq!(state["threads"], 4);
        assert_eq!(state["chunks"], serde_json::json!([]));
        assert_eq!(state["offset"], 0);

        let state = json(
            service
                .handle(&post(
                    "/upload/chunk",
                    &[
                        ("id", ID),
                        ("offset", "0"),
                        ("size", "6"),
                        ("revision", &revision),
                    ],
                    Some(content),
                ))
                .unwrap(),
        );
        assert_eq!(state["chunks"], serde_json::json!([0]));
        assert_eq!(state["offset"], 6);

        let state = json(
            service
                .handle(&post(
                    "/upload/finish",
                    &[("id", ID), ("revision", &revision)],
                    None,
                ))
                .unwrap(),
        );
        assert_eq!(state["complete"], true);
        assert_eq!(state["offset"], 6);
        assert_eq!(state["chunks"], serde_json::json!([]));
        assert_eq!(fs::read(root.join("movie.bin")).unwrap(), content);
        assert!(!storage.join(format!("{ID}.part")).exists());
        let leftovers: Vec<_> = fs::read_dir(&storage)
            .unwrap()
            .flatten()
            .map(|entry| entry.file_name().to_string_lossy().into_owned())
            .filter(|name| name.contains(&revision))
            .collect();
        assert!(leftovers.is_empty(), "{leftovers:?}");
    }

    #[test]
    fn parallel_upload_rejects_revision_changes_and_chunk_changes() {
        let (service, _root, _storage) = service("parallel-validation");
        let content = b"abcdef";
        let fields = start_fields(content, "true");
        let state = json(
            service
                .handle(&post("/upload/start", &as_fields(&fields), None))
                .unwrap(),
        );
        let revision = state["revision"].as_str().unwrap().to_owned();

        let wrong_revision = service
            .handle(&post(
                "/upload/chunk",
                &[
                    ("id", ID),
                    ("offset", "0"),
                    ("size", "6"),
                    ("revision", "00000000-0000-4000-8000-000000000000"),
                ],
                Some(content),
            ))
            .unwrap();
        assert_eq!(wrong_revision.status, 400);
        assert_eq!(
            String::from_utf8_lossy(&wrong_revision.body),
            "Upload revision changed; resume the file"
        );

        let missing = service
            .handle(&post(
                "/upload/chunk",
                &[
                    ("id", ID),
                    ("offset", "0"),
                    ("size", "6"),
                    ("revision", &revision),
                ],
                None,
            ))
            .unwrap();
        assert_eq!(missing.status, 400);
        assert_eq!(
            String::from_utf8_lossy(&missing.body),
            "Missing upload chunk"
        );

        let range = service
            .handle(&post(
                "/upload/chunk",
                &[
                    ("id", ID),
                    ("offset", "1"),
                    ("size", "5"),
                    ("revision", &revision),
                ],
                Some(&content[1..]),
            ))
            .unwrap();
        assert_eq!(range.status, 400);
        assert_eq!(
            String::from_utf8_lossy(&range.body),
            "Invalid upload chunk range"
        );

        let chunk_fields = [
            ("id", ID),
            ("offset", "0"),
            ("size", "6"),
            ("revision", revision.as_str()),
        ];
        assert_eq!(
            service
                .handle(&post("/upload/chunk", &chunk_fields, Some(content)))
                .unwrap()
                .status,
            200
        );
        assert_eq!(
            service
                .handle(&post("/upload/chunk", &chunk_fields, Some(content)))
                .unwrap()
                .status,
            200
        );
        let changed = service
            .handle(&post("/upload/chunk", &chunk_fields, Some(b"ABCDEF")))
            .unwrap();
        assert_eq!(changed.status, 400);
        assert_eq!(
            String::from_utf8_lossy(&changed.body),
            "Upload chunk changed"
        );
    }

    #[test]
    fn checksum_mismatch_resets_upload_state() {
        let (service, root, _storage) = service("checksum");
        let content = b"abcdef";
        let mut fields = start_fields(content, "true");
        fields[4] = ("sha256", "0".repeat(64));
        let state = json(
            service
                .handle(&post("/upload/start", &as_fields(&fields), None))
                .unwrap(),
        );
        let revision = state["revision"].as_str().unwrap().to_owned();
        assert_eq!(
            service
                .handle(&post(
                    "/upload/chunk",
                    &[
                        ("id", ID),
                        ("offset", "0"),
                        ("size", "6"),
                        ("revision", &revision),
                    ],
                    Some(content),
                ))
                .unwrap()
                .status,
            200
        );
        let failed = service
            .handle(&post(
                "/upload/finish",
                &[("id", ID), ("revision", &revision)],
                None,
            ))
            .unwrap();
        assert_eq!(failed.status, 500);
        assert_eq!(
            String::from_utf8_lossy(&failed.body),
            "Upload checksum mismatch; resume to resend the file"
        );
        assert!(!root.join("movie.bin").exists());

        // 重新 start 保留登记信息但换新 revision，旧分块作废。
        let state = json(
            service
                .handle(&post("/upload/start", &as_fields(&fields), None))
                .unwrap(),
        );
        let next = state["revision"].as_str().unwrap().to_owned();
        assert_ne!(next, revision);
        assert_eq!(state["chunks"], serde_json::json!([]));
        assert_eq!(state["offset"], 0);

        // 顺序模式校验失败后把 .part 截断到 0。
        let id = "11111111111111111111111111111111";
        let mut fields = start_fields(content, "false");
        fields[0] = ("id", id.to_owned());
        fields[4] = ("sha256", "0".repeat(64));
        let fields = as_fields(&fields);
        assert_eq!(
            service
                .handle(&post("/upload/start", &fields, None))
                .unwrap()
                .status,
            200
        );
        assert_eq!(
            service
                .handle(&post(
                    "/upload/chunk",
                    &[("id", id), ("offset", "0"), ("size", "6")],
                    Some(content),
                ))
                .unwrap()
                .status,
            200
        );
        assert_eq!(
            service
                .handle(&post("/upload/finish", &[("id", id)], None))
                .unwrap()
                .status,
            500
        );
        let state = json(
            service
                .handle(&post("/upload/start", &fields, None))
                .unwrap(),
        );
        assert_eq!(state["offset"], 0);
    }

    #[test]
    fn start_resumes_existing_upload_and_rejects_changed_file() {
        let (service, _root, _storage) = service("resume");
        let content = b"abcdef";
        let fields = start_fields(content, "true");
        let state = json(
            service
                .handle(&post("/upload/start", &as_fields(&fields), None))
                .unwrap(),
        );
        let revision = state["revision"].as_str().unwrap().to_owned();
        assert_eq!(
            service
                .handle(&post(
                    "/upload/chunk",
                    &[
                        ("id", ID),
                        ("offset", "0"),
                        ("size", "6"),
                        ("revision", &revision),
                    ],
                    Some(content),
                ))
                .unwrap()
                .status,
            200
        );
        let resumed = json(
            service
                .handle(&post("/upload/start", &as_fields(&fields), None))
                .unwrap(),
        );
        assert_eq!(resumed["revision"], revision.as_str());
        assert_eq!(resumed["chunks"], serde_json::json!([0]));

        let mut changed = fields.clone();
        changed[2] = ("name", "other.bin".to_owned());
        let response = service
            .handle(&post("/upload/start", &as_fields(&changed), None))
            .unwrap();
        assert_eq!(response.status, 400);
        assert_eq!(
            String::from_utf8_lossy(&response.body),
            "Upload file changed"
        );
    }

    #[test]
    fn upload_validates_requests_and_paths() {
        let (service, _root, _storage) = service("validation");
        let content = b"abcdef";
        let fields = start_fields(content, "true");

        let mut get = post("/upload/start", &as_fields(&fields), None);
        get.method = "GET".to_owned();
        assert_eq!(service.handle(&get).unwrap().status, 405);

        let bad_id = service
            .handle(&post(
                "/upload/start",
                &[("id", "xyz"), ("path", "/"), ("name", "a.bin")],
                None,
            ))
            .unwrap();
        assert_eq!(bad_id.status, 400);
        assert_eq!(String::from_utf8_lossy(&bad_id.body), "Invalid upload ID");

        let expired = service
            .handle(&post("/upload/chunk", &[("id", ID)], Some(content)))
            .unwrap();
        assert_eq!(expired.status, 404);
        assert_eq!(
            String::from_utf8_lossy(&expired.body),
            "Upload expired; select the file again"
        );

        for (index, expected_status, expected_body) in [
            (1, 403, "Path outside upload directory"),
            (2, 400, "Invalid upload path"),
        ] {
            let mut bad = fields.clone();
            if index == 1 {
                bad[1] = ("path", "../".to_owned());
            } else {
                bad[2] = ("name", "sub/file.bin".to_owned());
            }
            let response = service
                .handle(&post("/upload/start", &as_fields(&bad), None))
                .unwrap();
            assert_eq!(response.status, expected_status, "{expected_body}");
            assert_eq!(String::from_utf8_lossy(&response.body), expected_body);
        }

        let mut missing_dir = fields.clone();
        missing_dir[1] = ("path", "/missing".to_owned());
        let response = service
            .handle(&post("/upload/start", &as_fields(&missing_dir), None))
            .unwrap();
        assert_eq!(response.status, 404);
        assert_eq!(
            String::from_utf8_lossy(&response.body),
            "Upload directory not found"
        );

        let mut bad_size = fields.clone();
        bad_size[3] = ("size", "abc".to_owned());
        assert_eq!(
            service
                .handle(&post("/upload/start", &as_fields(&bad_size), None))
                .unwrap()
                .status,
            400
        );
        let mut bad_hash = fields.clone();
        bad_hash[4] = ("sha256", "xyz".to_owned());
        assert_eq!(
            service
                .handle(&post("/upload/start", &as_fields(&bad_hash), None))
                .unwrap()
                .status,
            400
        );
        assert!(service.handle(&post("/upload/other", &[], None)).is_none());
    }

    #[test]
    fn zip_upload_extracts_into_target_directory() {
        let (service, root, _storage) = service("zip");
        let mut buffer = std::io::Cursor::new(Vec::new());
        {
            let mut writer = zip::ZipWriter::new(&mut buffer);
            writer
                .start_file("a.txt", zip::write::SimpleFileOptions::default())
                .unwrap();
            std::io::Write::write_all(&mut writer, b"zip content").unwrap();
            writer.finish().unwrap();
        }
        let archive = buffer.into_inner();
        let size = archive.len().to_string();
        let hash = sha256_hex(&archive);
        let fields = [
            ("id", ID),
            ("path", "/"),
            ("name", "bundle.zip"),
            ("size", size.as_str()),
            ("sha256", hash.as_str()),
            ("parallel", "true"),
        ];
        let state = json(
            service
                .handle(&post("/upload/start", &fields, None))
                .unwrap(),
        );
        let revision = state["revision"].as_str().unwrap().to_owned();
        assert_eq!(
            service
                .handle(&post(
                    "/upload/chunk",
                    &[
                        ("id", ID),
                        ("offset", "0"),
                        ("size", &size),
                        ("revision", &revision),
                    ],
                    Some(&archive),
                ))
                .unwrap()
                .status,
            200
        );
        let state = json(
            service
                .handle(&post(
                    "/upload/finish",
                    &[("id", ID), ("revision", &revision)],
                    None,
                ))
                .unwrap(),
        );
        assert_eq!(state["complete"], true);
        assert_eq!(fs::read(root.join("a.txt")).unwrap(), b"zip content");
        assert!(!root.join("bundle.zip").exists());
    }
}

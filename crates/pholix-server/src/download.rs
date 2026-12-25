//! TV `Fetch.java`：单任务后台下载（`/download/start|status|pause|resume|cancel`）。
//!
//! 下载先写入目标目录下的 `.tv-downloads/<id>.part`（目录列表会跳过它），完成后
//! 原子改名到目标文件；暂停保留 `.part`，恢复时用 `Range` 续传，取消删除 `.part`。

use std::collections::BTreeMap;
use std::fs::{self, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Instant, SystemTime, UNIX_EPOCH};

use pholix_net::http::{HttpClient, Request as HttpRequest};
use pholix_net::options::RequestOptions;

use crate::local::{
    bad_request, display_path, internal, not_found, params, validate_name, LocalService,
};
use crate::{decode, Request, Response};

const ROUTES: [&str; 5] = [
    "/download/start",
    "/download/status",
    "/download/pause",
    "/download/resume",
    "/download/cancel",
];
const TEMP_DIR: &str = ".tv-downloads";
const READ_CHUNK: usize = 64 * 1024;
/// 下载总超时；大文件靠分块持续读取，不能用默认 10 秒。
const DOWNLOAD_TIMEOUT_MS: u64 = 24 * 60 * 60 * 1000;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Phase {
    Downloading,
    Pausing,
    Paused,
    Cancelling,
    Cancelled,
    Completed,
    Failed,
}

impl Phase {
    fn as_str(self) -> &'static str {
        match self {
            Self::Downloading => "downloading",
            Self::Pausing => "pausing",
            Self::Paused => "paused",
            Self::Cancelling => "cancelling",
            Self::Cancelled => "cancelled",
            Self::Completed => "completed",
            Self::Failed => "failed",
        }
    }
}

#[derive(Debug)]
struct State {
    id: String,
    name: String,
    url: String,
    target: PathBuf,
    root: PathBuf,
    phase: Phase,
    total: i64,
    downloaded: u64,
    speed: u64,
    error: Option<String>,
    running: bool,
}

#[derive(Debug)]
struct Job {
    state: Mutex<State>,
    cancel: AtomicBool,
}

fn part_path(target: &Path, id: &str) -> PathBuf {
    target
        .parent()
        .unwrap_or_else(|| Path::new("."))
        .join(TEMP_DIR)
        .join(format!("{id}.part"))
}

/// 单任务下载管理器；与 `LocalService` 共用同一个根目录。
#[derive(Debug, Clone)]
pub struct DownloadManager {
    root: PathBuf,
    job: Arc<Mutex<Option<Arc<Job>>>>,
}

impl DownloadManager {
    #[must_use]
    pub fn new(root: impl Into<PathBuf>) -> Self {
        Self {
            root: root.into(),
            job: Arc::new(Mutex::new(None)),
        }
    }

    /// 处理 `/download/*`；其它路径返回 `None`。
    #[must_use]
    pub fn handle(&self, request: &Request) -> Option<Response> {
        let path = request.path.as_str();
        if !ROUTES.contains(&path) {
            return None;
        }
        Some(self.dispatch(request))
    }

    fn dispatch(&self, request: &Request) -> Response {
        if !request.method.eq_ignore_ascii_case("POST") {
            return Response::text(405, "text/plain; charset=utf-8", "POST required");
        }
        let params = params(request);
        let outcome = match request.path.as_str() {
            "/download/start" => self.start(&params),
            "/download/status" => self.status(&params),
            "/download/pause" => self.pause(&params),
            "/download/resume" => self.resume(&params),
            "/download/cancel" => self.cancel(&params),
            _ => return not_found("Download not found"),
        };
        match outcome {
            Ok(body) => {
                let mut response = Response::text(200, "application/json", body);
                response
                    .headers
                    .insert("Cache-Control".to_owned(), "no-store".to_owned());
                response
            }
            Err(response) => response,
        }
    }

    fn current(&self) -> Option<Arc<Job>> {
        self.job
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .clone()
    }

    fn start(&self, params: &BTreeMap<String, String>) -> Result<String, Response> {
        let mut slot = self
            .job
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if let Some(job) = slot.as_ref() {
            let running = job
                .state
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .running;
            if running {
                return Err(Response::text(
                    409,
                    "text/plain; charset=utf-8",
                    "A download is already in progress",
                ));
            }
        }
        let url = params
            .get("url")
            .map(|url| url.trim())
            .filter(|url| !url.is_empty())
            .ok_or_else(|| bad_request("Missing download URL"))?;
        if !valid_url(url) {
            return Err(bad_request("Invalid download URL"));
        }
        let path = params
            .get("path")
            .ok_or_else(|| bad_request("Missing path"))?;
        let local = LocalService::new(&self.root);
        let directory = local.resolve_existing_dir(path)?;
        let name = params
            .get("name")
            .map(|name| name.trim())
            .filter(|name| !name.is_empty())
            .map_or_else(|| default_name(url), str::to_owned);
        validate_name(&name)?;
        let target = directory.join(&name);
        if target.is_dir() {
            return Err(bad_request("File name refers to a directory"));
        }
        let root = local.canonical_root()?;
        let job = Arc::new(Job {
            state: Mutex::new(State {
                id: next_id(),
                name,
                url: url.to_owned(),
                target,
                root,
                phase: Phase::Downloading,
                total: -1,
                downloaded: 0,
                speed: 0,
                error: None,
                running: true,
            }),
            cancel: AtomicBool::new(false),
        });
        let body = job_json(&job)?;
        *slot = Some(Arc::clone(&job));
        drop(slot);
        spawn_worker(job);
        Ok(body)
    }

    fn status(&self, params: &BTreeMap<String, String>) -> Result<String, Response> {
        let job = self
            .current()
            .ok_or_else(|| not_found("Download not found"))?;
        if let Some(id) = params.get("id") {
            check_id(&job, Some(id))?;
        }
        job_json(&job)
    }

    fn pause(&self, params: &BTreeMap<String, String>) -> Result<String, Response> {
        let job = self
            .current()
            .ok_or_else(|| not_found("Download not found"))?;
        check_id(&job, params.get("id"))?;
        let mut state = job
            .state
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if state.running {
            state.phase = Phase::Pausing;
            job.cancel.store(true, Ordering::Relaxed);
        }
        drop(state);
        job_json(&job)
    }

    fn cancel(&self, params: &BTreeMap<String, String>) -> Result<String, Response> {
        let job = self
            .current()
            .ok_or_else(|| not_found("Download not found"))?;
        check_id(&job, params.get("id"))?;
        let mut state = job
            .state
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if state.running {
            state.phase = Phase::Cancelling;
            job.cancel.store(true, Ordering::Relaxed);
        } else {
            state.phase = Phase::Cancelled;
            state.error = None;
            let _ = fs::remove_file(part_path(&state.target, &state.id));
        }
        drop(state);
        job_json(&job)
    }

    fn resume(&self, params: &BTreeMap<String, String>) -> Result<String, Response> {
        let job = self
            .current()
            .ok_or_else(|| not_found("Download not found"))?;
        check_id(&job, params.get("id"))?;
        let restart = {
            let mut state = job
                .state
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            if !state.running && matches!(state.phase, Phase::Paused | Phase::Failed) {
                state.phase = Phase::Downloading;
                state.error = None;
                state.speed = 0;
                state.running = true;
                job.cancel.store(false, Ordering::Relaxed);
                true
            } else {
                false
            }
        };
        if restart {
            spawn_worker(Arc::clone(&job));
        }
        job_json(&job)
    }
}

fn check_id(job: &Job, id: Option<&String>) -> Result<(), Response> {
    let state = job
        .state
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    match id {
        Some(id) if *id == state.id => Ok(()),
        _ => Err(Response::text(
            409,
            "text/plain; charset=utf-8",
            "Download changed",
        )),
    }
}

fn job_json(job: &Job) -> Result<String, Response> {
    let state = job
        .state
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    let path = state
        .target
        .parent()
        .map_or_else(String::new, |parent| display_path(parent, &state.root));
    let body = serde_json::json!({
        "id": state.id,
        "name": state.name,
        "path": path,
        "state": state.phase.as_str(),
        "total": state.total,
        "downloaded": state.downloaded,
        "speed": state.speed,
        "error": state.error,
    });
    serde_json::to_string(&body).map_err(|_| internal("Unable to encode download state"))
}

fn spawn_worker(job: Arc<Job>) {
    let _ = std::thread::Builder::new()
        .name("pholix-download".to_owned())
        .spawn(move || run(&job));
}

fn run(job: &Arc<Job>) {
    let (url, target, id) = {
        let state = job
            .state
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        (state.url.clone(), state.target.clone(), state.id.clone())
    };
    let part = part_path(&target, &id);
    if let Some(parent) = part.parent() {
        if let Err(error) = fs::create_dir_all(parent) {
            fail(job, format!("Unable to create download directory: {error}"));
            return;
        }
    }
    let existing = fs::metadata(&part).map_or(0, |metadata| metadata.len());
    let mut options = RequestOptions {
        timeout_ms: DOWNLOAD_TIMEOUT_MS,
        ..RequestOptions::default()
    };
    if existing > 0 {
        options
            .headers
            .insert("Range".to_owned(), format!("bytes={existing}-"));
    }
    let client = match HttpClient::new(&pholix_net::http::ClientConfig::default()) {
        Ok(client) => client,
        Err(error) => {
            fail(job, error.to_string());
            return;
        }
    };
    let mut stream = match client.open_stream(&HttpRequest { url, options }) {
        Ok(stream) => stream,
        Err(error) => {
            if job.cancel.load(Ordering::Relaxed) {
                finish_stopped(job, &part);
            } else {
                fail(job, error.to_string());
            }
            return;
        }
    };
    if job.cancel.load(Ordering::Relaxed) {
        finish_stopped(job, &part);
        return;
    }
    let (mut file, mut downloaded, total) = match stream.status {
        206 => {
            let total = content_range_total(&stream.headers).map_or(-1, |total| total as i64);
            let file = OpenOptions::new().append(true).create(true).open(&part);
            match file {
                Ok(file) => (file, existing, total),
                Err(error) => {
                    fail(job, format!("Unable to open download file: {error}"));
                    return;
                }
            }
        }
        200 => {
            let total = header_value(&stream.headers, "content-length")
                .and_then(|value| value.parse::<u64>().ok())
                .map_or(-1, |total| total as i64);
            let file = OpenOptions::new()
                .write(true)
                .create(true)
                .truncate(true)
                .open(&part);
            match file {
                Ok(file) => (file, 0, total),
                Err(error) => {
                    fail(job, format!("Unable to open download file: {error}"));
                    return;
                }
            }
        }
        status => {
            fail(job, format!("HTTP status {status}"));
            return;
        }
    };
    update_progress(job, downloaded, total, 0);
    let mut buffer = vec![0_u8; READ_CHUNK];
    let mut last = Instant::now();
    let mut last_bytes = downloaded;
    loop {
        if job.cancel.load(Ordering::Relaxed) {
            drop(file);
            finish_stopped(job, &part);
            return;
        }
        match stream.read(&mut buffer) {
            Ok(0) => break,
            Ok(read) => {
                if let Err(error) = file.write_all(&buffer[..read]) {
                    drop(file);
                    fail(job, format!("Unable to write download file: {error}"));
                    return;
                }
                downloaded = downloaded.saturating_add(read as u64);
                let elapsed = last.elapsed().as_secs_f64();
                let speed = if elapsed >= 0.25 {
                    let speed = ((downloaded - last_bytes) as f64 / elapsed) as u64;
                    last = Instant::now();
                    last_bytes = downloaded;
                    speed
                } else {
                    current_speed(job)
                };
                update_progress(job, downloaded, total, speed);
            }
            Err(error) => {
                drop(file);
                if job.cancel.load(Ordering::Relaxed) {
                    finish_stopped(job, &part);
                } else {
                    fail(job, error.to_string());
                }
                return;
            }
        }
    }
    if let Err(error) = file.flush() {
        drop(file);
        fail(job, format!("Unable to flush download file: {error}"));
        return;
    }
    drop(file);
    if let Err(error) = publish(&part, &target) {
        fail(job, format!("Unable to store download: {error}"));
        return;
    }
    let mut state = job
        .state
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    state.phase = Phase::Completed;
    state.total = downloaded as i64;
    state.downloaded = downloaded;
    state.speed = 0;
    state.error = None;
    state.running = false;
}

fn publish(part: &Path, target: &Path) -> std::io::Result<()> {
    if target.exists() {
        let _ = fs::remove_file(target);
    }
    fs::rename(part, target)
}

fn finish_stopped(job: &Job, part: &Path) {
    let mut state = job
        .state
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    match state.phase {
        Phase::Cancelling => {
            let _ = fs::remove_file(part);
            state.phase = Phase::Cancelled;
        }
        _ => state.phase = Phase::Paused,
    }
    state.speed = 0;
    state.running = false;
}

fn fail(job: &Job, message: String) {
    let mut state = job
        .state
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    state.phase = Phase::Failed;
    state.error = Some(message);
    state.speed = 0;
    state.running = false;
}

fn update_progress(job: &Job, downloaded: u64, total: i64, speed: u64) {
    let mut state = job
        .state
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    state.downloaded = downloaded;
    if total >= 0 {
        state.total = total;
    }
    state.speed = speed;
}

fn current_speed(job: &Job) -> u64 {
    job.state
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .speed
}

fn header_value<'a>(headers: &'a BTreeMap<String, Vec<String>>, name: &str) -> Option<&'a str> {
    headers
        .iter()
        .find(|(key, _)| key.eq_ignore_ascii_case(name))
        .and_then(|(_, values)| values.first())
        .map(String::as_str)
}

fn content_range_total(headers: &BTreeMap<String, Vec<String>>) -> Option<u64> {
    header_value(headers, "content-range")?
        .rsplit('/')
        .next()?
        .trim()
        .parse()
        .ok()
}

fn valid_url(url: &str) -> bool {
    url.len() <= 4096
        && !url.chars().any(|ch| ch.is_whitespace() || ch.is_control())
        && (url
            .strip_prefix("http://")
            .is_some_and(|rest| !rest.is_empty())
            || url
                .strip_prefix("https://")
                .is_some_and(|rest| !rest.is_empty()))
}

fn default_name(url: &str) -> String {
    let path = url.split(['?', '#']).next().unwrap_or(url);
    let segment = path.rsplit('/').next().unwrap_or_default();
    let decoded = decode(segment);
    let name = decoded.trim();
    if name.is_empty() {
        "download".to_owned()
    } else {
        name.to_owned()
    }
}

fn next_id() -> String {
    static COUNTER: AtomicU64 = AtomicU64::new(0);
    let count = COUNTER.fetch_add(1, Ordering::Relaxed);
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |duration| duration.as_nanos() as u64);
    format!("{nanos:016x}{:08x}{count:08x}", std::process::id())
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, reason = "测试断言用 unwrap 失败即失败")]

    use std::io::Read;
    use std::net::{SocketAddr, TcpListener, TcpStream};
    use std::sync::atomic::{AtomicBool, AtomicUsize};
    use std::time::Duration;

    use super::*;

    fn temp_root(name: &str) -> PathBuf {
        static COUNTER: AtomicUsize = AtomicUsize::new(0);
        let index = COUNTER.fetch_add(1, Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!(
            "pholix-download-{name}-{}-{index}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    struct TestServer {
        addr: SocketAddr,
        stop: Arc<AtomicBool>,
        handle: Option<std::thread::JoinHandle<()>>,
    }

    impl TestServer {
        fn start(handler: impl Fn(&str, &mut TcpStream) + Send + Sync + 'static) -> Self {
            let listener = TcpListener::bind("127.0.0.1:0").unwrap();
            let addr = listener.local_addr().unwrap();
            listener.set_nonblocking(true).unwrap();
            let stop = Arc::new(AtomicBool::new(false));
            let stop_thread = Arc::clone(&stop);
            let handler = Arc::new(handler);
            let handle = std::thread::spawn(move || {
                while !stop_thread.load(Ordering::Relaxed) {
                    match listener.accept() {
                        Ok((mut stream, _)) => {
                            let handler = Arc::clone(&handler);
                            std::thread::spawn(move || {
                                let _ = stream.set_read_timeout(Some(Duration::from_secs(2)));
                                let mut head = Vec::new();
                                let mut buffer = [0_u8; 1024];
                                while !head.windows(4).any(|window| window == b"\r\n\r\n") {
                                    let Ok(read) = stream.read(&mut buffer) else {
                                        return;
                                    };
                                    if read == 0 {
                                        return;
                                    }
                                    head.extend_from_slice(&buffer[..read]);
                                }
                                let request = String::from_utf8_lossy(&head).into_owned();
                                handler(&request, &mut stream);
                            });
                        }
                        Err(error) if error.kind() == std::io::ErrorKind::WouldBlock => {
                            std::thread::sleep(Duration::from_millis(5));
                        }
                        Err(_) => break,
                    }
                }
            });
            Self {
                addr,
                stop,
                handle: Some(handle),
            }
        }
    }

    impl Drop for TestServer {
        fn drop(&mut self) {
            self.stop.store(true, Ordering::Relaxed);
            if let Some(handle) = self.handle.take() {
                let _ = handle.join();
            }
        }
    }

    fn request_range(head: &str) -> Option<usize> {
        head.lines().find_map(|line| {
            let (name, value) = line.split_once(':')?;
            if !name.eq_ignore_ascii_case("range") {
                return None;
            }
            value
                .trim()
                .strip_prefix("bytes=")?
                .trim_end_matches('-')
                .parse::<usize>()
                .ok()
        })
    }

    fn serve(head: &str, stream: &mut TcpStream, body: &[u8], chunk: usize, delay: Duration) {
        let start = request_range(head).unwrap_or(0).min(body.len());
        let slice = &body[start..];
        let header = if start > 0 {
            format!(
                "HTTP/1.1 206 Partial Content\r\nContent-Length: {}\r\nContent-Range: bytes {}-{}/{}\r\nConnection: close\r\n\r\n",
                slice.len(),
                start,
                body.len().saturating_sub(1),
                body.len()
            )
        } else {
            format!(
                "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                slice.len()
            )
        };
        if stream.write_all(header.as_bytes()).is_err() {
            return;
        }
        for piece in slice.chunks(chunk.max(1)) {
            if stream.write_all(piece).is_err() {
                return;
            }
            let _ = stream.flush();
            if !delay.is_zero() {
                std::thread::sleep(delay);
            }
        }
    }

    fn post(manager: &DownloadManager, path: &str, form: &[(&str, &str)]) -> Response {
        let body = form
            .iter()
            .map(|(name, value)| format!("{name}={value}"))
            .collect::<Vec<_>>()
            .join("&");
        manager
            .handle(&Request {
                method: "POST".to_owned(),
                path: path.to_owned(),
                query: BTreeMap::new(),
                headers: BTreeMap::new(),
                body: body.into_bytes(),
                remote: None,
            })
            .unwrap()
    }

    fn json(response: &Response) -> serde_json::Value {
        serde_json::from_slice(&response.body).unwrap()
    }

    /// 轮询到指定状态。用**截止时间**而不是固定次数：整套测试并行跑时 CPU 被抢，
    /// 固定 2 秒上限会把「慢」误判成「失败」（本测试曾因此偶发失败）。
    fn wait_state(manager: &DownloadManager, id: &str, wanted: &str) -> serde_json::Value {
        wait_until(manager, id, |state| state["state"] == wanted)
            .unwrap_or_else(|| panic!("download did not reach {wanted}"))
    }

    /// 轮询到 `predicate` 成立；10 秒截止。
    fn wait_until(
        manager: &DownloadManager,
        id: &str,
        predicate: impl Fn(&serde_json::Value) -> bool,
    ) -> Option<serde_json::Value> {
        let deadline = std::time::Instant::now() + Duration::from_secs(10);
        while std::time::Instant::now() < deadline {
            let response = post(manager, "/download/status", &[("id", id)]);
            assert_eq!(response.status, 200);
            let state = json(&response);
            if predicate(&state) {
                return Some(state);
            }
            std::thread::sleep(Duration::from_millis(5));
        }
        None
    }

    #[test]
    fn downloads_a_file_and_reports_tv_state() {
        let root = temp_root("full");
        let body = b"hello world".to_vec();
        let payload = body.clone();
        let server = TestServer::start(move |head, stream| {
            serve(head, stream, &payload, payload.len(), Duration::ZERO);
        });
        let manager = DownloadManager::new(&root);
        let url = format!("http://{}/file.bin", server.addr);
        let response = post(
            &manager,
            "/download/start",
            &[("url", &url), ("path", ""), ("name", "file.bin")],
        );
        assert_eq!(
            response.status,
            200,
            "{}",
            String::from_utf8_lossy(&response.body)
        );
        let started = json(&response);
        let id = started["id"].as_str().unwrap().to_owned();
        assert_eq!(started["name"], "file.bin");
        assert_eq!(started["path"], "");
        assert_eq!(started["state"], "downloading");
        let state = wait_state(&manager, &id, "completed");
        assert_eq!(state["total"], 11);
        assert_eq!(state["downloaded"], 11);
        assert_eq!(state["speed"], 0);
        assert!(state["error"].is_null());
        assert_eq!(fs::read(root.join("file.bin")).unwrap(), body);

        let wrong = post(&manager, "/download/status", &[("id", "wrong")]);
        assert_eq!(wrong.status, 409);
        let no_id = post(&manager, "/download/status", &[]);
        assert_eq!(no_id.status, 200);
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn pauses_resumes_and_cancels_with_partial_files() {
        let root = temp_root("pause");
        let body: Vec<u8> = (0..64 * 1024).map(|index| (index % 251) as u8).collect();
        let payload = body.clone();
        let server = TestServer::start(move |head, stream| {
            // 每块 50 ms：32 块约 1.6 s，暂停/取消请求必然落在传输中途。用 10 ms 时
            // 传输 320 ms 就结束了，并行跑满 CPU 时会先在暂停请求到达前完成，表现为偶发失败。
            serve(head, stream, &payload, 2048, Duration::from_millis(50));
        });
        let manager = DownloadManager::new(&root);
        let url = format!("http://{}/big.bin", server.addr);
        let response = post(
            &manager,
            "/download/start",
            &[("url", &url), ("path", ""), ("name", "big.bin")],
        );
        assert_eq!(response.status, 200);
        let id = json(&response)["id"].as_str().unwrap().to_owned();

        let conflict = post(
            &manager,
            "/download/start",
            &[("url", &url), ("path", ""), ("name", "other.bin")],
        );
        assert_eq!(conflict.status, 409);

        assert!(
            wait_until(&manager, &id, |state| state["downloaded"]
                .as_u64()
                .unwrap_or(0)
                >= 2048)
            .is_some(),
            "download should make progress before pause"
        );

        let paused = post(&manager, "/download/pause", &[("id", &id)]);
        assert_eq!(paused.status, 200);
        let state = wait_state(&manager, &id, "paused");
        assert!(state["downloaded"].as_u64().unwrap_or(0) >= 2048);
        let wrong_pause = post(&manager, "/download/pause", &[("id", "wrong")]);
        assert_eq!(wrong_pause.status, 409);
        let wrong_resume = post(&manager, "/download/resume", &[("id", "wrong")]);
        assert_eq!(wrong_resume.status, 409);

        let resumed = post(&manager, "/download/resume", &[("id", &id)]);
        assert_eq!(resumed.status, 200);
        let state = wait_state(&manager, &id, "completed");
        assert_eq!(state["total"], body.len() as u64);
        assert_eq!(state["downloaded"], body.len() as u64);
        assert_eq!(fs::read(root.join("big.bin")).unwrap(), body);
        assert!(!root.join(TEMP_DIR).join(format!("{id}.part")).exists());

        let cancel_body = vec![7_u8; 64 * 1024];
        let cancel_payload = cancel_body.clone();
        let cancel_server = TestServer::start(move |head, stream| {
            serve(
                head,
                stream,
                &cancel_payload,
                2048,
                Duration::from_millis(50),
            );
        });
        let cancel_url = format!("http://{}/cancel.bin", cancel_server.addr);
        let response = post(
            &manager,
            "/download/start",
            &[("url", &cancel_url), ("path", ""), ("name", "cancel.bin")],
        );
        assert_eq!(response.status, 200);
        let cancel_id = json(&response)["id"].as_str().unwrap().to_owned();
        assert!(
            wait_until(&manager, &cancel_id, |state| state["downloaded"]
                .as_u64()
                .unwrap_or(0)
                >= 2048)
            .is_some(),
            "cancel 前也要先有进展，否则这条用例证明不了「取消保留已下载部分」"
        );
        let cancelled = post(&manager, "/download/cancel", &[("id", &cancel_id)]);
        assert_eq!(cancelled.status, 200);
        wait_state(&manager, &cancel_id, "cancelled");
        assert!(!root.join("cancel.bin").exists());
        assert!(!root
            .join(TEMP_DIR)
            .join(format!("{cancel_id}.part"))
            .exists());
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn validates_routes_parameters_and_failures() {
        let root = temp_root("errors");
        let manager = DownloadManager::new(&root);
        let get = Request {
            method: "GET".to_owned(),
            path: "/download/status".to_owned(),
            query: BTreeMap::new(),
            headers: BTreeMap::new(),
            body: Vec::new(),
            remote: None,
        };
        assert_eq!(manager.handle(&get).unwrap().status, 405);
        assert_eq!(post(&manager, "/download/status", &[]).status, 404);
        assert_eq!(
            post(&manager, "/download/start", &[("path", "")]).status,
            400
        );
        assert_eq!(
            post(
                &manager,
                "/download/start",
                &[("url", "ftp://example/a"), ("path", "")],
            )
            .status,
            400
        );
        assert_eq!(
            post(
                &manager,
                "/download/start",
                &[("url", "http://127.0.0.1:1/a"), ("name", "a")],
            )
            .status,
            400
        );
        assert_eq!(
            post(
                &manager,
                "/download/start",
                &[("url", "http://127.0.0.1:1/a"), ("path", "missing")],
            )
            .status,
            404
        );
        assert_eq!(
            post(
                &manager,
                "/download/start",
                &[
                    ("url", "http://127.0.0.1:1/a"),
                    ("path", ""),
                    ("name", "../a"),
                ],
            )
            .status,
            400
        );
        fs::create_dir(root.join("folder")).unwrap();
        assert_eq!(
            post(
                &manager,
                "/download/start",
                &[
                    ("url", "http://127.0.0.1:1/a"),
                    ("path", ""),
                    ("name", "folder"),
                ],
            )
            .status,
            400
        );

        let server = TestServer::start(|head, stream| {
            let _ = stream.write_all(
                b"HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\nConnection: close\r\n\r\n",
            );
            let _ = head;
        });
        let url = format!("http://{}/missing.bin", server.addr);
        let response = post(&manager, "/download/start", &[("url", &url), ("path", "")]);
        assert_eq!(response.status, 200);
        let id = json(&response)["id"].as_str().unwrap().to_owned();
        let state = wait_state(&manager, &id, "failed");
        assert_eq!(state["name"], "missing.bin");
        assert!(state["error"]
            .as_str()
            .is_some_and(|error| error.contains("404")));
        let _ = fs::remove_dir_all(&root);
    }
}

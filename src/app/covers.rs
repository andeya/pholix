//! 封面流水线：按槽位排队、解码、只在可见页面落盘。

use super::*;

impl AppState {
    /// 换页后旧封面必须失效：同一序号可能指向另一部影片。
    pub(crate) fn reset_covers(&mut self) {
        self.cover_epoch = self.cover_epoch.wrapping_add(1);
        self.cover_queue.clear();
        self.cover_pending.clear();
    }
    /// 按页面顺序排队；站点请求头随任务带走。
    pub(crate) fn enqueue_cover(
        &mut self,
        slot: CoverSlot,
        pic: &str,
        headers: &std::collections::BTreeMap<String, String>,
    ) {
        if let Some(bytes) = decode_data_uri(pic) {
            self.set_cover(slot, bytes);
            return;
        }
        let converted = catalog::convert_url(pic);
        let Some((url, extra)) = cover_spec(&converted) else {
            return;
        };
        let mut headers = headers.clone();
        headers.extend(extra);
        self.cover_queue.push_back(CoverJob { slot, url, headers });
        self.start_next_cover();
    }
    /// 并发下载封面：最多 [`COVER_CONCURRENCY`] 个在途，既不让一屏海报排到十几秒，
    /// 也不让几十张图同时抢带宽。
    pub(crate) fn start_next_cover(&mut self) {
        while self.cover_pending.len() < COVER_CONCURRENCY {
            let Some(job) = self.cover_queue.pop_front() else {
                break;
            };
            if let Some(rx) = spawn_cover(job.url, job.headers, self.wake.0.clone()) {
                self.cover_pending.push((self.cover_epoch, job.slot, rx));
            }
        }
    }
    /// 列表封面从 `from` 开始排队；每条影片优先用自己来源站点的请求头。
    pub(crate) fn queue_list_covers(&mut self, from: usize) {
        let fallback_headers = self
            .current_site
            .as_ref()
            .map(|site| site.header.clone())
            .unwrap_or_default();
        let Some(list) = self.list.as_ref() else {
            return;
        };
        let jobs: Vec<(usize, String, std::collections::BTreeMap<String, String>)> = list
            .items()
            .iter()
            .enumerate()
            .skip(from)
            .map(|(index, vod)| {
                let headers = list.origin(index).map_or_else(
                    || fallback_headers.clone(),
                    |origin| origin.site.header.clone(),
                );
                (index, vod.vod_pic.clone(), headers)
            })
            .collect();
        for (index, pic, headers) in jobs {
            self.enqueue_cover(CoverSlot::List(index), &pic, &headers);
        }
    }
    /// 首页壁纸：只认 http(s) 与 data URI，与封面共用串行下载队列。
    pub(crate) fn queue_wall(&mut self, wallpaper: &str) {
        if wallpaper.trim().is_empty() {
            return;
        }
        self.enqueue_cover(
            CoverSlot::Wall,
            wallpaper,
            &std::collections::BTreeMap::new(),
        );
    }
    /// 当前直播分组的台标入队；换组时先 `reset_covers` 丢弃旧结果。
    pub(crate) fn queue_live_covers(&mut self) {
        let Some(live) = self.live.as_ref() else {
            return;
        };
        let logos: Vec<String> = live
            .channels()
            .iter()
            .map(|channel| channel.logo.clone())
            .collect();
        for (index, logo) in logos.iter().enumerate() {
            self.enqueue_cover(
                CoverSlot::Live(index),
                logo,
                &std::collections::BTreeMap::new(),
            );
        }
    }
    /// 搜索结果封面入队：按片名去重（已有封面或在途的不再排）。
    pub(crate) fn queue_search_covers(&mut self, hits: &[SearchHit]) {
        for hit in hits {
            let pic = hit.vod.vod_pic.clone();
            if pic.trim().is_empty() {
                continue;
            }
            let key = pholix_feature_search::title_key(&hit.vod.vod_name);
            if key.is_empty() {
                continue;
            }
            if self
                .search
                .as_ref()
                .is_some_and(|search| search.has_cover(&key))
            {
                continue;
            }
            let in_queue = self
                .cover_queue
                .iter()
                .any(|job| matches!(&job.slot, CoverSlot::Search(existing) if *existing == key));
            let in_flight = self.cover_pending.iter().any(
                |(_, slot, _)| matches!(slot, CoverSlot::Search(existing) if *existing == key),
            );
            if in_queue || in_flight {
                continue;
            }
            self.enqueue_cover(CoverSlot::Search(key), &pic, &hit.site.header);
        }
    }
    /// 把字节解码成 Rune 图像并放进对应页面；目标页已离开时丢弃。
    pub(crate) fn set_cover(&mut self, slot: CoverSlot, bytes: Vec<u8>) -> bool {
        if !self.cover_visible(&slot) {
            return false;
        }
        let waker: Waker = self
            .wake
            .0
            .clone()
            .unwrap_or_else(|| Arc::new(|| {}) as Waker);
        let image = rune::ImageCache::new(waker).load(bytes);
        self.store_cover(&slot, image)
    }
    /// 把解码好的海报写进扁平下标对应的（货架，列）；换批后下标对不上则丢弃。
    pub(crate) fn store_home_shelf_cover(&mut self, flat: usize, image: rune::Image) -> bool {
        let mut offset = 0;
        for (shelf, entry) in self.home_shelves.iter().enumerate() {
            if flat < offset + entry.items.len() {
                return self.home.set_shelf_cover(shelf, flat - offset, image);
            }
            offset += entry.items.len();
        }
        false
    }
    /// 只有当前页面的槽位才值得解码封面。
    pub(crate) fn cover_visible(&self, slot: &CoverSlot) -> bool {
        match slot {
            CoverSlot::Detail => self.screen == Screen::Detail,
            CoverSlot::List(_) => {
                self.screen == Screen::List
                    || (self.screen == Screen::Home && self.home.active_tab() > 0)
            }
            CoverSlot::Live(_) => self.screen == Screen::Live,
            CoverSlot::History(_) => self.screen == Screen::History,
            CoverSlot::Favorite(_) => self.screen == Screen::Favorites,
            CoverSlot::Search(_) => self.screen == Screen::Search,
            CoverSlot::HomeHistory(_) | CoverSlot::HomeShelf(_) => self.screen == Screen::Home,
            CoverSlot::Wall => true,
        }
    }
    /// 解码好的封面写进对应槽位。
    pub(crate) fn store_cover(&mut self, slot: &CoverSlot, image: rune::Image) -> bool {
        match slot {
            CoverSlot::Detail => {
                let Some(detail) = self.detail.as_mut() else {
                    return false;
                };
                detail.set_cover(image);
                true
            }
            CoverSlot::List(index) => self
                .list
                .as_mut()
                .is_some_and(|list| list.set_cover(*index, image)),
            CoverSlot::Live(index) => self
                .live
                .as_mut()
                .is_some_and(|live| live.set_cover(*index, image)),
            CoverSlot::History(index) => self
                .history_state
                .as_mut()
                .is_some_and(|history| history.set_cover(*index, image)),
            CoverSlot::Favorite(index) => self
                .favorites_state
                .as_mut()
                .is_some_and(|favorites| favorites.set_cover(*index, image)),
            CoverSlot::Search(key) => {
                let Some(search) = self.search.as_mut() else {
                    return false;
                };
                search.set_cover(key, image);
                true
            }
            CoverSlot::HomeHistory(index) => self.home.set_history_cover(*index, image),
            CoverSlot::HomeShelf(flat) => self.store_home_shelf_cover(*flat, image),
            CoverSlot::Wall => {
                self.home.set_wall(image);
                true
            }
        }
    }
}

/// 封面尾部可带 `@Headers=`/`@Cookie=`/`@Referer=`/`@User-Agent=`。
/// 只接受绝对 HTTP(S) 地址或协议相对地址；相对路径没有可用基准，直接忽略。
pub(crate) fn cover_spec(
    value: &str,
) -> Option<(String, std::collections::BTreeMap<String, String>)> {
    let value = value.trim();
    if value.is_empty() {
        return None;
    }
    let url = value.split('@').next().unwrap_or_default().trim();
    if url.is_empty() {
        return None;
    }
    let url = if let Some(rest) = url.strip_prefix("//") {
        format!("https://{rest}")
    } else if url.starts_with("http://") || url.starts_with("https://") {
        url.to_owned()
    } else {
        return None;
    };
    Some((url, cover_headers(value)))
}

/// 内嵌图片：`data:image/png;base64,…`；超过 8 MiB 或不是 base64 时忽略。
pub(crate) fn decode_data_uri(value: &str) -> Option<Vec<u8>> {
    pholix_core::data_uri::decode_image(value).map(|image| image.bytes)
}

pub(crate) fn cover_headers(value: &str) -> std::collections::BTreeMap<String, String> {
    let mut headers = std::collections::BTreeMap::new();
    if let Some(raw) = cover_param(value, "@Headers=")
        && let Ok(extra) = serde_json::from_str::<std::collections::BTreeMap<String, String>>(raw)
    {
        headers.extend(extra);
    }
    for (marker, name) in [
        ("@Cookie=", "Cookie"),
        ("@Referer=", "Referer"),
        ("@User-Agent=", "User-Agent"),
    ] {
        if let Some(raw) = cover_param(value, marker) {
            headers.insert(name.to_owned(), raw.to_owned());
        }
    }
    headers
}

pub(crate) fn cover_param<'a>(value: &'a str, marker: &str) -> Option<&'a str> {
    let rest = value.split_once(marker)?.1;
    Some(rest.split('@').next().unwrap_or_default())
}

/// 下载封面字节；站点 `header` 一并带上（不少图床校验 UA/Referer）。
#[cfg(not(target_arch = "wasm32"))]
pub(crate) fn spawn_cover(
    url: String,
    headers: std::collections::BTreeMap<String, String>,
    wake: Option<Waker>,
) -> Option<Receiver<Result<Vec<u8>, String>>> {
    let (tx, rx) = mpsc::channel();
    let cache_headers = headers.clone();
    std::thread::Builder::new()
        .name("pholix-cover".to_owned())
        .spawn(move || {
            let cached = cover_cache_slot(&url, &cache_headers)
                .and_then(|path| std::fs::read(path).ok())
                .filter(|bytes| is_image_bytes(bytes));
            let result = cached.map_or_else(
                || {
                    let result = fetch_cover_bytes(&url, headers);
                    if let Ok(bytes) = &result {
                        store_cover(&url, &cache_headers, bytes);
                    }
                    result
                },
                Ok,
            );
            let _ = tx.send(result);
            if let Some(wake) = wake {
                wake();
            }
        })
        .ok()?;
    Some(rx)
}

/// 封面并发上限：四张同时下载，首屏第一排先到。
const COVER_CONCURRENCY: usize = 4;

/// 封面缓存目录：与 JS 插件 `local` 复用 `PHOLIX_DATA_DIR`/用户数据目录。
#[cfg(not(target_arch = "wasm32"))]
pub(crate) fn cover_cache_dir() -> Option<std::path::PathBuf> {
    let root = if let Ok(path) = std::env::var("PHOLIX_DATA_DIR")
        && !path.trim().is_empty()
    {
        std::path::PathBuf::from(path)
    } else if let Ok(home) = std::env::var("HOME")
        && !home.trim().is_empty()
    {
        std::path::PathBuf::from(home).join(".local/share/pholix")
    } else {
        std::path::PathBuf::from("/data/user/0/dev.pholix.app/files")
    };
    Some(root.join("covers"))
}

/// 缓存键含请求头：同一地址在不同站点 Referer 下可能返回不同图。
#[cfg(not(target_arch = "wasm32"))]
pub(crate) fn cover_cache_name(
    url: &str,
    headers: &std::collections::BTreeMap<String, String>,
) -> String {
    pub(crate) fn feed(hash: &mut u64, bytes: &[u8]) {
        for byte in bytes {
            *hash ^= u64::from(*byte);
            *hash = hash.wrapping_mul(0x100_0000_01b3);
        }
        *hash ^= 0;
        *hash = hash.wrapping_mul(0x100_0000_01b3);
    }
    let mut hash = 0xcbf2_9ce4_8422_2325_u64;
    feed(&mut hash, url.as_bytes());
    for (name, value) in headers {
        feed(&mut hash, name.to_ascii_lowercase().as_bytes());
        feed(&mut hash, b"=");
        feed(&mut hash, value.as_bytes());
    }
    format!("{hash:016x}.img")
}

#[cfg(not(target_arch = "wasm32"))]
pub(crate) fn cover_cache_slot(
    url: &str,
    headers: &std::collections::BTreeMap<String, String>,
) -> Option<std::path::PathBuf> {
    let dir = cover_cache_dir()?;
    std::fs::create_dir_all(&dir).ok()?;
    Some(dir.join(cover_cache_name(url, headers)))
}

#[cfg(not(target_arch = "wasm32"))]
pub(crate) fn is_image_bytes(bytes: &[u8]) -> bool {
    const PNG: &[u8] = &[137, 80, 78, 71, 13, 10, 26, 10];
    bytes.starts_with(PNG)
        || bytes.starts_with(&[0xff, 0xd8, 0xff])
        || bytes.starts_with(b"GIF87a")
        || bytes.starts_with(b"GIF89a")
        || (bytes.starts_with(b"RIFF") && bytes.get(8..12) == Some(b"WEBP"))
        || bytes.starts_with(b"BM")
}

#[cfg(not(target_arch = "wasm32"))]
pub(crate) fn store_cover(
    url: &str,
    headers: &std::collections::BTreeMap<String, String>,
    bytes: &[u8],
) {
    use std::sync::atomic::{AtomicUsize, Ordering};
    if bytes.len() > 8 * 1024 * 1024 || !is_image_bytes(bytes) {
        return;
    }
    let Some(path) = cover_cache_slot(url, headers) else {
        return;
    };
    let temp = path.with_extension("part");
    if std::fs::write(&temp, bytes).is_ok() {
        let _ = std::fs::rename(&temp, &path);
    }
    static WRITES: AtomicUsize = AtomicUsize::new(0);
    if WRITES.fetch_add(1, Ordering::Relaxed).is_multiple_of(64) {
        prune_cover_cache(&path);
    }
}

/// 缓存上限 64 MiB / 512 张；按修改时间删最旧的 1/4。
#[cfg(not(target_arch = "wasm32"))]
pub(crate) fn prune_cover_cache(recent: &std::path::Path) {
    const MAX_BYTES: u64 = 64 * 1024 * 1024;
    const MAX_FILES: usize = 512;
    let Some(dir) = recent.parent() else {
        return;
    };
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    let mut files: Vec<(std::time::SystemTime, u64, std::path::PathBuf)> = entries
        .flatten()
        .filter_map(|entry| {
            let path = entry.path();
            if path.extension().and_then(|ext| ext.to_str()) != Some("img") {
                return None;
            }
            let meta = entry.metadata().ok()?;
            Some((meta.modified().ok()?, meta.len(), path))
        })
        .collect();
    let total: u64 = files.iter().map(|(_, size, _)| *size).sum();
    if files.len() <= MAX_FILES && total <= MAX_BYTES {
        return;
    }
    files.sort_by_key(|(time, _, _)| *time);
    let target = files.len() * 3 / 4;
    for (_, _, path) in files.iter().take(files.len() - target.min(files.len())) {
        let _ = std::fs::remove_file(path);
    }
}

pub(crate) fn fetch_cover_bytes(
    url: &str,
    mut headers: std::collections::BTreeMap<String, String>,
) -> Result<Vec<u8>, String> {
    const MAX_COVER_BYTES: usize = 8 * 1024 * 1024;
    let config = pholix_net::http::ClientConfig {
        user_agent: pholix_net::user_agent(),
        ..pholix_net::http::ClientConfig::default()
    };
    let client = pholix_net::http::HttpClient::new(&config)
        .map_err(|error| pholix_ui::tf!("subtitle.err_cover_request", ("error", &error)))?;
    headers
        .entry("User-Agent".to_owned())
        .or_insert_with(|| config.user_agent.clone());
    headers
        .entry("Accept".to_owned())
        .or_insert_with(|| "image/*".to_owned());
    let mut request = pholix_net::http::Request::new(url);
    request.options.headers = headers;
    let response = client
        .execute(&request)
        .map_err(|error| pholix_ui::tf!("subtitle.err_cover_request", ("error", &error)))?;
    if !response.is_success() {
        return Err(pholix_ui::tf!(
            "subtitle.err_cover_http",
            ("status", &response.status)
        ));
    }
    if response.body.len() > MAX_COVER_BYTES {
        return Err(pholix_ui::t!("subtitle.err_cover_too_large").to_owned());
    }
    Ok(response.body)
}

#[cfg(target_arch = "wasm32")]
pub(crate) fn spawn_cover(
    url: String,
    headers: std::collections::BTreeMap<String, String>,
    wake: Option<Waker>,
) -> Option<Receiver<Result<Vec<u8>, String>>> {
    let (tx, rx) = mpsc::channel();
    let result = fetch_cover_bytes(&url, headers);
    tx.send(result).ok()?;
    if let Some(wake) = wake {
        wake();
    }
    Some(rx)
}

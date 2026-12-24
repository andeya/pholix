//! 封面流水线：按槽位排队、解码、只在可见页面落盘。

use super::*;

impl AppState {
    /// 换页后旧封面必须失效：同一序号可能指向另一部影片。
    pub(crate) fn reset_covers(&mut self) {
        self.cover_epoch = self.cover_epoch.wrapping_add(1);
        self.cover_queue.clear();
        self.cover_pending = None;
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
    /// 串行下载封面：一次一个，避免一页几十张图同时抢带宽。
    pub(crate) fn start_next_cover(&mut self) {
        if self.cover_pending.is_some() {
            return;
        }
        while let Some(job) = self.cover_queue.pop_front() {
            if let Some(rx) = spawn_cover(job.url, job.headers, self.wake.0.clone()) {
                self.cover_pending = Some((self.cover_epoch, job.slot, rx));
                return;
            }
        }
    }
    /// 列表封面从 `from` 开始排队；站点请求头统一带上。
    pub(crate) fn queue_list_covers(&mut self, from: usize) {
        let headers = self
            .current_site
            .as_ref()
            .map(|site| site.header.clone())
            .unwrap_or_default();
        let Some(list) = self.list.as_ref() else {
            return;
        };
        let pics: Vec<String> = list
            .items()
            .iter()
            .skip(from)
            .map(|vod| vod.vod_pic.clone())
            .collect();
        for (offset, pic) in pics.iter().enumerate() {
            self.enqueue_cover(CoverSlot::List(from + offset), pic, &headers);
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
    /// 首页标志：与壁纸共用图片队列。
    pub(crate) fn queue_logo(&mut self, logo: &str) {
        if logo.trim().is_empty() {
            return;
        }
        self.enqueue_cover(CoverSlot::Logo, logo, &std::collections::BTreeMap::new());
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
    /// 把字节解码成 Rune 图像并放进对应页面；目标页已离开时丢弃。
    pub(crate) fn set_cover(&mut self, slot: CoverSlot, bytes: Vec<u8>) -> bool {
        if !self.cover_visible(slot) {
            return false;
        }
        let waker: Waker = self
            .wake
            .0
            .clone()
            .unwrap_or_else(|| Arc::new(|| {}) as Waker);
        let image = rune::ImageCache::new(waker).load(bytes);
        self.store_cover(slot, image)
    }
    /// 只有当前页面的槽位才值得解码封面。
    pub(crate) fn cover_visible(&self, slot: CoverSlot) -> bool {
        match slot {
            CoverSlot::Detail => self.screen == Screen::Detail,
            CoverSlot::List(_) => self.screen == Screen::List,
            CoverSlot::Live(_) => self.screen == Screen::Live,
            CoverSlot::History(_) => self.screen == Screen::History,
            CoverSlot::Favorite(_) => self.screen == Screen::Favorites,
            CoverSlot::Wall | CoverSlot::Logo => true,
        }
    }
    /// 解码好的封面写进对应槽位。
    pub(crate) fn store_cover(&mut self, slot: CoverSlot, image: rune::Image) -> bool {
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
                .is_some_and(|list| list.set_cover(index, image)),
            CoverSlot::Live(index) => self
                .live
                .as_mut()
                .is_some_and(|live| live.set_cover(index, image)),
            CoverSlot::History(index) => self
                .history_state
                .as_mut()
                .is_some_and(|history| history.set_cover(index, image)),
            CoverSlot::Favorite(index) => self
                .favorites_state
                .as_mut()
                .is_some_and(|favorites| favorites.set_cover(index, image)),
            CoverSlot::Wall => {
                self.home.set_wall(image);
                true
            }
            CoverSlot::Logo => {
                self.home.set_logo(image);
                true
            }
        }
    }
}

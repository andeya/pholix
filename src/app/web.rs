//! 内嵌网页与 WebView 解析：桥接选项、页面生命周期与解析任务。

use super::*;

impl AppState {
    /// 收下插件 `openWeb` 请求并打开登录页；同一时间只显示一个，后者覆盖前者。
    pub(crate) fn poll_web(&mut self) -> bool {
        let mut dirty = false;
        while let Ok(url) = self.web_rx.try_recv() {
            if self.screen != Screen::Web {
                self.web_back = self.screen;
            }
            self.web = Some(WebState { url });
            self.screen = Screen::Web;
            dirty = true;
        }
        dirty
    }
    /// 收下 `/spider-api /play` 的播放地址并起播。
    pub(crate) fn poll_spider_play(&mut self) -> bool {
        let mut dirty = false;
        while let Ok(url) = self.spider_rx.try_recv() {
            self.push_log(pholix_ui::tf!("log.debug_play", ("url", &url)));
            self.play_external(&url, pholix_ui::t!("app.debug_title"));
            dirty = true;
        }
        dirty
    }
    /// 密钥页按 Enter 保存后回到设置页。
    pub(crate) fn poll_keys(&mut self) -> bool {
        let Some(keys) = self.keys.as_ref() else {
            return false;
        };
        if !keys.saved() {
            return false;
        }
        let (subdl, opensubtitles, subsource, assrt) = keys.values();
        self.keys = None;
        self.settings
            .set_subtitle_keys(subdl, opensubtitles, subsource, assrt);
        save_settings(self.settings.settings());
        self.settings.set_note(pholix_ui::tf!(
            "settings.keys_saved",
            (
                "count",
                &pholix_feature_settings::key_count(&self.settings.settings())
            )
        ));
        self.screen = Screen::Settings;
        true
    }
    /// 关闭网页登录页并回到来源页面。
    pub(crate) fn close_web(&mut self) -> bool {
        if self.screen != Screen::Web {
            return false;
        }
        self.web = None;
        self.screen = self.web_back;
        true
    }
    /// 用系统默认浏览器打开当前登录页。
    pub(crate) fn open_external_web(&mut self, tx: &mut Tx) -> bool {
        let Some(url) = self.web.as_ref().map(|web| web.url.clone()) else {
            return false;
        };
        if let Err(error) = tx.open_url(&url) {
            self.set_error(pholix_ui::tf!("app.open_browser_failed", ("error", &error)));
        }
        true
    }
    /// 开网页解析：只在没有 type 1 服务、且配置里有 jxs 解析站时走到这里。
    pub(crate) fn start_web_parse(&mut self, jxs: &str, source: &str, play: &VodResult) {
        self.close_web_parse();
        match crate::webparse::WebParse::start(jxs, source) {
            Ok(job) => {
                self.web_parse = Some(job);
                self.web_parse_header = play.header.clone();
                self.apply_play_metadata(play);
            }
            Err(error) => {
                self.push_log(pholix_ui::tf!("log.error", ("message", &error.to_string())));
                self.set_error(pholix_ui::tf!(
                    "player.parse_unavailable",
                    ("reason", &error.to_string())
                ));
            }
        }
    }
    /// 每帧取一次网页解析结果：命中播放地址起播，超时关掉并提示。
    pub(crate) fn poll_web_parse(&mut self) -> bool {
        let Some(job) = self.web_parse.as_mut() else {
            return false;
        };
        if let Some(url) = job.poll() {
            let header = std::mem::take(&mut self.web_parse_header);
            self.push_log(pholix_ui::tf!("log.web_parse_hit", ("url", &url)));
            self.close_web_parse();
            self.start_player(&url, &header, false);
            return true;
        }
        if job.expired() {
            self.close_web_parse();
            self.set_error(pholix_ui::t!("player.parse_timeout"));
            return true;
        }
        false
    }
    /// 关掉网页解析（用户返回、超时或已拿到结果）。
    pub(crate) fn close_web_parse(&mut self) {
        if let Some(mut job) = self.web_parse.take() {
            job.close();
        }
        self.web_parse_header.clear();
    }
}

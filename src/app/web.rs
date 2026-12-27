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
            if let Some(mut previous) = self.web.take()
                && let Some(session) = previous.session.as_mut()
            {
                session.close();
            }
            // 有系统 WebView 后端的平台内嵌登录页；不支持的平台退回外部浏览器提示页。
            let session = crate::webparse::WebLogin::start(&url).ok();
            self.web = Some(WebState {
                url,
                session,
                note: String::new(),
            });
            self.screen = Screen::Web;
            dirty = true;
        }
        dirty
    }

    /// 每帧推进内嵌登录页：首帧后挂载 WebView；挂载失败时退回外部浏览器提示页并写明原因。
    pub(crate) fn poll_web_session(&mut self) -> bool {
        let Some(web) = self.web.as_mut() else {
            return false;
        };
        let Some(session) = web.session.as_mut() else {
            return false;
        };
        session.poll();
        if let Some(error) = session.take_error() {
            session.close();
            web.session = None;
            web.note = error;
            return true;
        }
        false
    }

    /// 登录页「完成登录」：读回 WebView 的 Cookie 写进共享 Cookie 罐；没读到就留在页面提示。
    pub(crate) fn complete_web_login(&mut self) -> bool {
        let Some(web) = self.web.as_mut() else {
            return false;
        };
        let Some(session) = web.session.as_ref() else {
            return false;
        };
        match session.cookies() {
            Ok(cookies) => {
                let saved = store_login_cookies(&web.url, &cookies);
                if saved == 0 {
                    web.note = pholix_ui::t!("app.web_no_cookies").to_owned();
                    return true;
                }
                self.push_log(pholix_ui::tf!("app.web_saved", ("count", &saved)));
                self.close_web();
                true
            }
            Err(error) => {
                web.note = pholix_ui::tf!("app.web_save_failed", ("error", &error.to_string()));
                true
            }
        }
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
        if let Some(mut web) = self.web.take()
            && let Some(session) = web.session.as_mut()
        {
            session.close();
        }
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
        if let Some(error) = job.take_error() {
            self.close_web_parse();
            self.set_error(pholix_ui::tf!(
                "player.parse_unavailable",
                ("reason", &error)
            ));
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

/// 把 WebView 读到的 Cookie 写进进程级共享 Cookie 罐，返回写入的条数。
///
/// 逐条写：`CookieJar::add_cookie_str` 解析的是单条 `Set-Cookie`，把 `a=1; b=2` 整串塞进去
/// 只会记住第一条。
pub(crate) fn store_login_cookies(url: &str, cookies: &[pholix_webview::WebViewCookie]) -> usize {
    cookies
        .iter()
        .filter(|cookie| !cookie.name.is_empty())
        .filter(|cookie| {
            pholix_net::http::add_shared_cookie(url, &format!("{}={}", cookie.name, cookie.value))
        })
        .count()
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, reason = "测试断言用 unwrap 失败即失败")]

    use super::*;

    #[test]
    fn login_cookies_are_saved_into_the_shared_jar() {
        let url = "https://login-cookie-test.example/";
        let cookies = vec![
            pholix_webview::WebViewCookie {
                name: "sid".to_owned(),
                value: "abc".to_owned(),
            },
            pholix_webview::WebViewCookie {
                name: "token".to_owned(),
                value: "t1".to_owned(),
            },
            pholix_webview::WebViewCookie {
                name: String::new(),
                value: "ignored".to_owned(),
            },
        ];
        assert_eq!(store_login_cookies(url, &cookies), 2);
        let header = pholix_net::http::shared_cookies(url);
        assert!(header.contains("sid=abc"), "{header}");
        assert!(header.contains("token=t1"), "{header}");
        assert_eq!(store_login_cookies(url, &[]), 0);
        assert_eq!(
            store_login_cookies(url, &[cookies[2].clone()]),
            0,
            "空名 Cookie 不计入保存条数"
        );
    }
}

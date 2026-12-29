//! 播放页「音轨翻译」：音频分支与预取字幕翻译。
//!
//! 端到端：取回播放地址的音频（直连或 HLS 逐段）→ 16 kHz→24 kHz 分帧 → 实时翻译会话
//! → 返回带时间的字幕行，覆盖到播放页字幕层。任务在后台线程跑，主线程只轮询结果。
//!
//! 服务按路由口径选择：优先已配置且支持实时协议的 OpenAI / Gemini / 豆包 / 自定义。

use super::*;

#[cfg(not(target_arch = "wasm32"))]
use std::sync::mpsc::Receiver;

/// 实时翻译只支持这三种输出语言。
pub(crate) const TARGET_LANGUAGES: [&str; 3] = ["en", "zh-CN", "zh-TW"];

/// 音轨翻译已产出的字幕行；`None` 表示没有可显示译文。
pub(crate) type VoiceCaptions = Vec<pholix_audio::caption::Caption>;

/// 一次音轨翻译的状态。
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum VoiceStatus {
    /// 未开始。
    Idle,
    /// 后台任务在跑。
    Running,
    /// 已产出字幕，`n` 条。
    Done(usize),
    /// 失败原因（已转成面向用户的文案）。
    Failed(String),
}

/// 播放页「音轨翻译」面板与任务状态。
#[derive(Debug)]
pub(crate) struct VoiceSubtitle {
    cursor: usize,
    status: VoiceStatus,
    language: usize,
    captions: VoiceCaptions,
    #[cfg(not(target_arch = "wasm32"))]
    pending: Option<Receiver<Result<VoiceCaptions, String>>>,
}

/// 面板行数：操作、目标语言。
pub(crate) const VOICE_ROWS: usize = 2;
pub(crate) const VOICE_ACTION_ROW: usize = 0;
pub(crate) const VOICE_LANGUAGE_ROW: usize = 1;

impl Default for VoiceSubtitle {
    fn default() -> Self {
        Self::new()
    }
}

impl VoiceSubtitle {
    #[must_use]
    pub(crate) fn new() -> Self {
        Self {
            cursor: VOICE_ACTION_ROW,
            status: VoiceStatus::Idle,
            language: 0,
            captions: VoiceCaptions::new(),
            #[cfg(not(target_arch = "wasm32"))]
            pending: None,
        }
    }

    #[must_use]
    pub(crate) fn rows(&self) -> usize {
        VOICE_ROWS
    }

    #[must_use]
    pub(crate) fn cursor(&self) -> usize {
        self.cursor
    }

    /// 上下移动光标；到边界返回 `false`（按键不消费）。
    pub(crate) fn move_by(&mut self, step: i32) -> bool {
        let next = self.cursor as i64 + i64::from(step);
        if !(0..self.rows() as i64).contains(&next) {
            return false;
        }
        self.cursor = next as usize;
        true
    }

    #[must_use]
    pub(crate) fn status(&self) -> &VoiceStatus {
        &self.status
    }

    /// 目标语言标签（`en` / `zh-CN` / `zh-TW`），实时协议按它声明输出。
    #[must_use]
    pub(crate) fn language_tag(&self) -> &'static str {
        TARGET_LANGUAGES[self.language]
    }

    /// 目标语言的展示名（界面不出现 `zh-CN` 这类语言标签码）。
    #[must_use]
    pub(crate) fn language_label(&self) -> &'static str {
        match TARGET_LANGUAGES[self.language] {
            "en" => "English",
            "zh-CN" => "简体中文",
            "zh-TW" => "繁體中文",
            other => other,
        }
    }

    /// 目标语言左右切换；循环取模，永远返回 `true`。
    pub(crate) fn cycle_language(&mut self, step: i32) -> bool {
        let len = TARGET_LANGUAGES.len() as i64;
        let next = (self.language as i64 + i64::from(step)).rem_euclid(len);
        self.language = next as usize;
        true
    }

    /// 按设置里的默认目标语言定位（找不到就用 `zh-TW`，默认值）。
    pub(crate) fn set_language(&mut self, language: &str) {
        let normalized =
            pholix_subtitle::translate::normalize_target_language(language).unwrap_or("zh-TW");
        self.language = TARGET_LANGUAGES
            .iter()
            .position(|tag| tag.eq_ignore_ascii_case(normalized))
            .unwrap_or(TARGET_LANGUAGES.len() - 1);
    }

    /// 当前应显示的音轨翻译字幕；时间按秒传入（与字幕层同一坐标系）。
    #[must_use]
    pub(crate) fn caption_at(&self, time: f64) -> Option<&str> {
        let ms = if time.is_finite() && time > 0.0 {
            (time * 1000.0).round() as u64
        } else {
            0
        };
        self.captions
            .iter()
            .find(|caption| ms >= caption.start_ms && ms < caption.end_ms.max(caption.start_ms + 1))
            .map(|caption| caption.text.as_str())
    }

    /// 起跑前的状态重置：清字幕、置进行中。
    pub(crate) fn mark_running(&mut self) {
        self.captions.clear();
        self.status = VoiceStatus::Running;
    }

    pub(crate) fn mark_idle(&mut self) {
        self.status = VoiceStatus::Idle;
        self.captions.clear();
    }

    /// 记录后台任务结果；返回值表示是否发生了变化（供 `poll` 决定是否唤醒重绘）。
    pub(crate) fn apply_result(&mut self, result: Result<VoiceCaptions, String>) -> bool {
        match result {
            Ok(captions) if !captions.is_empty() => {
                let len = captions.len();
                self.captions = captions;
                self.status = VoiceStatus::Done(len);
            }
            Ok(_) => {
                self.status = VoiceStatus::Failed(pholix_ui::t!("voice.empty").to_owned());
                self.captions.clear();
            }
            Err(error) => {
                self.status = VoiceStatus::Failed(error);
                self.captions.clear();
            }
        }
        true
    }

    #[cfg(not(target_arch = "wasm32"))]
    pub(crate) fn set_pending(&mut self, pending: Option<Receiver<Result<VoiceCaptions, String>>>) {
        self.pending = pending;
    }

    /// 取已完成的结果；没有在跑的任务时返回 `None`。浏览器端没有后台任务。
    #[cfg(target_arch = "wasm32")]
    pub(crate) fn take_result(&mut self) -> Option<Result<VoiceCaptions, String>> {
        None
    }

    /// 取已完成的结果；没有在跑的任务时返回 `None`。
    #[cfg(not(target_arch = "wasm32"))]
    pub(crate) fn take_result(&mut self) -> Option<Result<VoiceCaptions, String>> {
        let pending = self.pending.as_ref()?;
        match pending.try_recv() {
            Ok(result) => {
                self.pending = None;
                match &result {
                    Ok(captions) => self.apply_result(Ok(captions.clone())),
                    Err(error) => self.apply_result(Err(error.clone())),
                };
                Some(result)
            }
            Err(std::sync::mpsc::TryRecvError::Empty) => None,
            Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                self.pending = None;
                let error = pholix_ui::t!("voice.empty").to_owned();
                self.apply_result(Err(error.clone()));
                Some(Err(error))
            }
        }
    }
}

/// 从已配置的翻译服务挑一个支持实时协议的路由。
///
/// OpenAI / 豆包用基础语言码（`zh-CN` → `zh`），Gemini / 自定义用完整语言标签；
/// 自定义按既定规则在服务地址后追加实时路径（`http(s)` 映射到 `ws(s)`）。
#[cfg(not(target_arch = "wasm32"))]
#[must_use]
pub(crate) fn realtime_config(
    settings: &Settings,
    target_language: &str,
) -> Option<pholix_audio::realtime::Config> {
    use pholix_subtitle::translate::Service;
    let base_language = target_language.split('-').next().unwrap_or(target_language);
    for config in settings.translation_configs() {
        let key = config.key.trim();
        match config.service {
            Service::OpenAi if !key.is_empty() => {
                return Some(pholix_audio::realtime::Config::openai(key, base_language));
            }
            Service::Gemini if !key.is_empty() => {
                return Some(pholix_audio::realtime::Config::gemini(key, target_language));
            }
            Service::Doubao if !key.is_empty() => {
                return Some(pholix_audio::realtime::Config::doubao(
                    key,
                    "auto",
                    base_language,
                ));
            }
            Service::Custom => {
                let endpoint = config.endpoint.trim();
                if !endpoint.is_empty() {
                    return Some(pholix_audio::realtime::Config::custom(
                        endpoint,
                        key,
                        "",
                        target_language,
                    ));
                }
            }
            _ => {}
        }
    }
    None
}

/// 起一个后台音轨翻译任务，返回结果通道。
#[cfg(not(target_arch = "wasm32"))]
pub(crate) fn spawn_translation(
    url: String,
    headers: Vec<(String, String)>,
    config: pholix_audio::realtime::Config,
) -> Receiver<Result<VoiceCaptions, String>> {
    let (tx, rx) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let result = pholix_net::http::HttpClient::new(&pholix_net::http::ClientConfig::default())
            .map_err(|error| error.to_string())
            .and_then(|client| {
                crate::speech::translate(&client, &url, &headers, &config)
                    .map_err(|error| error.to_string())
            });
        let _ = tx.send(result);
    });
    rx
}

impl AppState {
    /// 打开播放页「音轨翻译」面板。
    pub(crate) fn open_voice_subtitle(&mut self) -> bool {
        if self.media.is_none() {
            return false;
        }
        if !matches!(self.voice.status(), VoiceStatus::Running) {
            let language = subtitle_translate_language(&self.settings.settings());
            self.voice.set_language(&language);
        }
        self.screen = Screen::VoiceSubtitle;
        true
    }

    /// 面板上下移动。
    pub(crate) fn voice_move(&mut self, step: i32) -> bool {
        self.voice.move_by(step)
    }

    /// 面板左右键：只改目标语言（运行中不再改，避免会话参数与界面不一致）。
    pub(crate) fn voice_step(&mut self, step: i32) -> bool {
        if matches!(self.voice.status(), VoiceStatus::Running) {
            return false;
        }
        if self.voice.cursor() != VOICE_LANGUAGE_ROW {
            return false;
        }
        self.voice.cycle_language(step)
    }

    /// 运行中停止；未运行时启动。返回是否消费了按键。
    pub(crate) fn voice_toggle(&mut self) -> bool {
        if matches!(self.voice.status(), VoiceStatus::Running) {
            self.stop_voice_subtitle();
            return true;
        }
        self.start_voice_subtitle()
    }

    /// 启动音轨翻译：取当前播放地址，整轨后台翻译。
    #[cfg(not(target_arch = "wasm32"))]
    pub(crate) fn start_voice_subtitle(&mut self) -> bool {
        if !playable_media_url(&self.episode_url) {
            self.voice
                .apply_result(Err(pholix_ui::t!("voice.no_source").to_owned()));
            return true;
        }
        let settings = self.settings.settings();
        let Some(config) = realtime_config(&settings, self.voice.language_tag()) else {
            self.voice
                .apply_result(Err(pholix_ui::t!("voice.no_service").to_owned()));
            return true;
        };
        if cfg!(test) {
            // 测试里不起真任务：只验证状态机把「启动」落到运行中。
            self.voice.mark_running();
            return true;
        }
        let headers: Vec<(String, String)> = self
            .media_headers
            .iter()
            .map(|(name, value)| (name.clone(), value.clone()))
            .collect();
        let pending = spawn_translation(self.episode_url.clone(), headers, config);
        self.voice.mark_running();
        self.voice.set_pending(Some(pending));
        true
    }

    #[cfg(target_arch = "wasm32")]
    pub(crate) fn start_voice_subtitle(&mut self) -> bool {
        self.voice
            .apply_result(Err(pholix_ui::t!("voice.unsupported").to_owned()));
        true
    }

    /// 停止音轨翻译：丢弃在跑的任务结果。
    pub(crate) fn stop_voice_subtitle(&mut self) {
        #[cfg(not(target_arch = "wasm32"))]
        self.voice.set_pending(None);
        self.voice.mark_idle();
    }
}

//! `settings` 页面：播放偏好开关与本地数据清理；状态落盘由宿主负责。

use pholix_ui::ListCursor;
use rune::{El, Key, KeyEvent, TextEdit, Tx, col, row, text, text_input};
use serde::{Deserialize, Serialize};

pub mod audio;

/// 跨会话保留的播放偏好。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    pub danmaku: bool,
    pub subtitle: bool,
    pub speed: f32,
    /// 长按画面的倍速：2.0–5.0，0.5 一档。
    pub speed_long_press: f32,
    /// 跳过静音：播放时越过音轨里的长静音段。
    pub skip_silence: bool,
    /// 局域网内接受 DLNA 投屏；只影响桌面宿主。
    pub cast_receive: bool,
    /// SubDL API key；空串表示不启用该站。
    pub subdl_key: String,
    /// OpenSubtitles API key；空串表示不启用该站。
    pub opensubtitles_key: String,
    /// SubSource API key；空串表示不启用该站。
    pub subsource_key: String,
    /// ASSRT API token；空串时只抓免密镜像页。
    pub assrt_token: String,
    /// 无痕播放：不写观看历史。
    pub incognito: bool,
    /// 预取下一集：点播播放 15 秒后提前解析并解码下一集首帧。
    pub preload_next: bool,
    /// 画面比例：0 适应、1 拉伸、2 裁切。
    pub scale_mode: u8,
    /// 字幕字号百分比（80/100/125/150/175）。
    pub subtitle_size: u8,
    /// 字幕距底部像素（20/32/44/60/76）。
    pub subtitle_bottom: u8,
    /// 字幕文字颜色：0 白、1 黄、2 绿、3 蓝（文字色板）。
    pub subtitle_color: u8,
    /// 字幕是否加半透明深色背景条（字幕背景开关）。
    pub subtitle_background: bool,
    /// 字幕边线样式：0 无、1 描边、2 阴影、3 描边+阴影（边线类型）。
    pub subtitle_edge: u8,
    /// 弹幕字号百分比（80/100/125/150）。
    pub danmaku_scale: u8,
    /// 弹幕不透明度百分比（40/60/80/100）。
    pub danmaku_alpha: u8,
    /// 滚动弹幕在屏秒数（4/6/8/10/12）。
    pub danmaku_seconds: u8,
    /// 显示滚动弹幕。
    pub danmaku_show_scroll: bool,
    /// 显示顶部固定弹幕。
    pub danmaku_show_top: bool,
    /// 显示底部固定弹幕。
    pub danmaku_show_bottom: bool,
    /// 弹幕边线样式：0 无、1 描边、2 阴影、3 描边+阴影（样式档位）。
    pub danmaku_edge: u8,
    /// 弹幕文字加粗。
    pub danmaku_bold: bool,
    /// 主题：0 跟随系统、1 深色、2 浅色。
    pub theme: u8,
    /// 主窗口始终置顶；只影响桌面宿主。
    pub always_on_top: bool,
    /// 上次播放音量百分比（0–100）。
    pub volume: u8,
    /// 音效预设（0 关闭、1–12 预设、13 自定义）。
    pub audio_preset: i32,
    /// 自定义频段电平（毫贝，10 段，-1200..=1200）；空表示全 0。
    pub audio_levels: Vec<i16>,
    /// 预放（毫贝，-1200..=0）。
    pub audio_preamp: i32,
    /// 对话增强百分比（0–100）。
    pub audio_dialogue: i32,
    /// 声道模式：`stereo`/`mono`/`left`/`right`（`pholix_audio::ChannelMode::name`）。
    pub audio_channel: String,
    /// 局域网网页遥控；关闭后旧地址立即拒绝命令。
    pub remote_enabled: bool,
    /// 用户填写的配置地址；空串表示按 `PHOLIX_CONFIG`/默认路径查找。
    pub config_url: String,
    /// DLNA 渲染器 UDN；空串表示首次启动时生成。
    pub dlna_uuid: String,
    /// 自定义 User-Agent；空串使用内置移动端 UA。
    pub user_agent: String,
    /// 直播切台到分组边界时跨到相邻分组（默认开）。
    pub live_across: bool,
    /// 直播播放失败时自动换下一条线路（默认开）。
    pub live_change: bool,
    /// 直播上下台方向反转（默认关）。
    pub live_invert: bool,
    /// 启动后直接进入直播页（默认关）。
    pub boot_live: bool,
    /// 加载弹幕源（默认关）：关闭时忽略插件下发的弹幕源。
    pub danmaku_load: bool,
    /// 起播时自动搜索弹幕库（默认关）。
    pub danmaku_auto: bool,
    /// 插件下发的弹幕源优先于弹幕库搜索结果（默认关）。
    pub danmaku_spider_first: bool,
    /// 弹幕库搜索地址模板；空串使用配置里的 `danmaku`。
    pub danmaku_api_url: String,
    /// 字幕站启用覆盖（`Service::key` → 是否启用）；未设置的站按默认：
    /// 免密站启用，付费站配置了有效 token 才启用。
    pub subtitle_services: std::collections::BTreeMap<String, bool>,
    /// 配置下发的字幕站密钥（大写站名 → token）；
    /// 运行时字段，不写入 `settings.json`。
    #[serde(skip)]
    pub config_subtitle_tokens: std::collections::BTreeMap<String, String>,
    /// 配置下发的字幕翻译默认分组；
    /// 运行时字段，不写入 `settings.json`。
    #[serde(skip)]
    pub config_translation: pholix_core::config::TranslationGroup,
    /// 外部字幕字体文件名（数据目录 `fonts/` 下）；空串使用内置字体。
    pub subtitle_font_file: String,
    /// 外部弹幕字体文件名（数据目录 `fonts/` 下）；空串使用内置字体。
    pub danmaku_font_file: String,
    /// 字幕翻译目标语言（MyMemory/Google 语言代码，默认 `zh-CN`）。
    pub subtitle_translate_lang: String,
    /// 字幕翻译服务覆盖配置（→ 配置）；未设置的服务按默认启用规则。
    pub translation_services: std::collections::BTreeMap<String, TranslationServiceSetting>,
    /// 字幕翻译服务优先级（列表）；空列表表示默认顺序。
    pub translation_priority: Vec<String>,
    /// 界面语言：空串跟随系统，否则为 locale id（`en`/`zh-Hans`/`zh-Hant`）。
    pub language: String,
    /// 启动时自动检查更新（默认开）。
    pub update: bool,
    /// 搜索记录（最多 9 条、新的在前）。
    pub search_records: Vec<String>,
    /// 搜索热词缓存。
    pub hot_words: Vec<String>,
    /// 搜索软键盘注音模式。
    pub search_zhuyin: bool,
    /// 历史/收藏分组：true 按月，false 按天（默认）。
    pub library_group_month: bool,
    /// 历史/收藏排序：true 倒序（最新在前，默认），false 正序。
    pub library_sort_desc: bool,
    /// 用户在「管理片源」里停用的点播源 key。
    pub disabled_sites: Vec<String>,
    /// 点播源最近一次请求结果（key → 是否可达）；未出现的源尚未探测。
    pub site_health: std::collections::BTreeMap<String, bool>,
}

/// 单个字幕翻译服务的配置（加启用开关）。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct TranslationServiceSetting {
    pub enabled: bool,
    pub endpoint: String,
    pub key: String,
    pub model: String,
}

impl Default for TranslationServiceSetting {
    fn default() -> Self {
        Self {
            enabled: true,
            endpoint: String::new(),
            key: String::new(),
            model: String::new(),
        }
    }
}

impl Settings {
    /// 记一条搜索记录：去重、置顶、最多 9 条。
    pub fn record_search(&mut self, keyword: &str) {
        let keyword = keyword.trim();
        if keyword.is_empty() {
            return;
        }
        self.search_records.retain(|item| item != keyword);
        self.search_records.insert(0, keyword.to_owned());
        self.search_records.truncate(9);
    }

    /// 字幕站生效的 API key/token：本地设置非空优先，否则回退配置下发的 token。
    #[must_use]
    pub fn subtitle_token(&self, service: pholix_subtitle::service::Service) -> &str {
        use pholix_subtitle::service::Service;
        let local = match service {
            Service::Subdl => &self.subdl_key,
            Service::OpenSubtitles => &self.opensubtitles_key,
            Service::SubSource => &self.subsource_key,
            Service::Assrt => &self.assrt_token,
            _ => "",
        };
        let local = local.trim();
        if !local.is_empty() {
            return local;
        }
        self.config_subtitle_tokens
            .get(service.config_name())
            .map_or("", String::as_str)
    }

    /// 字幕站是否启用：未单独设置时按默认。
    #[must_use]
    pub fn subtitle_service_enabled(&self, service: pholix_subtitle::service::Service) -> bool {
        self.subtitle_services
            .get(service.key())
            .copied()
            .unwrap_or_else(|| service.token_valid(self.subtitle_token(service)))
    }

    /// 字幕站是否可用：已启用且 token 有效。
    #[must_use]
    pub fn subtitle_service_ready(&self, service: pholix_subtitle::service::Service) -> bool {
        self.subtitle_service_enabled(service) && service.token_valid(self.subtitle_token(service))
    }

    /// 记录字幕站启用开关。
    pub fn set_subtitle_service(
        &mut self,
        service: pholix_subtitle::service::Service,
        enabled: bool,
    ) {
        self.subtitle_services
            .insert(service.key().to_owned(), enabled);
    }

    /// 翻译服务当前配置：本地设置优先，缺失连接时回退配置 `service.translation`。
    #[must_use]
    pub fn translation_setting(
        &self,
        service: pholix_subtitle::translate::Service,
    ) -> TranslationServiceSetting {
        use pholix_subtitle::translate::{Config, Service};
        let saved = self.translation_services.get(service.name());
        let provider = (service != Service::Custom)
            .then(|| self.config_translation.providers.get(service.name()))
            .flatten();
        let local = Config::new(
            service,
            saved.map_or("", |setting| setting.endpoint.as_str()),
            saved.map_or("", |setting| setting.key.as_str()),
            saved.map_or("", |setting| setting.model.as_str()),
        );
        let config = match provider {
            Some(provider) => {
                let config_endpoint = if service == Service::Cloudflare {
                    provider.account_id.as_str()
                } else {
                    provider.endpoint.as_str()
                };
                let model = if local.model.is_empty() {
                    provider.model.as_str()
                } else {
                    local.model.as_str()
                };
                if local.endpoint.is_empty() && local.key.is_empty() {
                    Config::new(service, config_endpoint, &provider.key, model)
                } else if config_endpoint.is_empty() {
                    Config::new(service, &local.endpoint, &local.key, model)
                } else {
                    local
                }
            }
            None => local,
        };
        let enabled = saved.map_or_else(
            || match provider {
                Some(provider) if service.has_key() => {
                    !provider.key.is_empty()
                        || (service == Service::OpenAi && !provider.endpoint.is_empty())
                }
                _ => default_translation_enabled(service, "", ""),
            },
            |setting| setting.enabled,
        );
        TranslationServiceSetting {
            enabled,
            endpoint: config.endpoint,
            key: config.key,
            model: config.model,
        }
    }

    /// 翻译服务是否启用。
    #[must_use]
    pub fn translation_service_enabled(
        &self,
        service: pholix_subtitle::translate::Service,
    ) -> bool {
        self.translation_setting(service).enabled
    }

    /// 按当前配置构造翻译请求参数（已按服务能力裁剪）。
    #[must_use]
    pub fn translation_config(
        &self,
        service: pholix_subtitle::translate::Service,
    ) -> pholix_subtitle::translate::Config {
        let setting = self.translation_setting(service);
        pholix_subtitle::translate::Config::new(
            service,
            &setting.endpoint,
            &setting.key,
            &setting.model,
        )
    }

    /// 翻译服务是否可用：已启用、配置合法；ChatGPT 账号登录尚未支持。
    #[must_use]
    pub fn translation_service_ready(&self, service: pholix_subtitle::translate::Service) -> bool {
        if service == pholix_subtitle::translate::Service::ChatGpt {
            return false;
        }
        self.translation_service_enabled(service)
            && self.translation_config(service).validate().is_none()
    }

    /// 已配置的翻译服务优先级（解析，忽略未知项与重复项）。
    ///
    /// 本地优先级非空且配置未强制顺序时用本地；否则回退配置 `priority`，
    /// 配置里配置了 Custom 端点且优先级未含 Custom 时追加 Custom。
    #[must_use]
    pub fn translation_priority_services(&self) -> Vec<pholix_subtitle::translate::Service> {
        use pholix_subtitle::translate::Service;
        let configured_endpoint = self
            .config_translation
            .providers
            .get(Service::Custom.name())
            .is_some_and(|provider| !provider.endpoint.is_empty());
        let configured_order = configured_endpoint && !self.config_translation.priority.is_empty();
        let names: Vec<&str> = if !self.translation_priority.is_empty() && !configured_order {
            self.translation_priority
                .iter()
                .map(String::as_str)
                .collect()
        } else {
            let mut names: Vec<&str> = self
                .config_translation
                .priority
                .iter()
                .map(String::as_str)
                .collect();
            if configured_endpoint && !names.contains(&Service::Custom.name()) {
                names.push(Service::Custom.name());
            }
            names
        };
        let mut services = Vec::new();
        for name in names {
            if let Some(service) = Service::from_name(name.trim())
                && !services.contains(&service)
            {
                services.push(service);
            }
        }
        services
    }

    /// 翻译服务展示/调度顺序：已配置优先级在前，其余按枚举顺序。
    #[must_use]
    pub fn translation_service_order(&self) -> Vec<pholix_subtitle::translate::Service> {
        let mut order = self.translation_priority_services();
        for service in pholix_subtitle::translate::Service::ALL {
            if !order.contains(&service) {
                order.push(service);
            }
        }
        order
    }

    /// 记录翻译服务优先级顺序。
    pub fn set_translation_priority(&mut self, services: &[pholix_subtitle::translate::Service]) {
        self.translation_priority = services
            .iter()
            .map(|service| service.name().to_owned())
            .collect();
    }

    /// 把服务在展示顺序中上移/下移一位（`delta` 为 -1/+1），记录完整顺序；
    /// 越界或位置不变时返回 `false`。
    pub fn move_translation_service(
        &mut self,
        service: pholix_subtitle::translate::Service,
        delta: isize,
    ) -> bool {
        let mut order = self.translation_service_order();
        let Some(from) = order.iter().position(|candidate| *candidate == service) else {
            return false;
        };
        let Some(to) = from.checked_add_signed(delta) else {
            return false;
        };
        if to == from || to >= order.len() {
            return false;
        }
        let moved = order.remove(from);
        order.insert(to, moved);
        self.set_translation_priority(&order);
        true
    }

    /// 按测速结果重排：测速成功的可用服务按耗时升序在前，其余保持当前顺序。
    /// 没有成功测速的服务时返回 `false`（不修改优先级）。
    pub fn apply_translation_probe_order(
        &mut self,
        timings: &[(pholix_subtitle::translate::Service, u64)],
    ) -> bool {
        let mut ranked: Vec<_> = timings
            .iter()
            .filter(|(service, elapsed)| *elapsed > 0 && self.translation_service_ready(*service))
            .map(|(service, elapsed)| (*service, *elapsed))
            .collect();
        ranked.sort_by_key(|(_, elapsed)| *elapsed);
        if ranked.is_empty() {
            return false;
        }
        let mut order: Vec<_> = ranked.into_iter().map(|(service, _)| service).collect();
        for service in self.translation_service_order() {
            if !order.contains(&service) {
                order.push(service);
            }
        }
        self.set_translation_priority(&order);
        true
    }

    /// 播放页翻译按优先级使用：已配置的优先级在前，其余按 AI 服务优先、Google、Index、MyMemory。
    #[must_use]
    pub fn translation_configs(&self) -> Vec<pholix_subtitle::translate::Config> {
        let priority = self.translation_priority_services();
        let mut services: Vec<_> = pholix_subtitle::translate::Service::ALL
            .into_iter()
            .filter(|service| self.translation_service_ready(*service))
            .collect();
        services.sort_by_key(|service| {
            (
                priority
                    .iter()
                    .position(|candidate| candidate == service)
                    .unwrap_or(usize::MAX),
                translation_priority(*service),
            )
        });
        services
            .into_iter()
            .map(|service| self.translation_config(service).with_resolved_model())
            .collect()
    }

    /// 记录翻译服务启用开关；保留已保存的地址、密钥与模型。
    pub fn set_translation_enabled(
        &mut self,
        service: pholix_subtitle::translate::Service,
        enabled: bool,
    ) {
        let mut setting = self.translation_setting(service);
        setting.enabled = enabled;
        self.translation_services
            .insert(service.name().to_owned(), setting);
    }

    /// 保存翻译服务配置；首次保存时按既定规则决定启用状态，已有配置保留原开关。
    pub fn save_translation_setting(
        &mut self,
        service: pholix_subtitle::translate::Service,
        endpoint: &str,
        key: &str,
        model: &str,
    ) {
        let enabled = self.translation_services.get(service.name()).map_or_else(
            || default_translation_enabled(service, key, endpoint),
            |setting| setting.enabled,
        );
        let config = pholix_subtitle::translate::Config::new(service, endpoint, key, model);
        self.translation_services.insert(
            service.name().to_owned(),
            TranslationServiceSetting {
                enabled,
                endpoint: config.endpoint,
                key: config.key,
                model: config.model,
            },
        );
    }
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            danmaku: true,
            subtitle: true,
            speed: 1.0,
            speed_long_press: 2.0,
            skip_silence: false,
            cast_receive: false,
            subdl_key: String::new(),
            opensubtitles_key: String::new(),
            subsource_key: String::new(),
            assrt_token: String::new(),
            incognito: false,
            preload_next: false,
            scale_mode: 0,
            subtitle_size: 100,
            subtitle_bottom: 44,
            subtitle_color: 0,
            subtitle_background: false,
            subtitle_edge: 1,
            danmaku_scale: 100,
            danmaku_alpha: 100,
            danmaku_seconds: 8,
            danmaku_show_scroll: true,
            danmaku_show_top: true,
            danmaku_show_bottom: true,
            danmaku_edge: 1,
            danmaku_bold: false,
            theme: 0,
            always_on_top: false,
            volume: 100,
            audio_preset: 0,
            audio_levels: Vec::new(),
            audio_preamp: 0,
            audio_dialogue: 0,
            audio_channel: pholix_audio::ChannelMode::Stereo.name().to_owned(),
            remote_enabled: false,
            config_url: String::new(),
            dlna_uuid: String::new(),
            user_agent: String::new(),
            live_across: true,
            live_change: true,
            live_invert: false,
            boot_live: false,
            danmaku_load: false,
            danmaku_auto: false,
            danmaku_spider_first: false,
            danmaku_api_url: String::new(),
            subtitle_services: std::collections::BTreeMap::new(),
            config_subtitle_tokens: std::collections::BTreeMap::new(),
            config_translation: pholix_core::config::TranslationGroup::default(),
            subtitle_font_file: String::new(),
            danmaku_font_file: String::new(),
            subtitle_translate_lang: "zh-CN".to_owned(),
            translation_services: std::collections::BTreeMap::new(),
            translation_priority: Vec::new(),
            language: String::new(),
            update: true,
            search_records: Vec::new(),
            hot_words: Vec::new(),
            search_zhuyin: false,
            library_group_month: false,
            library_sort_desc: true,
            disabled_sites: Vec::new(),
            site_health: std::collections::BTreeMap::new(),
        }
    }
}

/// 设置页动作；宿主负责落盘与数据清理。
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum SettingsAction {
    /// 偏好变化，需要保存并应用到当前播放。
    Changed,
    ReloadConfig,
    ClearHistory,
    ClearFavorites,
    /// 投屏到局域网内的 DLNA 渲染器。
    Cast,
    /// 导出应用数据（应用设置、播放历史与收藏）。
    ExportAppData,
    /// 导入应用数据。
    ImportAppData,
    /// 导出数据源数据（配置地址、停用片源与缓存的源配置）。
    ExportSourceData,
    /// 导入数据源数据。
    ImportSourceData,
    /// 导出全部数据（应用数据 + 数据源数据）。
    ExportAllData,
    /// 导入全部数据。
    ImportAllData,
    /// 导出整库备份。
    ExportBackup,
    /// 从最新备份恢复。
    ImportBackup,
    /// 打开片源管理页（启用/停用、可达状态）。
    Sources,
    /// 编辑需 Token 的字幕站密钥。
    SubtitleKeys,
    /// 编辑配置地址。
    ConfigUrl,
    /// 查看 type 3 JS 插件与缓存。
    Plugins,
    /// 编辑自定义 User-Agent。
    UserAgent,
    /// 编辑弹幕库搜索地址。
    DanmakuApiUrl,
    /// 启用/停用各字幕站。
    SubtitleServices,
    /// 选择外部字幕字体文件。
    SubtitleFont,
    /// 选择外部弹幕字体文件。
    DanmakuFont,
    /// 配置各字幕翻译服务。
    TranslationServices,
    /// 手动检查软件更新。
    CheckUpdate,
    /// 查看开源许可与版本信息。
    License,
}

/// 倍速合法区间与常用档位（0.1–5.0，预设 0.5/0.8/1.0/1.2/1.5/2.0/3.0/5.0）。
pub const SPEED_MIN: f32 = 0.1;
pub const SPEED_MAX: f32 = 5.0;
pub const SPEED_PRESETS: [f32; 8] = [0.5, 0.8, 1.0, 1.2, 1.5, 2.0, 3.0, 5.0];
const SPEEDS: [f32; 8] = SPEED_PRESETS;

// 行号按用户心智顺序分组：播放 → 画面/字幕/弹幕 → 直播 → 弹幕/字幕/翻译
// → 投屏/遥控 → 数据/备份 → 源/扩展 → 外观/应用。改动顺序时同步常量与测试。
const ROW_DANMAKU: usize = 0;
const ROW_SUBTITLE: usize = 1;
const ROW_SPEED: usize = 2;
const ROW_PRELOAD: usize = 3;
const ROW_SCALE: usize = 4;
const ROW_SUBTITLE_SIZE: usize = 5;
const ROW_SUBTITLE_BOTTOM: usize = 6;
const ROW_DANMAKU_SIZE: usize = 7;
const ROW_DANMAKU_ALPHA: usize = 8;
const ROW_DANMAKU_SECONDS: usize = 9;
const ROW_DANMAKU_SCROLL: usize = 10;
const ROW_DANMAKU_TOP: usize = 11;
const ROW_DANMAKU_BOTTOM: usize = 12;
const ROW_LIVE_ACROSS: usize = 13;
const ROW_LIVE_CHANGE: usize = 14;
const ROW_LIVE_INVERT: usize = 15;
const ROW_BOOT_LIVE: usize = 16;
const ROW_DANMAKU_LOAD: usize = 17;
const ROW_DANMAKU_AUTO: usize = 18;
const ROW_DANMAKU_SPIDER_FIRST: usize = 19;
const ROW_DANMAKU_API: usize = 20;
const ROW_SUBTITLE_SITES: usize = 21;
const ROW_SUBTITLE_KEYS: usize = 22;
const ROW_SUBTITLE_FONT: usize = 23;
const ROW_SUBTITLE_FONT_RESET: usize = 24;
const ROW_DANMAKU_FONT: usize = 25;
const ROW_DANMAKU_FONT_RESET: usize = 26;
const ROW_TRANSLATE_LANG: usize = 27;
const ROW_TRANSLATION_SERVICES: usize = 28;
const ROW_CAST: usize = 29;
const ROW_CAST_RECEIVE: usize = 30;
const ROW_REMOTE: usize = 31;
const ROW_EXPORT_BACKUP: usize = 32;
const ROW_IMPORT_BACKUP: usize = 33;
const ROW_CLEAR_HISTORY: usize = 34;
const ROW_CLEAR_FAVORITES: usize = 35;
const ROW_INCOGNITO: usize = 36;
const ROW_CONFIG_URL: usize = 37;
const ROW_RELOAD_CONFIG: usize = 38;
const ROW_PLUGINS: usize = 39;
const ROW_USER_AGENT: usize = 40;
const ROW_THEME: usize = 41;
const ROW_LANGUAGE: usize = 42;
const ROW_AUTO_UPDATE: usize = 43;
const ROW_CHECK_UPDATE: usize = 44;
const ROW_SOURCES: usize = 45;
const ROW_LICENSE: usize = 46;
const ROW_EXPORT_APP_DATA: usize = 47;
const ROW_IMPORT_APP_DATA: usize = 48;
const ROW_EXPORT_SOURCE_DATA: usize = 49;
const ROW_IMPORT_SOURCE_DATA: usize = 50;
const ROW_EXPORT_ALL_DATA: usize = 51;
const ROW_IMPORT_ALL_DATA: usize = 52;
const ROW_SKIP_SILENCE: usize = 53;
const ROW_HOLD_SPEED: usize = 54;
const ROW_SUBTITLE_COLOR: usize = 55;
const ROW_SUBTITLE_BG: usize = 56;
const ROW_SUBTITLE_EDGE: usize = 57;
const ROW_DANMAKU_EDGE: usize = 58;
const ROW_DANMAKU_BOLD: usize = 59;
const ROW_ALWAYS_ON_TOP: usize = 60;

/// 设置一级分组：一级只有六个分组入口，设置项按组进入子页（两层，不再嵌套「高级」）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum SettingsPage {
    #[default]
    Main,
    /// 播放偏好：播放行为、画面比例、字幕/弹幕样式。
    Playback,
    /// 字幕与弹幕：字体、翻译、弹幕匹配与字幕/弹幕源。
    Subtitles,
    /// 内容源：片源管理、配置地址、插件与 User-Agent。
    Sources,
    /// 直播：切台、换线与启动进入直播。
    Live,
    /// 数据与备份：备份恢复、清空记录与无痕。
    Data,
    /// 外观与通用：主题、语言、投屏与遥控、更新与许可。
    About,
}

/// 一级分组的页序：下标即 `Tap::SettingsGroup` 的索引。
const MAIN_PAGES: [SettingsPage; 6] = [
    SettingsPage::Playback,
    SettingsPage::Subtitles,
    SettingsPage::Sources,
    SettingsPage::Live,
    SettingsPage::Data,
    SettingsPage::About,
];

/// 播放偏好组（顺序即组页内顺序）：播放行为 → 画面/字幕/弹幕样式。
const PAGE_PLAYBACK: [usize; 20] = [
    ROW_DANMAKU,
    ROW_SUBTITLE,
    ROW_SPEED,
    ROW_HOLD_SPEED,
    ROW_SKIP_SILENCE,
    ROW_PRELOAD,
    ROW_SCALE,
    ROW_SUBTITLE_SIZE,
    ROW_SUBTITLE_BOTTOM,
    ROW_SUBTITLE_COLOR,
    ROW_SUBTITLE_BG,
    ROW_SUBTITLE_EDGE,
    ROW_DANMAKU_SIZE,
    ROW_DANMAKU_ALPHA,
    ROW_DANMAKU_SECONDS,
    ROW_DANMAKU_SCROLL,
    ROW_DANMAKU_TOP,
    ROW_DANMAKU_BOTTOM,
    ROW_DANMAKU_EDGE,
    ROW_DANMAKU_BOLD,
];

/// 字幕与弹幕组：字体 → 翻译 → 弹幕匹配 → 字幕/弹幕源与密钥。
const PAGE_SUBTITLES: [usize; 12] = [
    ROW_SUBTITLE_FONT,
    ROW_SUBTITLE_FONT_RESET,
    ROW_DANMAKU_FONT,
    ROW_DANMAKU_FONT_RESET,
    ROW_TRANSLATE_LANG,
    ROW_TRANSLATION_SERVICES,
    ROW_DANMAKU_LOAD,
    ROW_DANMAKU_AUTO,
    ROW_DANMAKU_SPIDER_FIRST,
    ROW_DANMAKU_API,
    ROW_SUBTITLE_SITES,
    ROW_SUBTITLE_KEYS,
];

/// 内容源组：片源与配置 → 插件 → User-Agent。
const PAGE_SOURCES: [usize; 5] = [
    ROW_SOURCES,
    ROW_RELOAD_CONFIG,
    ROW_CONFIG_URL,
    ROW_PLUGINS,
    ROW_USER_AGENT,
];

/// 直播组：切台、换线与启动进入直播。
const PAGE_LIVE: [usize; 4] = [
    ROW_LIVE_ACROSS,
    ROW_LIVE_CHANGE,
    ROW_LIVE_INVERT,
    ROW_BOOT_LIVE,
];

/// 数据与备份组：分范围导入导出（应用 / 数据源 / 全部）、备份、清空与无痕。
const PAGE_DATA: [usize; 11] = [
    ROW_EXPORT_APP_DATA,
    ROW_IMPORT_APP_DATA,
    ROW_EXPORT_SOURCE_DATA,
    ROW_IMPORT_SOURCE_DATA,
    ROW_EXPORT_ALL_DATA,
    ROW_IMPORT_ALL_DATA,
    ROW_EXPORT_BACKUP,
    ROW_IMPORT_BACKUP,
    ROW_CLEAR_HISTORY,
    ROW_CLEAR_FAVORITES,
    ROW_INCOGNITO,
];

/// 外观与通用组：外观与语言、窗口置顶、投屏与遥控、更新、许可。
const PAGE_ABOUT: [usize; 9] = [
    ROW_THEME,
    ROW_LANGUAGE,
    ROW_ALWAYS_ON_TOP,
    ROW_CAST,
    ROW_CAST_RECEIVE,
    ROW_REMOTE,
    ROW_AUTO_UPDATE,
    ROW_CHECK_UPDATE,
    ROW_LICENSE,
];

/// 组页包含的行号。
fn rows_of(page: SettingsPage) -> &'static [usize] {
    match page {
        SettingsPage::Main => &[],
        SettingsPage::Playback => &PAGE_PLAYBACK,
        SettingsPage::Subtitles => &PAGE_SUBTITLES,
        SettingsPage::Sources => &PAGE_SOURCES,
        SettingsPage::Live => &PAGE_LIVE,
        SettingsPage::Data => &PAGE_DATA,
        SettingsPage::About => &PAGE_ABOUT,
    }
}

/// 页的行数（一级是分组数，其余是组内行数）。
fn page_len(page: SettingsPage) -> usize {
    if page == SettingsPage::Main {
        MAIN_PAGES.len()
    } else {
        rows_of(page).len()
    }
}

/// 某一行所属的组页。
fn page_of_row(row: usize) -> Option<SettingsPage> {
    [
        SettingsPage::Playback,
        SettingsPage::Subtitles,
        SettingsPage::Sources,
        SettingsPage::Live,
        SettingsPage::Data,
        SettingsPage::About,
    ]
    .into_iter()
    .find(|page| rows_of(*page).contains(&row))
}

/// 分组/子页标题。
fn page_label(page: SettingsPage) -> &'static str {
    match page {
        SettingsPage::Main => pholix_ui::t!("settings.title"),
        SettingsPage::Playback => pholix_ui::t!("settings.group_playback"),
        SettingsPage::Subtitles => pholix_ui::t!("settings.group_subtitles"),
        SettingsPage::Sources => pholix_ui::t!("settings.group_sources"),
        SettingsPage::Live => pholix_ui::t!("settings.group_live"),
        SettingsPage::Data => pholix_ui::t!("settings.group_data"),
        SettingsPage::About => pholix_ui::t!("settings.group_about"),
    }
}

/// 设置一级分组的前置矢量图标。
fn page_icon(page: SettingsPage, pal: pholix_ui::tv::Palette) -> El {
    let color = pal.ink_muted;
    match page {
        SettingsPage::Main => pholix_ui::icons::sliders(18.0, color),
        SettingsPage::Playback => pholix_ui::icons::play_circle(18.0, color),
        SettingsPage::Subtitles => pholix_ui::icons::captions(18.0, color),
        SettingsPage::Sources => pholix_ui::icons::folder(18.0, color),
        SettingsPage::Live => pholix_ui::icons::live(18.0, color),
        SettingsPage::Data => pholix_ui::icons::stack(18.0, color),
        SettingsPage::About => pholix_ui::icons::sliders(18.0, color),
    }
}
const SUBTITLE_SIZES: [u8; 5] = [80, 100, 125, 150, 175];
const SUBTITLE_BOTTOMS: [u8; 5] = [20, 32, 44, 60, 76];
const HOLD_SPEEDS: [f32; 7] = [2.0, 2.5, 3.0, 3.5, 4.0, 4.5, 5.0];
const DANMAKU_SCALES: [u8; 4] = [80, 100, 125, 150];
const DANMAKU_ALPHAS: [u8; 4] = [40, 60, 80, 100];
const DANMAKU_SECONDS: [u8; 5] = [4, 6, 8, 10, 12];

/// 设置页状态。
#[derive(Debug)]
pub struct SettingsState {
    settings: Settings,
    cursor: ListCursor,
    /// 当前所在页：一级分组或某个组页。
    page: SettingsPage,
    action: Option<SettingsAction>,
    note: String,
    /// 破坏性操作第一次触发后的待确认行号；移动到其它行即取消。
    armed: Option<usize>,
}

impl SettingsState {
    #[must_use]
    pub fn new(settings: Settings) -> Self {
        Self {
            settings,
            cursor: ListCursor::new(MAIN_PAGES.len()),
            page: SettingsPage::Main,
            action: None,
            note: String::new(),
            armed: None,
        }
    }

    /// 当前所在页。
    #[must_use]
    pub fn page(&self) -> SettingsPage {
        self.page
    }

    /// 当前组页里的真实行号；一级分组页返回 `None`。
    #[must_use]
    pub fn cursor_row(&self) -> Option<usize> {
        rows_of(self.page).get(self.cursor.index()).copied()
    }

    /// 进入第 `index` 个一级分组（0 播放偏好、1 字幕与弹幕、2 内容源、3 直播、4 数据与备份、5 外观与通用）。
    pub fn open_group(&mut self, index: usize) -> bool {
        let Some(page) = MAIN_PAGES.get(index).copied() else {
            return false;
        };
        self.open_subpage(page)
    }

    /// 切到指定子页并重置焦点。
    fn open_subpage(&mut self, page: SettingsPage) -> bool {
        self.page = page;
        self.cursor = ListCursor::new(page_len(page));
        self.armed = None;
        true
    }

    /// 返回上一层：组页 → 一级；一级再返回交给外壳回「我的」。
    pub fn back_page(&mut self) -> bool {
        if self.page == SettingsPage::Main {
            return false;
        }
        self.open_subpage(SettingsPage::Main)
    }

    /// 当前设置项的元素键：一级是分组行，组页是 `setting-<行号>`。
    #[must_use]
    pub fn selection_key(&self) -> Option<String> {
        self.cursor.selected().map(|index| {
            if self.page == SettingsPage::Main {
                format!("settings-group-{index}")
            } else {
                format!("setting-{index}")
            }
        })
    }

    pub fn settings(&self) -> Settings {
        self.settings.clone()
    }

    /// 用外部页面的最新设置覆盖本页副本（字幕站开关页返回时同步）。
    pub fn replace_settings(&mut self, settings: Settings) {
        self.settings = settings;
    }

    /// 记录配置下发的字幕站密钥与翻译默认分组（不落盘）。
    pub fn set_config_service(&mut self, service: &pholix_core::config::ServiceConfig) {
        self.settings.config_subtitle_tokens = service.subtitle_tokens.clone();
        self.settings.config_translation = service.translation.subtitle.clone();
    }

    /// 保存字幕站密钥；空串表示停用该站。
    pub fn set_subtitle_keys(
        &mut self,
        subdl: String,
        opensubtitles: String,
        subsource: String,
        assrt: String,
    ) {
        self.settings.subdl_key = subdl;
        self.settings.opensubtitles_key = opensubtitles;
        self.settings.subsource_key = subsource;
        self.settings.assrt_token = assrt;
    }

    pub fn set_playing(&mut self, danmaku: bool, subtitle: bool) {
        self.settings.danmaku = danmaku;
        self.settings.subtitle = subtitle;
    }

    pub fn set_speed(&mut self, speed: f32) {
        self.settings.speed = speed;
    }

    /// 长按倍速当前档位（已夹到 2.0–5.0 并对齐 0.5）。
    #[must_use]
    pub fn speed_long_press(&self) -> f32 {
        clamp_hold_speed(self.settings.speed_long_press)
    }

    /// 是否跳过音轨里的长静音段。
    #[must_use]
    pub fn skip_silence(&self) -> bool {
        self.settings.skip_silence
    }

    /// 开关跳过静音并落盘。
    pub fn set_skip_silence(&mut self, on: bool) {
        self.settings.skip_silence = on;
    }

    /// 字幕文字颜色档位（0 白、1 黄、2 绿、3 蓝）。
    #[must_use]
    pub fn subtitle_color(&self) -> u8 {
        self.settings.subtitle_color.min(3)
    }

    /// 写入字幕文字颜色档位。
    pub fn set_subtitle_color(&mut self, color: u8) {
        self.settings.subtitle_color = color.min(3);
    }

    /// 字幕是否带半透明深色背景条。
    #[must_use]
    pub fn subtitle_background(&self) -> bool {
        self.settings.subtitle_background
    }

    /// 开关字幕背景条。
    pub fn set_subtitle_background(&mut self, on: bool) {
        self.settings.subtitle_background = on;
    }

    /// 字幕边线样式档位（0 无、1 描边、2 阴影、3 描边+阴影）。
    #[must_use]
    pub fn subtitle_edge(&self) -> u8 {
        self.settings.subtitle_edge.min(3)
    }

    /// 写入字幕边线样式档位。
    pub fn set_subtitle_edge(&mut self, edge: u8) {
        self.settings.subtitle_edge = edge.min(3);
    }

    /// 开关滚动弹幕显示。
    pub fn set_danmaku_show_scroll(&mut self, on: bool) {
        self.settings.danmaku_show_scroll = on;
    }

    /// 开关顶部弹幕显示。
    pub fn set_danmaku_show_top(&mut self, on: bool) {
        self.settings.danmaku_show_top = on;
    }

    /// 开关底部弹幕显示。
    pub fn set_danmaku_show_bottom(&mut self, on: bool) {
        self.settings.danmaku_show_bottom = on;
    }

    /// 写入长按倍速档位并落盘。
    pub fn set_speed_long_press(&mut self, speed: f32) {
        self.settings.speed_long_press = clamp_hold_speed(speed);
    }

    /// 画面比例，越界夹到 0..=2。
    #[must_use]
    pub fn scale_mode(&self) -> u8 {
        self.settings.scale_mode.min(2)
    }

    pub fn set_scale_mode(&mut self, mode: u8) {
        self.settings.scale_mode = mode.min(2);
    }

    /// 字幕字号百分比，越界夹到 50..=200。
    #[must_use]
    pub fn subtitle_size(&self) -> u8 {
        self.settings.subtitle_size.clamp(50, 200)
    }

    /// 字幕到画面底部的距离（像素）。
    #[must_use]
    pub fn subtitle_bottom(&self) -> u8 {
        self.settings.subtitle_bottom.min(120)
    }

    /// 弹幕字号百分比，越界夹到 50..=200。
    #[must_use]
    pub fn danmaku_scale(&self) -> u8 {
        self.settings.danmaku_scale.clamp(50, 200)
    }

    /// 弹幕不透明度百分比，越界夹到 20..=100。
    #[must_use]
    pub fn danmaku_alpha(&self) -> u8 {
        self.settings.danmaku_alpha.clamp(20, 100)
    }

    #[must_use]
    pub const fn danmaku_show_scroll(&self) -> bool {
        self.settings.danmaku_show_scroll
    }

    #[must_use]
    pub const fn danmaku_show_top(&self) -> bool {
        self.settings.danmaku_show_top
    }

    #[must_use]
    pub const fn danmaku_show_bottom(&self) -> bool {
        self.settings.danmaku_show_bottom
    }

    /// 滚动弹幕在屏秒数，越界夹到 3..=15。
    #[must_use]
    pub fn danmaku_seconds(&self) -> u8 {
        self.settings.danmaku_seconds.clamp(3, 15)
    }

    /// 弹幕边线样式档位（0 无、1 描边、2 阴影、3 描边+阴影）。
    #[must_use]
    pub fn danmaku_edge(&self) -> u8 {
        self.settings.danmaku_edge.min(3)
    }

    /// 写入弹幕边线样式档位。
    pub fn set_danmaku_edge(&mut self, edge: u8) {
        self.settings.danmaku_edge = edge.min(3);
    }

    /// 弹幕是否加粗。
    #[must_use]
    pub const fn danmaku_bold(&self) -> bool {
        self.settings.danmaku_bold
    }

    /// 开关弹幕加粗。
    pub fn set_danmaku_bold(&mut self, on: bool) {
        self.settings.danmaku_bold = on;
    }

    /// 主题，越界回落到跟随系统。
    #[must_use]
    pub fn theme(&self) -> u8 {
        self.settings.theme.min(2)
    }

    /// 播放音量百分比，越界夹到 0..=100。
    #[must_use]
    pub fn volume(&self) -> u8 {
        self.settings.volume.min(100)
    }

    pub fn set_volume(&mut self, volume: u8) {
        self.settings.volume = volume.min(100);
    }

    // ---- 音效 ----

    /// 音效预设，夹在 `PRESET_OFF..=PRESET_CUSTOM`。
    #[must_use]
    pub fn audio_preset(&self) -> i32 {
        pholix_playback::audio_effect::clamp_preset(self.settings.audio_preset)
    }

    pub fn set_audio_preset(&mut self, preset: i32) {
        self.settings.audio_preset = pholix_playback::audio_effect::clamp_preset(preset);
    }

    /// 预设循环切换（只在自定义预设下使用频段电平）。
    pub fn cycle_audio_preset(&mut self, step: i32) -> bool {
        let preset = (self.audio_preset() + step).clamp(
            pholix_playback::audio_effect::PRESET_OFF,
            pholix_playback::audio_effect::PRESET_CUSTOM,
        );
        self.settings.audio_preset = preset;
        true
    }

    /// 频段数量（与 `Bands::standard()` 的 10 段一致）。
    #[must_use]
    pub fn audio_band_count(&self) -> usize {
        pholix_playback::audio_effect::Bands::standard().count()
    }

    /// 逐频段电平（毫贝），长度固定等于频段数；存储缺失的段按 0 补齐。
    #[must_use]
    pub fn audio_levels(&self) -> Vec<i16> {
        let bands = pholix_playback::audio_effect::Bands::standard();
        let mut levels = vec![0; bands.count()];
        for (slot, value) in levels.iter_mut().zip(self.settings.audio_levels.iter()) {
            *slot = (*value).clamp(bands.min_level(), bands.max_level());
        }
        levels
    }

    /// 改单个频段电平（毫贝），越界夹到频段范围；不足的段按 0 补齐。
    pub fn set_audio_level(&mut self, band: usize, level: i16) {
        let bands = pholix_playback::audio_effect::Bands::standard();
        if band >= bands.count() {
            return;
        }
        let mut levels = self.audio_levels();
        levels[band] = level.clamp(bands.min_level(), bands.max_level());
        self.settings.audio_levels = levels;
    }

    /// 频段电平步进。
    pub fn cycle_audio_band(&mut self, band: usize, step: i16) -> bool {
        let levels = self.audio_levels();
        let Some(current) = levels.get(band) else {
            return false;
        };
        self.set_audio_level(band, current.saturating_add(step));
        true
    }

    /// 预放（毫贝），夹在 `MIN_PREAMP..=MAX_PREAMP`。
    #[must_use]
    pub fn audio_preamp(&self) -> i32 {
        self.settings.audio_preamp.clamp(
            pholix_playback::audio_effect::MIN_PREAMP,
            pholix_playback::audio_effect::MAX_PREAMP,
        )
    }

    pub fn cycle_audio_preamp(&mut self, step: i32) -> bool {
        self.settings.audio_preamp = (self.audio_preamp() + step).clamp(
            pholix_playback::audio_effect::MIN_PREAMP,
            pholix_playback::audio_effect::MAX_PREAMP,
        );
        true
    }

    /// 对话增强百分比，夹在 `MIN_DIALOGUE..=MAX_DIALOGUE`。
    #[must_use]
    pub fn audio_dialogue(&self) -> i32 {
        self.settings.audio_dialogue.clamp(
            pholix_playback::audio_effect::MIN_DIALOGUE,
            pholix_playback::audio_effect::MAX_DIALOGUE,
        )
    }

    pub fn cycle_audio_dialogue(&mut self, step: i32) -> bool {
        self.settings.audio_dialogue = (self.audio_dialogue() + step).clamp(
            pholix_playback::audio_effect::MIN_DIALOGUE,
            pholix_playback::audio_effect::MAX_DIALOGUE,
        );
        true
    }

    /// 声道模式；存的是非法值时回退立体声。
    #[must_use]
    pub fn audio_channel_mode(&self) -> pholix_audio::ChannelMode {
        pholix_audio::ChannelMode::from_name(&self.settings.audio_channel)
            .unwrap_or(pholix_audio::ChannelMode::Stereo)
    }

    pub fn set_audio_channel_mode(&mut self, mode: pholix_audio::ChannelMode) {
        self.settings.audio_channel = mode.name().to_owned();
    }

    /// 在四种声道模式之间循环。
    pub fn cycle_audio_channel(&mut self, step: i32) -> bool {
        const MODES: [pholix_audio::ChannelMode; 4] = [
            pholix_audio::ChannelMode::Stereo,
            pholix_audio::ChannelMode::Mono,
            pholix_audio::ChannelMode::LeftOnly,
            pholix_audio::ChannelMode::RightOnly,
        ];
        let current = MODES
            .iter()
            .position(|mode| *mode == self.audio_channel_mode())
            .unwrap_or(0);
        let next = (current as i32 + step).rem_euclid(MODES.len() as i32) as usize;
        self.set_audio_channel_mode(MODES[next]);
        true
    }

    /// 由设置组一条均衡链；采样率/声道数由播放路径给出。
    #[must_use]
    pub fn eq_chain(&self, sample_rate: u32, channels: u16) -> pholix_audio::EqChain {
        let mut chain = pholix_audio::EqChain::new(
            sample_rate,
            channels,
            pholix_playback::audio_effect::Bands::standard(),
        );
        chain.set_from_settings(
            self.audio_preset(),
            &self.audio_levels(),
            self.audio_preamp(),
            self.audio_channel_mode(),
        );
        chain.set_dialogue(self.audio_dialogue());
        chain
    }

    /// 设置字幕字号；吸附到最近的档位。
    pub fn set_subtitle_size(&mut self, size: u8) {
        self.settings.subtitle_size = nearest(&SUBTITLE_SIZES, size);
    }

    /// 设置字幕底距；吸附到最近的档位。
    pub fn set_subtitle_bottom(&mut self, bottom: u8) {
        self.settings.subtitle_bottom = nearest(&SUBTITLE_BOTTOMS, bottom);
    }

    /// 设置弹幕字号；吸附到最近的档位。
    pub fn set_danmaku_scale(&mut self, scale: u8) {
        self.settings.danmaku_scale = nearest(&DANMAKU_SCALES, scale);
    }

    /// 设置弹幕不透明度；吸附到最近的档位。
    pub fn set_danmaku_alpha(&mut self, alpha: u8) {
        self.settings.danmaku_alpha = nearest(&DANMAKU_ALPHAS, alpha);
    }

    /// 设置滚动弹幕在屏秒数；吸附到最近的档位。
    pub fn set_danmaku_seconds(&mut self, seconds: u8) {
        self.settings.danmaku_seconds = nearest(&DANMAKU_SECONDS, seconds);
    }

    /// 持久化的 DLNA UDN；首次启动为空。
    #[must_use]
    pub fn dlna_uuid(&self) -> &str {
        &self.settings.dlna_uuid
    }

    /// 记录新生成的 DLNA UDN。
    pub fn set_dlna_uuid(&mut self, uuid: impl Into<String>) {
        self.settings.dlna_uuid = uuid.into();
    }

    /// 起停接收端失败时回写开关。
    pub fn set_cast_receive(&mut self, enabled: bool) {
        self.settings.cast_receive = enabled;
    }

    /// 起停失败时回写网页遥控开关。
    pub fn set_remote_enabled(&mut self, enabled: bool) {
        self.settings.remote_enabled = enabled;
    }

    /// 保存配置地址；空串恢复默认查找。
    pub fn set_config_url(&mut self, url: String) {
        self.settings.config_url = url;
    }

    /// 保存弹幕库地址；空串使用配置里的 `danmaku`。
    pub fn set_danmaku_api_url(&mut self, url: String) {
        self.settings.danmaku_api_url = url;
    }

    /// 自定义 UA；空白表示使用内置移动端 UA。
    #[must_use]
    pub fn user_agent(&self) -> &str {
        self.settings.user_agent.trim()
    }

    pub fn set_user_agent(&mut self, user_agent: String) {
        self.settings.user_agent = user_agent;
    }

    pub fn move_down(&mut self) -> bool {
        let moved = self.cursor.move_next();
        if moved {
            self.armed = None;
        }
        moved
    }

    pub fn move_up(&mut self) -> bool {
        let moved = self.cursor.move_prev();
        if moved {
            self.armed = None;
        }
        moved
    }

    /// 选中第 `index` 个设置项（0..46）；自动切到它所在的组页。
    pub fn select(&mut self, index: usize) -> bool {
        let Some(page) = page_of_row(index) else {
            return false;
        };
        let Some(position) = rows_of(page).iter().position(|row| *row == index) else {
            return false;
        };
        let same_row = self.page == page && self.cursor_row() == Some(index);
        self.page = page;
        self.cursor.reset(rows_of(page).len());
        if !self.cursor.select(position) {
            return false;
        }
        if !same_row {
            self.armed = None;
        }
        true
    }

    /// 备份结果等一次性提示；替换为空串可清除。
    pub fn set_note(&mut self, note: impl Into<String>) {
        self.note = note.into();
    }

    #[must_use]
    pub fn take_action(&mut self) -> Option<SettingsAction> {
        self.action.take()
    }

    /// Enter：一级进入分组；组页里开关当前项或执行动作；破坏性操作需二次确认。
    pub fn activate(&mut self) -> bool {
        if self.page == SettingsPage::Main {
            let index = self.cursor.index();
            return self.open_group(index);
        }
        let Some(row) = self.cursor_row() else {
            return false;
        };
        if is_destructive(row) && self.armed != Some(row) {
            self.armed = Some(row);
            self.action = None;
            return true;
        }
        self.armed = None;
        self.activate_row(row)
    }

    fn activate_row(&mut self, row: usize) -> bool {
        match row {
            ROW_DANMAKU => self.toggle_danmaku(),
            ROW_SUBTITLE => self.toggle_subtitle(),
            ROW_SPEED => self.cycle_speed(1),
            ROW_HOLD_SPEED => self.cycle_hold_speed(1),
            ROW_SKIP_SILENCE => self.toggle_skip_silence(),
            ROW_SUBTITLE_COLOR => self.cycle_subtitle_color(1),
            ROW_SUBTITLE_BG => self.toggle_subtitle_background(),
            ROW_SUBTITLE_EDGE => self.cycle_subtitle_edge(1),
            ROW_PRELOAD => {
                self.settings.preload_next = !self.settings.preload_next;
                self.action = Some(SettingsAction::Changed);
                true
            }
            ROW_SCALE => self.cycle_scale(1),
            ROW_SUBTITLE_SIZE => self.cycle_subtitle_size(1),
            ROW_SUBTITLE_BOTTOM => self.cycle_subtitle_bottom(1),
            ROW_DANMAKU_SIZE => self.cycle_danmaku_scale(1),
            ROW_DANMAKU_ALPHA => self.cycle_danmaku_alpha(1),
            ROW_DANMAKU_SECONDS => self.cycle_danmaku_seconds(1),
            ROW_DANMAKU_SCROLL => self.toggle_danmaku_show_scroll(),
            ROW_DANMAKU_TOP => self.toggle_danmaku_show_top(),
            ROW_DANMAKU_BOTTOM => self.toggle_danmaku_show_bottom(),
            ROW_DANMAKU_EDGE => self.cycle_danmaku_edge(1),
            ROW_DANMAKU_BOLD => self.toggle_danmaku_bold(),
            ROW_LIVE_ACROSS => {
                self.settings.live_across = !self.settings.live_across;
                self.action = Some(SettingsAction::Changed);
                true
            }
            ROW_LIVE_CHANGE => {
                self.settings.live_change = !self.settings.live_change;
                self.action = Some(SettingsAction::Changed);
                true
            }
            ROW_LIVE_INVERT => {
                self.settings.live_invert = !self.settings.live_invert;
                self.action = Some(SettingsAction::Changed);
                true
            }
            ROW_BOOT_LIVE => {
                self.settings.boot_live = !self.settings.boot_live;
                self.action = Some(SettingsAction::Changed);
                true
            }
            ROW_DANMAKU_LOAD => {
                self.settings.danmaku_load = !self.settings.danmaku_load;
                self.action = Some(SettingsAction::Changed);
                true
            }
            ROW_DANMAKU_AUTO => {
                self.settings.danmaku_auto = !self.settings.danmaku_auto;
                self.action = Some(SettingsAction::Changed);
                true
            }
            ROW_DANMAKU_SPIDER_FIRST => {
                self.settings.danmaku_spider_first = !self.settings.danmaku_spider_first;
                self.action = Some(SettingsAction::Changed);
                true
            }
            ROW_DANMAKU_API => {
                self.action = Some(SettingsAction::DanmakuApiUrl);
                true
            }
            ROW_SUBTITLE_SITES => {
                self.action = Some(SettingsAction::SubtitleServices);
                true
            }
            ROW_SUBTITLE_KEYS => {
                self.action = Some(SettingsAction::SubtitleKeys);
                true
            }
            ROW_SUBTITLE_FONT => {
                self.action = Some(SettingsAction::SubtitleFont);
                true
            }
            ROW_SUBTITLE_FONT_RESET => {
                if self.settings.subtitle_font_file.is_empty() {
                    self.note = pholix_ui::t!("settings.default_font_note").to_owned();
                } else {
                    self.settings.subtitle_font_file.clear();
                    self.action = Some(SettingsAction::Changed);
                }
                true
            }
            ROW_DANMAKU_FONT => {
                self.action = Some(SettingsAction::DanmakuFont);
                true
            }
            ROW_DANMAKU_FONT_RESET => {
                if self.settings.danmaku_font_file.is_empty() {
                    self.note = pholix_ui::t!("settings.default_font_note").to_owned();
                } else {
                    self.settings.danmaku_font_file.clear();
                    self.action = Some(SettingsAction::Changed);
                }
                true
            }
            ROW_TRANSLATE_LANG => self.cycle_translate_lang(1),
            ROW_TRANSLATION_SERVICES => {
                self.action = Some(SettingsAction::TranslationServices);
                true
            }
            ROW_CAST => {
                self.action = Some(SettingsAction::Cast);
                true
            }
            ROW_CAST_RECEIVE => {
                self.settings.cast_receive = !self.settings.cast_receive;
                self.action = Some(SettingsAction::Changed);
                true
            }
            ROW_REMOTE => {
                self.settings.remote_enabled = !self.settings.remote_enabled;
                self.action = Some(SettingsAction::Changed);
                true
            }
            ROW_EXPORT_APP_DATA => {
                self.action = Some(SettingsAction::ExportAppData);
                true
            }
            ROW_IMPORT_APP_DATA => {
                self.action = Some(SettingsAction::ImportAppData);
                true
            }
            ROW_EXPORT_SOURCE_DATA => {
                self.action = Some(SettingsAction::ExportSourceData);
                true
            }
            ROW_IMPORT_SOURCE_DATA => {
                self.action = Some(SettingsAction::ImportSourceData);
                true
            }
            ROW_EXPORT_ALL_DATA => {
                self.action = Some(SettingsAction::ExportAllData);
                true
            }
            ROW_IMPORT_ALL_DATA => {
                self.action = Some(SettingsAction::ImportAllData);
                true
            }
            ROW_EXPORT_BACKUP => {
                self.action = Some(SettingsAction::ExportBackup);
                true
            }
            ROW_IMPORT_BACKUP => {
                self.action = Some(SettingsAction::ImportBackup);
                true
            }
            ROW_CLEAR_HISTORY => {
                self.action = Some(SettingsAction::ClearHistory);
                true
            }
            ROW_CLEAR_FAVORITES => {
                self.action = Some(SettingsAction::ClearFavorites);
                true
            }
            ROW_INCOGNITO => {
                self.settings.incognito = !self.settings.incognito;
                self.action = Some(SettingsAction::Changed);
                true
            }
            ROW_CONFIG_URL => {
                self.action = Some(SettingsAction::ConfigUrl);
                true
            }
            ROW_RELOAD_CONFIG => {
                self.action = Some(SettingsAction::ReloadConfig);
                true
            }
            ROW_PLUGINS => {
                self.action = Some(SettingsAction::Plugins);
                true
            }
            ROW_LICENSE => {
                self.action = Some(SettingsAction::License);
                true
            }
            ROW_USER_AGENT => {
                self.action = Some(SettingsAction::UserAgent);
                true
            }
            ROW_THEME => self.cycle_theme(1),
            ROW_LANGUAGE => self.cycle_language(1),
            ROW_ALWAYS_ON_TOP => {
                self.settings.always_on_top = !self.settings.always_on_top;
                self.action = Some(SettingsAction::Changed);
                true
            }
            ROW_AUTO_UPDATE => {
                self.settings.update = !self.settings.update;
                self.action = Some(SettingsAction::Changed);
                true
            }
            ROW_CHECK_UPDATE => {
                self.action = Some(SettingsAction::CheckUpdate);
                true
            }
            ROW_SOURCES => {
                self.action = Some(SettingsAction::Sources);
                true
            }
            _ => false,
        }
    }

    /// 左右键：开关或档位切换；一级分组页与破坏性行不响应。
    pub fn cycle(&mut self, step: i32) -> bool {
        let Some(row) = self.cursor_row() else {
            return false;
        };
        if is_destructive(row) {
            return false;
        }
        self.armed = None;
        match row {
            ROW_DANMAKU
            | ROW_SUBTITLE
            | ROW_PRELOAD
            | ROW_DANMAKU_SCROLL
            | ROW_DANMAKU_TOP
            | ROW_DANMAKU_BOTTOM
            | ROW_DANMAKU_BOLD
            | ROW_LIVE_ACROSS
            | ROW_LIVE_CHANGE
            | ROW_LIVE_INVERT
            | ROW_BOOT_LIVE
            | ROW_DANMAKU_LOAD
            | ROW_DANMAKU_AUTO
            | ROW_DANMAKU_SPIDER_FIRST
            | ROW_CAST_RECEIVE
            | ROW_REMOTE
            | ROW_INCOGNITO
            | ROW_AUTO_UPDATE
            | ROW_ALWAYS_ON_TOP => self.activate_row(row),
            ROW_SPEED => self.cycle_speed(step),
            ROW_HOLD_SPEED => self.cycle_hold_speed(step),
            ROW_SUBTITLE_COLOR => self.cycle_subtitle_color(step),
            ROW_SUBTITLE_EDGE => self.cycle_subtitle_edge(step),
            ROW_SCALE => self.cycle_scale(step),
            ROW_SUBTITLE_SIZE => self.cycle_subtitle_size(step),
            ROW_SUBTITLE_BOTTOM => self.cycle_subtitle_bottom(step),
            ROW_DANMAKU_SIZE => self.cycle_danmaku_scale(step),
            ROW_DANMAKU_ALPHA => self.cycle_danmaku_alpha(step),
            ROW_DANMAKU_SECONDS => self.cycle_danmaku_seconds(step),
            ROW_DANMAKU_EDGE => self.cycle_danmaku_edge(step),
            ROW_TRANSLATE_LANG => self.cycle_translate_lang(step),
            ROW_THEME => self.cycle_theme(step),
            ROW_LANGUAGE => self.cycle_language(step),
            _ => false,
        }
    }

    /// 破坏性操作是否已进入二次确认状态；视图据此显示「再次点击确认」。
    #[must_use]
    pub fn confirms(&self, row: usize) -> bool {
        self.armed == Some(row)
    }

    fn toggle_danmaku_show_scroll(&mut self) -> bool {
        self.settings.danmaku_show_scroll = !self.settings.danmaku_show_scroll;
        self.action = Some(SettingsAction::Changed);
        true
    }

    fn toggle_danmaku_show_top(&mut self) -> bool {
        self.settings.danmaku_show_top = !self.settings.danmaku_show_top;
        self.action = Some(SettingsAction::Changed);
        true
    }

    fn toggle_danmaku_show_bottom(&mut self) -> bool {
        self.settings.danmaku_show_bottom = !self.settings.danmaku_show_bottom;
        self.action = Some(SettingsAction::Changed);
        true
    }

    fn toggle_danmaku(&mut self) -> bool {
        self.settings.danmaku = !self.settings.danmaku;
        self.action = Some(SettingsAction::Changed);
        true
    }

    fn toggle_subtitle(&mut self) -> bool {
        self.settings.subtitle = !self.settings.subtitle;
        self.action = Some(SettingsAction::Changed);
        true
    }

    fn cycle_scale(&mut self, step: i32) -> bool {
        self.settings.scale_mode = (i32::from(self.settings.scale_mode) + step).rem_euclid(3) as u8;
        self.action = Some(SettingsAction::Changed);
        true
    }

    fn cycle_danmaku_seconds(&mut self, step: i32) -> bool {
        self.settings.danmaku_seconds =
            cycle(&DANMAKU_SECONDS, self.settings.danmaku_seconds, step);
        self.action = Some(SettingsAction::Changed);
        true
    }

    fn cycle_theme(&mut self, step: i32) -> bool {
        self.settings.theme = match (self.theme() as i32 + step).rem_euclid(3) {
            1 => 1,
            2 => 2,
            _ => 0,
        };
        self.action = Some(SettingsAction::Changed);
        true
    }

    fn cycle_danmaku_scale(&mut self, step: i32) -> bool {
        self.settings.danmaku_scale = cycle(&DANMAKU_SCALES, self.settings.danmaku_scale, step);
        self.action = Some(SettingsAction::Changed);
        true
    }

    fn cycle_danmaku_alpha(&mut self, step: i32) -> bool {
        self.settings.danmaku_alpha = cycle(&DANMAKU_ALPHAS, self.settings.danmaku_alpha, step);
        self.action = Some(SettingsAction::Changed);
        true
    }

    fn cycle_language(&mut self, step: i32) -> bool {
        self.settings.language =
            pholix_ui::i18n::cycle_language(&self.settings.language, step).to_owned();
        self.action = Some(SettingsAction::Changed);
        true
    }

    fn cycle_translate_lang(&mut self, step: i32) -> bool {
        let langs = pholix_subtitle::translate::TARGET_LANGUAGES;
        let current = langs
            .iter()
            .position(|lang| *lang == self.settings.subtitle_translate_lang)
            .unwrap_or(1);
        let next = (current as i32 + step).rem_euclid(langs.len() as i32) as usize;
        self.settings.subtitle_translate_lang = langs[next].to_owned();
        self.action = Some(SettingsAction::Changed);
        true
    }

    fn cycle_subtitle_size(&mut self, step: i32) -> bool {
        self.settings.subtitle_size = cycle(&SUBTITLE_SIZES, self.settings.subtitle_size, step);
        self.action = Some(SettingsAction::Changed);
        true
    }

    fn cycle_subtitle_bottom(&mut self, step: i32) -> bool {
        self.settings.subtitle_bottom =
            cycle(&SUBTITLE_BOTTOMS, self.settings.subtitle_bottom, step);
        self.action = Some(SettingsAction::Changed);
        true
    }

    fn cycle_speed(&mut self, step: i32) -> bool {
        let current = SPEEDS
            .iter()
            .position(|speed| (speed - self.settings.speed).abs() < f32::EPSILON)
            .unwrap_or(2);
        let next = (current as i32 + step).rem_euclid(SPEEDS.len() as i32) as usize;
        self.settings.speed = SPEEDS[next];
        self.action = Some(SettingsAction::Changed);
        true
    }

    fn cycle_hold_speed(&mut self, step: i32) -> bool {
        let current = HOLD_SPEEDS
            .iter()
            .position(|speed| (speed - self.settings.speed_long_press).abs() < f32::EPSILON)
            .unwrap_or(0);
        let next = (current as i32 + step).rem_euclid(HOLD_SPEEDS.len() as i32) as usize;
        self.settings.speed_long_press = HOLD_SPEEDS[next];
        self.action = Some(SettingsAction::Changed);
        true
    }

    fn toggle_skip_silence(&mut self) -> bool {
        self.settings.skip_silence = !self.settings.skip_silence;
        self.action = Some(SettingsAction::Changed);
        true
    }

    fn cycle_subtitle_color(&mut self, step: i32) -> bool {
        let current = i32::from(self.settings.subtitle_color.min(3));
        self.settings.subtitle_color = (current + step).rem_euclid(4) as u8;
        self.action = Some(SettingsAction::Changed);
        true
    }

    fn toggle_subtitle_background(&mut self) -> bool {
        self.settings.subtitle_background = !self.settings.subtitle_background;
        self.action = Some(SettingsAction::Changed);
        true
    }

    fn cycle_subtitle_edge(&mut self, step: i32) -> bool {
        let current = i32::from(self.settings.subtitle_edge.min(3));
        self.settings.subtitle_edge = (current + step).rem_euclid(4) as u8;
        self.action = Some(SettingsAction::Changed);
        true
    }

    fn cycle_danmaku_edge(&mut self, step: i32) -> bool {
        let current = i32::from(self.settings.danmaku_edge.min(3));
        self.settings.danmaku_edge = (current + step).rem_euclid(4) as u8;
        self.action = Some(SettingsAction::Changed);
        true
    }

    fn toggle_danmaku_bold(&mut self) -> bool {
        self.settings.danmaku_bold = !self.settings.danmaku_bold;
        self.action = Some(SettingsAction::Changed);
        true
    }

    #[must_use]
    pub fn view(&self, theme: &pholix_ui::Theme) -> El {
        if self.page == SettingsPage::Main {
            return self.main_view(theme);
        }
        let rows = [
            (
                pholix_ui::t!("settings.danmaku"),
                on_off(self.settings.danmaku),
            ),
            (
                pholix_ui::t!("settings.subtitle"),
                on_off(self.settings.subtitle),
            ),
            (
                pholix_ui::t!("settings.default_speed"),
                format!("{:.2}x", self.settings.speed),
            ),
            (
                pholix_ui::t!("settings.preload_next"),
                on_off(self.settings.preload_next),
            ),
            (
                pholix_ui::t!("settings.scale"),
                scale_label(self.settings.scale_mode),
            ),
            (
                pholix_ui::t!("settings.subtitle_size"),
                format!("{}%", nearest(&SUBTITLE_SIZES, self.settings.subtitle_size)),
            ),
            (
                pholix_ui::t!("settings.subtitle_position"),
                bottom_label(self.settings.subtitle_bottom),
            ),
            (
                pholix_ui::t!("settings.danmaku_size"),
                format!("{}%", nearest(&DANMAKU_SCALES, self.settings.danmaku_scale)),
            ),
            (
                pholix_ui::t!("settings.danmaku_opacity"),
                format!("{}%", nearest(&DANMAKU_ALPHAS, self.settings.danmaku_alpha)),
            ),
            (
                pholix_ui::t!("settings.danmaku_speed"),
                pholix_ui::tf!(
                    "settings.seconds",
                    (
                        "seconds",
                        &nearest(&DANMAKU_SECONDS, self.settings.danmaku_seconds)
                    )
                ),
            ),
            (
                pholix_ui::t!("settings.danmaku_scroll"),
                on_off(self.settings.danmaku_show_scroll),
            ),
            (
                pholix_ui::t!("settings.danmaku_top"),
                on_off(self.settings.danmaku_show_top),
            ),
            (
                pholix_ui::t!("settings.danmaku_bottom"),
                on_off(self.settings.danmaku_show_bottom),
            ),
            (
                pholix_ui::t!("settings.live_across"),
                on_off(self.settings.live_across),
            ),
            (
                pholix_ui::t!("settings.live_change"),
                on_off(self.settings.live_change),
            ),
            (
                pholix_ui::t!("settings.live_invert"),
                on_off(self.settings.live_invert),
            ),
            (
                pholix_ui::t!("settings.boot_live"),
                on_off(self.settings.boot_live),
            ),
            (
                pholix_ui::t!("settings.danmaku_load"),
                on_off(self.settings.danmaku_load),
            ),
            (
                pholix_ui::t!("settings.danmaku_auto"),
                on_off(self.settings.danmaku_auto),
            ),
            (
                pholix_ui::t!("settings.danmaku_spider_first"),
                on_off(self.settings.danmaku_spider_first),
            ),
            (
                pholix_ui::t!("settings.danmaku_api"),
                api_summary(&self.settings),
            ),
            (
                pholix_ui::t!("settings.subtitle_sites"),
                subtitle_services_summary(&self.settings),
            ),
            (
                pholix_ui::t!("settings.subtitle_keys"),
                key_summary(&self.settings),
            ),
            (
                pholix_ui::t!("settings.subtitle_font"),
                font_summary(&self.settings.subtitle_font_file),
            ),
            (pholix_ui::t!("settings.subtitle_font_reset"), String::new()),
            (
                pholix_ui::t!("settings.danmaku_font"),
                font_summary(&self.settings.danmaku_font_file),
            ),
            (pholix_ui::t!("settings.danmaku_font_reset"), String::new()),
            (
                pholix_ui::t!("settings.translate_language"),
                translate_lang_label(&self.settings.subtitle_translate_lang).to_owned(),
            ),
            (
                pholix_ui::t!("settings.translation_services"),
                translation_services_summary(&self.settings),
            ),
            (pholix_ui::t!("settings.cast_device"), String::new()),
            (
                pholix_ui::t!("settings.cast_receive"),
                on_off(self.settings.cast_receive),
            ),
            (
                pholix_ui::t!("settings.remote"),
                on_off(self.settings.remote_enabled),
            ),
            (pholix_ui::t!("settings.export_backup"), String::new()),
            (pholix_ui::t!("settings.import_backup"), String::new()),
            (pholix_ui::t!("settings.clear_history"), String::new()),
            (pholix_ui::t!("settings.clear_favorites"), String::new()),
            (
                pholix_ui::t!("settings.incognito"),
                on_off(self.settings.incognito),
            ),
            (
                pholix_ui::t!("settings.config_url"),
                config_summary(&self.settings),
            ),
            (pholix_ui::t!("settings.reload_config"), String::new()),
            (pholix_ui::t!("settings.plugins"), String::new()),
            (
                pholix_ui::t!("settings.user_agent"),
                ua_summary(&self.settings),
            ),
            (
                pholix_ui::t!("settings.theme"),
                theme_label(self.theme()).to_owned(),
            ),
            (
                pholix_ui::t!("settings.language"),
                pholix_ui::i18n::language_label(&self.settings.language),
            ),
            (
                pholix_ui::t!("settings.auto_update"),
                on_off(self.settings.update),
            ),
            (pholix_ui::t!("settings.check_update"), String::new()),
            (pholix_ui::t!("settings.manage_sources"), String::new()),
            (pholix_ui::t!("settings.license"), String::new()),
            (pholix_ui::t!("settings.export_app_data"), String::new()),
            (pholix_ui::t!("settings.import_app_data"), String::new()),
            (pholix_ui::t!("settings.export_source_data"), String::new()),
            (pholix_ui::t!("settings.import_source_data"), String::new()),
            (pholix_ui::t!("settings.export_all_data"), String::new()),
            (pholix_ui::t!("settings.import_all_data"), String::new()),
            (
                pholix_ui::t!("settings.skip_silence"),
                on_off(self.settings.skip_silence),
            ),
            (
                pholix_ui::t!("settings.hold_speed"),
                format!("{:.1}x", clamp_hold_speed(self.settings.speed_long_press)),
            ),
            (
                pholix_ui::t!("settings.subtitle_color"),
                subtitle_color_text(self.settings.subtitle_color).to_owned(),
            ),
            (
                pholix_ui::t!("settings.subtitle_background"),
                on_off(self.settings.subtitle_background),
            ),
            (
                pholix_ui::t!("settings.subtitle_edge"),
                edge_text(self.settings.subtitle_edge).to_owned(),
            ),
            (
                pholix_ui::t!("settings.danmaku_edge"),
                edge_text(self.settings.danmaku_edge).to_owned(),
            ),
            (
                pholix_ui::t!("settings.danmaku_bold"),
                on_off(self.settings.danmaku_bold),
            ),
            (
                pholix_ui::t!("settings.always_on_top"),
                on_off(self.settings.always_on_top),
            ),
        ];
        let selected = self.cursor_row();
        let mut group_rows = Vec::new();
        for &row in rows_of(self.page) {
            let (name, value) = &rows[row];
            let (value, tone) = if self.confirms(row) {
                (
                    pholix_ui::t!("settings.confirm_again").to_owned(),
                    pholix_ui::RowTone::Danger,
                )
            } else if is_destructive(row) {
                (value.clone(), pholix_ui::RowTone::Danger)
            } else {
                (value.clone(), pholix_ui::RowTone::Normal)
            };
            group_rows.push(pholix_ui::setting_row_toned(
                name,
                &value,
                selected == Some(row),
                tone,
                format!("setting-{row}"),
                theme,
                pholix_ui::Tap::Settings(row),
            ));
        }
        let mut body = col()
            .w_full()
            .max_w(760.0)
            .gap(16.0)
            .child(pholix_ui::card_group(
                &format!("settings-rows-{}", page_label(self.page)),
                group_rows,
                theme,
            ));
        body = body.child(self.footer(theme));
        pholix_ui::page(page_label(self.page), theme, body)
    }

    /// 一级设置：六个分组入口（播放偏好 / 字幕与弹幕 / 内容源 / 直播 / 数据与备份 / 外观与通用）。
    fn main_view(&self, theme: &pholix_ui::Theme) -> El {
        let pal = theme.tv();
        let selected = self.cursor.selected();
        let rows = MAIN_PAGES
            .into_iter()
            .enumerate()
            .map(|(index, page)| {
                pholix_ui::setting_row_icon(
                    page_label(page),
                    "",
                    page_icon(page, pal),
                    selected == Some(index),
                    pholix_ui::RowTone::Normal,
                    format!("settings-group-{index}"),
                    theme,
                    pholix_ui::Tap::SettingsGroup(index),
                )
            })
            .collect();
        let mut body = col()
            .w_full()
            .max_w(760.0)
            .gap(16.0)
            .child(pholix_ui::card_group("settings-groups", rows, theme));
        if pholix_ui::responsive::show_shortcuts() {
            body = body.child(
                text(pholix_ui::t!("settings.help"))
                    .key("settings-help")
                    .w_full()
                    .wrap()
                    .font(pholix_ui::tv::caption_style())
                    .color(pal.ink_faint),
            );
        }
        body = body.child(self.footer(theme));
        pholix_ui::tab_page(pholix_ui::t!("settings.title"), theme, body)
    }

    /// 页脚：一次性提示（备份结果、默认字体等）。
    fn footer(&self, theme: &pholix_ui::Theme) -> El {
        let pal = theme.tv();
        let mut footer = col().w_full().gap(8.0);
        if !self.note.is_empty() {
            footer = footer.child(
                text(self.note.clone())
                    .key("settings-note")
                    .w_full()
                    .wrap()
                    .font(pholix_ui::tv::label_style())
                    .color(pal.ink_muted),
            );
        }
        footer
    }
}

/// 清空记录、恢复备份会覆盖本机数据：需要二次确认并标危险色。
fn is_destructive(row: usize) -> bool {
    matches!(
        row,
        ROW_IMPORT_APP_DATA
            | ROW_IMPORT_SOURCE_DATA
            | ROW_IMPORT_ALL_DATA
            | ROW_IMPORT_BACKUP
            | ROW_CLEAR_HISTORY
            | ROW_CLEAR_FAVORITES
    )
}

/// 字幕翻译目标语言的自称。
fn translate_lang_label(lang: &str) -> &'static str {
    match lang {
        "zh-TW" => "繁體中文",
        "zh-CN" => "简体中文",
        "en" => "English",
        "ja" => "日本語",
        "ko" => "한국어",
        "es" => "Español",
        "fr" => "Français",
        "de" => "Deutsch",
        "pt" => "Português",
        "vi" => "Tiếng Việt",
        "id" => "Bahasa Indonesia",
        "th" => "ไทย",
        _ => "简体中文",
    }
}

/// 字体摘要：显示所选字体文件名，未选时为「默认」。
fn font_summary(file: &str) -> String {
    let file = file.trim();
    if file.is_empty() {
        pholix_ui::t!("settings.default").to_owned()
    } else {
        file.to_owned()
    }
}

/// 地址摘要：只显示 host，避免长 URL/模板撑开设置页。
fn configured_summary(value: &str) -> String {
    let url = value.trim();
    if url.is_empty() {
        return String::new();
    }
    let host = url
        .split("://")
        .nth(1)
        .unwrap_or(url)
        .split('/')
        .next()
        .unwrap_or(url);
    pholix_ui::tf!("settings.configured", ("host", &host))
}

/// 配置地址摘要。
fn config_summary(settings: &Settings) -> String {
    configured_summary(&settings.config_url)
}

/// 弹幕库地址摘要。
fn api_summary(settings: &Settings) -> String {
    configured_summary(&settings.danmaku_api_url)
}

/// 自定义 UA 摘要：只显示是否覆盖，避免长 UA 撑开设置页。
fn ua_summary(settings: &Settings) -> String {
    if settings.user_agent.trim().is_empty() {
        pholix_ui::t!("settings.default").to_owned()
    } else {
        pholix_ui::t!("settings.custom").to_owned()
    }
}

/// 已配置的付费字幕站数量。
#[must_use]
pub fn key_count(settings: &Settings) -> usize {
    usize::from(!settings.subdl_key.trim().is_empty())
        + usize::from(!settings.opensubtitles_key.trim().is_empty())
        + usize::from(!settings.subsource_key.trim().is_empty())
        + usize::from(!settings.assrt_token.trim().is_empty())
}

fn key_summary(settings: &Settings) -> String {
    match key_count(settings) {
        0 => pholix_ui::t!("settings.not_configured").to_owned(),
        count => pholix_ui::tf!("settings.key_count", ("count", &count)),
    }
}

/// `ready/total 可用` 摘要。
fn available_summary(ready: usize, total: usize) -> String {
    pholix_ui::tf!("settings.available", ("ready", &ready), ("total", &total))
}

/// 可用字幕站数量（已启用且 token 有效）。
fn subtitle_services_summary(settings: &Settings) -> String {
    let ready = pholix_subtitle::service::Service::ALL
        .into_iter()
        .filter(|service| settings.subtitle_service_ready(*service))
        .count();
    available_summary(ready, pholix_subtitle::service::Service::ALL.len())
}

/// 可用翻译服务数量（已启用且配置合法）。
fn translation_services_summary(settings: &Settings) -> String {
    let ready = pholix_subtitle::translate::Service::ALL
        .into_iter()
        .filter(|service| settings.translation_service_ready(*service))
        .count();
    available_summary(ready, pholix_subtitle::translate::Service::ALL.len())
}

/// 翻译服务默认启用规则。
fn default_translation_enabled(
    service: pholix_subtitle::translate::Service,
    key: &str,
    endpoint: &str,
) -> bool {
    use pholix_subtitle::translate::Service;
    if !service.has_key() {
        return service != Service::ChatGpt;
    }
    if service == Service::Custom {
        return !endpoint.trim().is_empty();
    }
    !key.trim().is_empty() || (service == Service::OpenAi && !endpoint.trim().is_empty())
}

/// 翻译服务在播放页的尝试顺序：已配置的 AI 服务优先，其次 Google、Index、MyMemory。
fn translation_priority(service: pholix_subtitle::translate::Service) -> u8 {
    use pholix_subtitle::translate::Service;
    match service {
        Service::GoogleGtx => 2,
        Service::IndexTranslate => 3,
        Service::MyMemory => 4,
        _ => 1,
    }
}

/// 翻译服务的显示名。
#[must_use]
pub fn translation_service_label(service: pholix_subtitle::translate::Service) -> &'static str {
    use pholix_subtitle::translate::Service;
    match service {
        Service::DeepL => "DeepL",
        Service::Gemini => "Gemini",
        Service::OpenAi => "OpenAI",
        Service::ChatGpt => "ChatGPT",
        Service::Claude => "Claude",
        Service::DeepSeek => "DeepSeek",
        Service::Doubao => pholix_ui::t!("settings.translation_doubao"),
        Service::Cloudflare => "Cloudflare",
        Service::IndexTranslate => "Index Translate",
        Service::MyMemory => "MyMemory",
        Service::GoogleGtx => pholix_ui::t!("settings.translation_google"),
        Service::Custom => pholix_ui::t!("settings.translation_custom"),
    }
}

/// 配置校验缺失字段的显示名。
fn translation_field_label(field: pholix_subtitle::translate::Field) -> &'static str {
    use pholix_subtitle::translate::Field;
    match field {
        Field::Endpoint => pholix_ui::t!("settings.translation_service_needs_endpoint"),
        Field::Key => pholix_ui::t!("settings.translation_service_needs_key"),
        Field::Model => pholix_ui::t!("settings.translation_service_needs_model"),
    }
}

/// 翻译服务状态摘要。
fn translation_service_status(
    settings: &Settings,
    service: pholix_subtitle::translate::Service,
    chatgpt: Option<&str>,
) -> &'static str {
    use pholix_subtitle::translate::Service;
    if !settings.translation_service_enabled(service) {
        return pholix_ui::t!("settings.translation_service_closed");
    }
    if service == Service::ChatGpt {
        return if chatgpt.is_some() {
            pholix_ui::t!("settings.translation_service_available")
        } else {
            pholix_ui::t!("settings.translation_service_not_signed_in")
        };
    }
    match settings.translation_config(service).validate() {
        None => pholix_ui::t!("settings.translation_service_available"),
        Some(field) => translation_field_label(field),
    }
}

/// 字幕站启用页：九个站点逐行开关，Enter 切换，Esc 返回。
#[derive(Debug)]
pub struct SubtitleServicesState {
    settings: Settings,
    cursor: ListCursor,
    changed: bool,
}

impl SubtitleServicesState {
    #[must_use]
    pub fn new(settings: Settings) -> Self {
        Self {
            settings,
            cursor: ListCursor::new(pholix_subtitle::service::Service::ORDERED.len()),
            changed: false,
        }
    }

    /// 当前设置副本（含已切换的开关）。
    #[must_use]
    pub fn settings(&self) -> Settings {
        self.settings.clone()
    }

    /// 当前选中行的元素键。
    #[must_use]
    pub fn selection_key(&self) -> Option<String> {
        self.cursor
            .selected()
            .map(|index| format!("subtitle-service-{index}"))
    }

    pub fn move_down(&mut self) -> bool {
        self.cursor.move_next()
    }

    pub fn move_up(&mut self) -> bool {
        self.cursor.move_prev()
    }

    pub fn select(&mut self, index: usize) -> bool {
        self.cursor.select(index)
    }

    /// 是否切换过任意站点（宿主据此落盘）。
    #[must_use]
    pub const fn changed(&self) -> bool {
        self.changed
    }

    /// 切换当前站点启用状态。
    pub fn toggle_selected(&mut self) -> bool {
        let Some(service) = pholix_subtitle::service::Service::ORDERED
            .get(self.cursor.index())
            .copied()
        else {
            return false;
        };
        let next = !self.settings.subtitle_service_enabled(service);
        self.settings.set_subtitle_service(service, next);
        self.changed = true;
        true
    }

    #[must_use]
    pub fn view(&self, theme: &pholix_ui::Theme) -> El {
        let pal = theme.tv();
        let index = self.cursor.index();
        let mut service_rows = Vec::new();
        for (row, service) in pholix_subtitle::service::Service::ORDERED
            .into_iter()
            .enumerate()
        {
            let status = if !self.settings.subtitle_service_enabled(service) {
                pholix_ui::t!("settings.subtitle_site_closed")
            } else if service.token_valid(self.settings.subtitle_token(service)) {
                pholix_ui::t!("settings.subtitle_site_enabled")
            } else {
                pholix_ui::t!("settings.subtitle_site_needs_token")
            };
            let label = format!("{}    {status}", service.label());
            service_rows.push(pholix_ui::tap_row(
                &label,
                row == index,
                format!("subtitle-service-{row}"),
                theme,
                pholix_ui::Tap::SubtitleService(row),
            ));
        }
        let mut body = col()
            .w_full()
            .max_w(760.0)
            .gap(16.0)
            .child(
                text(pholix_ui::t!("settings.subtitle_sites_help"))
                    .key("subtitle-services-help")
                    .w_full()
                    .wrap()
                    .font(pholix_ui::tv::badge_style())
                    .color(pal.ink_muted),
            )
            .child(pholix_ui::card_group(
                "subtitle-services-list",
                service_rows,
                theme,
            ));
        if pholix_ui::responsive::show_shortcuts() {
            body = body.child(
                text(pholix_ui::t!("settings.subtitle_sites_footer"))
                    .key("subtitle-services-footer")
                    .w_full()
                    .wrap()
                    .font(pholix_ui::tv::badge_style())
                    .color(pal.ink_muted),
            );
        }
        pholix_ui::page(pholix_ui::t!("settings.subtitle_sites"), theme, body)
    }
}

/// 字幕站密钥编辑页：四个文本输入，Enter 下一项/保存。
#[derive(Debug)]
pub struct SubtitleKeysState {
    edits: [TextEdit; 4],
    focus: usize,
    saved: bool,
}

impl SubtitleKeysState {
    #[must_use]
    pub fn new(settings: &Settings) -> Self {
        Self {
            edits: [
                TextEdit::new(settings.subdl_key.trim()),
                TextEdit::new(settings.opensubtitles_key.trim()),
                TextEdit::new(settings.subsource_key.trim()),
                TextEdit::new(settings.assrt_token.trim()),
            ],
            focus: 0,
            saved: false,
        }
    }

    /// 保存后的四个密钥（SubDL、OpenSubtitles、SubSource、ASSRT）。
    #[must_use]
    pub fn values(&self) -> (String, String, String, String) {
        (
            self.edits[0].text.trim().to_owned(),
            self.edits[1].text.trim().to_owned(),
            self.edits[2].text.trim().to_owned(),
            self.edits[3].text.trim().to_owned(),
        )
    }

    /// 用户已按 Enter 提交；宿主读取 `values` 后丢弃本页。
    #[must_use]
    pub const fn saved(&self) -> bool {
        self.saved
    }

    /// 点击「保存」按钮后提交；由宿主读取 `values` 并关闭本页。
    pub fn mark_saved(&mut self) {
        self.saved = true;
    }

    /// 遥控端 `setting` 动作：按服务名替换密钥并立即提交保存。
    ///
    /// 支持 `subdl`、`opensubtitles`、`subsource`、`assrt`（忽略大小写）。
    pub fn apply_setting(&mut self, name: &str, text: &str) -> bool {
        let index = match name.trim().to_ascii_lowercase().as_str() {
            "subdl" => 0,
            "opensubtitles" => 1,
            "subsource" => 2,
            "assrt" => 3,
            _ => return false,
        };
        self.edits[index] = TextEdit::new(text.trim());
        self.focus = index;
        self.saved = true;
        true
    }

    fn move_focus(&mut self, delta: isize) -> bool {
        let next = (self.focus as isize + delta).rem_euclid(self.edits.len() as isize) as usize;
        if next == self.focus {
            return false;
        }
        self.focus = next;
        true
    }

    fn activate(&mut self) -> bool {
        if self.focus + 1 < self.edits.len() {
            self.focus += 1;
        } else {
            self.saved = true;
        }
        true
    }

    #[must_use]
    pub fn view(&self, theme: &pholix_ui::Theme) -> El {
        self.view_in::<Self>(theme, |state| Some(state))
    }

    /// 嵌入根状态（`AppState`）时使用：输入事件与焦点按 `access` 投影到本状态。
    #[must_use]
    pub fn view_in<S: 'static>(
        &self,
        theme: &pholix_ui::Theme,
        access: fn(&mut S) -> Option<&mut Self>,
    ) -> El {
        let pal = theme.tv();
        let labels = [
            pholix_ui::t!("settings.subtitle_key_subdl"),
            pholix_ui::t!("settings.subtitle_key_opensubtitles"),
            pholix_ui::t!("settings.subtitle_key_subsource"),
            pholix_ui::t!("settings.subtitle_key_assrt"),
        ];
        let mut body = col().w_full().max_w(760.0).gap(16.0);
        body = body.child(
            text(pholix_ui::t!("settings.subtitle_keys_help"))
                .key("keys-help")
                .w_full()
                .wrap()
                .font(pholix_ui::tv::caption_style())
                .color(pal.ink_muted),
        );
        for (index, label) in labels.into_iter().enumerate() {
            let focused = index == self.focus;
            body = body.child(
                text(label)
                    .key(format!("keys-label-{index}"))
                    .font(pholix_ui::tv::group_style())
                    .color(if focused { pal.ink } else { pal.ink_muted }),
            );
            body = body.child(pholix_ui::field_box_state(
                text_input(&self.edits[index], pholix_ui::tv::body_style().lh(24.0))
                    .key(format!("keys-field-{index}"))
                    .w_full()
                    .label(label)
                    .color(pal.ink)
                    .on_edit_opt(move |root: &mut S| {
                        access(root).map(|state| &mut state.edits[index])
                    })
                    .on_input_key(move |root: &mut S, event: &KeyEvent, _tx: &mut Tx| {
                        let Some(state) = access(root) else {
                            return false;
                        };
                        match event.key {
                            Key::Down => state.move_focus(1),
                            Key::Up => state.move_focus(-1),
                            Key::Enter => state.activate(),
                            _ => false,
                        }
                    }),
                theme,
                index == self.focus,
            ));
        }
        body = body.child(row().w_full().gap(12.0).child(pholix_ui::tap_button(
            pholix_ui::t!("settings.save"),
            "keys-save".to_owned(),
            theme,
            pholix_ui::Tap::SaveEdit,
        )));
        if pholix_ui::responsive::show_shortcuts() {
            body = body.child(
                text(pholix_ui::t!("settings.subtitle_keys_footer"))
                    .key("keys-footer")
                    .w_full()
                    .wrap()
                    .font(pholix_ui::tv::caption_style())
                    .color(pal.ink_faint),
            );
        }
        pholix_ui::page(pholix_ui::t!("settings.subtitle_keys"), theme, body)
    }
}

/// 翻译服务页动作；宿主负责落盘或打开编辑页。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TranslationServicesAction {
    /// 启用开关变化，需要保存。
    Changed,
    /// 编辑某个服务的地址/密钥/模型。
    Edit(pholix_subtitle::translate::Service),
    /// 打开 ChatGPT 账号页。
    ChatGpt,
}

/// 翻译服务列表页：十二个服务逐行显示状态，左右/Enter 切换，Enter 在可配置服务上进入编辑。
#[derive(Debug)]
pub struct TranslationServicesState {
    settings: Settings,
    cursor: ListCursor,
    action: Option<TranslationServicesAction>,
    sorting: bool,
    note: String,
    chatgpt: Option<String>,
}

impl TranslationServicesState {
    #[must_use]
    pub fn new(settings: Settings) -> Self {
        Self {
            settings,
            cursor: ListCursor::new(pholix_subtitle::translate::Service::ALL.len()),
            action: None,
            sorting: false,
            note: String::new(),
            chatgpt: None,
        }
    }

    /// 设置当前 ChatGPT 账号显示名；`None` 表示未登录。
    pub fn set_chatgpt_account(&mut self, active: Option<String>) {
        self.chatgpt = active;
    }

    /// 某个服务的状态摘要（列表行与测试共用）。
    #[must_use]
    pub fn service_status(&self, service: pholix_subtitle::translate::Service) -> &'static str {
        translation_service_status(&self.settings, service, self.chatgpt.as_deref())
    }

    /// 是否正在自动测速排序。
    pub fn set_sorting(&mut self, sorting: bool) {
        self.sorting = sorting;
    }

    #[must_use]
    pub const fn sorting(&self) -> bool {
        self.sorting
    }

    /// 一次性提示（自动排序结果等）。
    pub fn set_note(&mut self, note: impl Into<String>) {
        self.note = note.into();
    }

    #[must_use]
    pub fn settings(&self) -> Settings {
        self.settings.clone()
    }

    /// 用最新设置覆盖本页副本（编辑页返回时同步）。
    pub fn replace_settings(&mut self, settings: Settings) {
        self.settings = settings;
    }

    /// 当前选中行的元素键。
    #[must_use]
    pub fn selection_key(&self) -> Option<String> {
        self.cursor
            .selected()
            .map(|index| format!("translation-service-{index}"))
    }

    pub fn move_down(&mut self) -> bool {
        self.cursor.move_next()
    }

    pub fn move_up(&mut self) -> bool {
        self.cursor.move_prev()
    }

    pub fn select(&mut self, index: usize) -> bool {
        self.cursor.select(index)
    }

    #[must_use]
    pub fn take_action(&mut self) -> Option<TranslationServicesAction> {
        self.action.take()
    }

    /// 按当前优先级排列的服务列表（列表行与选中项共用）。
    #[must_use]
    pub fn ordered_services(&self) -> Vec<pholix_subtitle::translate::Service> {
        self.settings.translation_service_order()
    }

    fn selected_service(&self) -> Option<pholix_subtitle::translate::Service> {
        self.ordered_services().get(self.cursor.index()).copied()
    }

    /// 切换当前服务启用状态。
    pub fn toggle_selected(&mut self) -> bool {
        let Some(service) = self.selected_service() else {
            return false;
        };
        let next = !self.settings.translation_service_enabled(service);
        self.settings.set_translation_enabled(service, next);
        self.action = Some(TranslationServicesAction::Changed);
        true
    }

    /// 左右键：开关当前服务。
    pub fn cycle(&mut self, _step: i32) -> bool {
        self.toggle_selected()
    }

    /// 把当前选中服务上移/下移一位，光标跟随该服务；测速中不重排。
    pub fn move_selected(&mut self, delta: isize) -> bool {
        if self.sorting {
            return false;
        }
        let Some(service) = self.selected_service() else {
            return false;
        };
        if !self.settings.move_translation_service(service, delta) {
            return false;
        }
        let index = self.cursor.index();
        self.cursor
            .select(index.checked_add_signed(delta).unwrap_or(index));
        self.action = Some(TranslationServicesAction::Changed);
        true
    }

    /// Enter：ChatGPT 进入账号页，有地址/密钥/模型的服务进入编辑，其余切换开关。
    pub fn activate(&mut self) -> bool {
        let Some(service) = self.selected_service() else {
            return false;
        };
        if service == pholix_subtitle::translate::Service::ChatGpt {
            self.action = Some(TranslationServicesAction::ChatGpt);
            true
        } else if service.has_key() || service.has_model() {
            self.action = Some(TranslationServicesAction::Edit(service));
            true
        } else {
            self.toggle_selected()
        }
    }

    #[must_use]
    pub fn view(&self, theme: &pholix_ui::Theme) -> El {
        let pal = theme.tv();
        let index = self.cursor.index();
        let mut service_rows = Vec::new();
        for (row, service) in self.ordered_services().into_iter().enumerate() {
            let status = self.service_status(service);
            let label = format!("{}    {status}", translation_service_label(service));
            service_rows.push(pholix_ui::tap_row(
                &label,
                row == index,
                format!("translation-service-{row}"),
                theme,
                pholix_ui::Tap::TranslationService(row),
            ));
        }
        let mut body = col()
            .w_full()
            .max_w(760.0)
            .gap(16.0)
            .child(
                text(pholix_ui::t!("settings.translation_services_help"))
                    .key("translation-services-help")
                    .w_full()
                    .wrap()
                    .font(pholix_ui::tv::badge_style())
                    .color(pal.ink_muted),
            )
            .child(pholix_ui::card_group(
                "translation-services-list",
                service_rows,
                theme,
            ));
        if self.sorting {
            body = body.child(
                text(pholix_ui::t!("settings.translation_services_sorting"))
                    .key("translation-services-sorting")
                    .w_full()
                    .wrap()
                    .font(pholix_ui::tv::badge_style())
                    .color(pal.ink_muted),
            );
        } else {
            body = body.child(
                row()
                    .gap(8.0)
                    .child(pholix_ui::tap_button(
                        pholix_ui::t!("settings.translation_move_up"),
                        "translation-move-up".to_owned(),
                        theme,
                        pholix_ui::Tap::TranslationMoveUp,
                    ))
                    .child(pholix_ui::tap_button(
                        pholix_ui::t!("settings.translation_move_down"),
                        "translation-move-down".to_owned(),
                        theme,
                        pholix_ui::Tap::TranslationMoveDown,
                    ))
                    .child(pholix_ui::tap_button(
                        pholix_ui::t!("settings.translation_auto_sort"),
                        "translation-autosort".to_owned(),
                        theme,
                        pholix_ui::Tap::TranslationAutoSort,
                    )),
            );
        }
        if !self.note.is_empty() {
            body = body.child(
                text(self.note.clone())
                    .key("translation-services-note")
                    .w_full()
                    .wrap()
                    .font(pholix_ui::tv::badge_style())
                    .color(pal.ink_muted),
            );
        }
        if pholix_ui::responsive::show_shortcuts() {
            body = body.child(
                text(pholix_ui::t!("settings.translation_services_footer"))
                    .key("translation-services-footer")
                    .font(pholix_ui::tv::badge_style())
                    .color(pal.ink_muted),
            );
        }
        pholix_ui::page(pholix_ui::t!("settings.translation_services"), theme, body)
    }
}

/// ChatGPT 账号页的动作。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ChatGptAccountAction {
    /// 登录：`Some(client_id)` 用已保存账号重新登录，`None` 登录另一个账号。
    SignIn(Option<String>),
    /// 取消正在进行的登录。
    Cancel,
    /// 退出当前账号。
    SignOut,
    /// 在浏览器打开用量页面。
    Usage,
}

/// ChatGPT 账号页：显示当前账号、已保存账号与登录/退出操作。
#[derive(Debug)]
pub struct ChatGptAccountState {
    active: Option<String>,
    profiles: Vec<(String, String)>,
    signing_in: bool,
    signing_out: bool,
    note: String,
    action: Option<ChatGptAccountAction>,
}

impl Default for ChatGptAccountState {
    fn default() -> Self {
        Self::new()
    }
}

impl ChatGptAccountState {
    #[must_use]
    pub fn new() -> Self {
        Self {
            active: None,
            profiles: Vec::new(),
            signing_in: false,
            signing_out: false,
            note: String::new(),
            action: None,
        }
    }

    /// 同步当前账号显示名与已保存账号（`client_id`、显示名）。
    pub fn set_account(&mut self, active: Option<String>, profiles: Vec<(String, String)>) {
        self.active = active;
        self.profiles = profiles;
    }

    pub fn set_signing_in(&mut self, signing: bool) {
        self.signing_in = signing;
    }

    #[must_use]
    pub const fn signing_in(&self) -> bool {
        self.signing_in
    }

    pub fn set_signing_out(&mut self, signing: bool) {
        self.signing_out = signing;
    }

    #[must_use]
    pub const fn signing_out(&self) -> bool {
        self.signing_out
    }

    pub fn set_note(&mut self, note: impl Into<String>) {
        self.note = note.into();
    }

    #[must_use]
    pub fn active(&self) -> Option<&str> {
        self.active.as_deref()
    }

    #[must_use]
    pub fn profiles(&self) -> &[(String, String)] {
        &self.profiles
    }

    #[must_use]
    pub fn take_action(&mut self) -> Option<ChatGptAccountAction> {
        self.action.take()
    }

    /// 登录新账号（或「另一个账号」）。
    pub fn sign_in_new(&mut self) -> bool {
        if self.signing_in || self.signing_out {
            return false;
        }
        self.action = Some(ChatGptAccountAction::SignIn(None));
        true
    }

    /// 用已保存的账号重新登录。
    pub fn sign_in_profile(&mut self, index: usize) -> bool {
        if self.signing_in || self.signing_out {
            return false;
        }
        let Some((client_id, _)) = self.profiles.get(index) else {
            return false;
        };
        self.action = Some(ChatGptAccountAction::SignIn(Some(client_id.clone())));
        true
    }

    /// 取消正在进行的登录。
    pub fn cancel(&mut self) -> bool {
        if !self.signing_in {
            return false;
        }
        self.action = Some(ChatGptAccountAction::Cancel);
        true
    }

    /// 退出当前账号。
    pub fn sign_out(&mut self) -> bool {
        if self.signing_in || self.signing_out || self.active.is_none() {
            return false;
        }
        self.action = Some(ChatGptAccountAction::SignOut);
        true
    }

    /// 打开用量页面。
    pub fn open_usage(&mut self) -> bool {
        if self.active.is_none() {
            return false;
        }
        self.action = Some(ChatGptAccountAction::Usage);
        true
    }

    #[must_use]
    pub fn view(&self, theme: &pholix_ui::Theme) -> El {
        let pal = theme.tv();
        let mut body = col().w_full().max_w(760.0).gap(16.0).child(
            text(pholix_ui::t!("settings.chatgpt_help"))
                .key("chatgpt-account-help")
                .font(pholix_ui::tv::badge_style())
                .color(pal.ink_muted),
        );
        let status = match &self.active {
            Some(label) => pholix_ui::tf!("settings.chatgpt_current_account", ("account", label)),
            None => pholix_ui::t!("settings.chatgpt_not_signed_in").to_owned(),
        };
        body = body.child(
            text(status)
                .key("chatgpt-account-status")
                .font(pholix_ui::tv::caption_style())
                .color(pal.ink),
        );
        if self.signing_in {
            body = body.child(
                text(pholix_ui::t!("settings.chatgpt_signing_in"))
                    .key("chatgpt-signing-in")
                    .font(pholix_ui::tv::badge_style())
                    .color(pal.ink_muted),
            );
        }
        if self.signing_out {
            body = body.child(
                text(pholix_ui::t!("settings.chatgpt_signing_out"))
                    .key("chatgpt-signing-out")
                    .font(pholix_ui::tv::badge_style())
                    .color(pal.ink_muted),
            );
        }
        let profile_rows: Vec<El> = self
            .profiles
            .iter()
            .enumerate()
            .map(|(index, (_, label))| {
                let selected = self.active.as_deref() == Some(label.as_str());
                pholix_ui::tap_row(
                    label,
                    selected,
                    format!("chatgpt-profile-{index}"),
                    theme,
                    pholix_ui::Tap::ChatGptProfile(index),
                )
            })
            .collect();
        if !profile_rows.is_empty() {
            body = body.child(pholix_ui::card_group(
                "chatgpt-profiles",
                profile_rows,
                theme,
            ));
        }
        let mut actions = row().gap(8.0);
        if self.signing_in {
            actions = actions.child(pholix_ui::tap_button(
                pholix_ui::t!("settings.chatgpt_cancel_sign_in"),
                "chatgpt-cancel".to_owned(),
                theme,
                pholix_ui::Tap::ChatGptCancel,
            ));
        } else if !self.signing_out {
            actions = actions.child(pholix_ui::tap_button(
                pholix_ui::t!("settings.chatgpt_sign_in"),
                "chatgpt-sign-in".to_owned(),
                theme,
                pholix_ui::Tap::ChatGptSignIn,
            ));
            if self.active.is_some() {
                actions = actions.child(pholix_ui::tap_button(
                    pholix_ui::t!("settings.chatgpt_sign_out"),
                    "chatgpt-sign-out".to_owned(),
                    theme,
                    pholix_ui::Tap::ChatGptSignOut,
                ));
                actions = actions.child(pholix_ui::tap_button(
                    pholix_ui::t!("settings.chatgpt_usage"),
                    "chatgpt-usage".to_owned(),
                    theme,
                    pholix_ui::Tap::ChatGptUsage,
                ));
            }
        }
        body = body.child(actions);
        if !self.note.is_empty() {
            body = body.child(
                text(self.note.clone())
                    .key("chatgpt-account-note")
                    .font(pholix_ui::tv::badge_style())
                    .color(pal.ink_muted),
            );
        }
        if pholix_ui::responsive::show_shortcuts() {
            body = body.child(
                text(pholix_ui::t!("settings.chatgpt_footer"))
                    .key("chatgpt-account-footer")
                    .font(pholix_ui::tv::badge_style())
                    .color(pal.ink_muted),
            );
        }
        pholix_ui::page(pholix_ui::t!("settings.chatgpt_title"), theme, body)
    }
}

/// 翻译服务编辑页的字段类别。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum TranslationFieldKind {
    Endpoint,
    Key,
    Model,
}

#[derive(Debug)]
struct TranslationFieldEdit {
    kind: TranslationFieldKind,
    label: &'static str,
    key: &'static str,
    help: String,
    edit: TextEdit,
}

/// 翻译服务编辑页：按服务能力展示地址/密钥/模型，Enter 下一项/保存。
#[derive(Debug)]
pub struct TranslationServiceEditState {
    service: pholix_subtitle::translate::Service,
    fields: Vec<TranslationFieldEdit>,
    models: Vec<String>,
    loading_models: bool,
    testing: bool,
    test_result: Option<Result<String, String>>,
    focus: usize,
    saved: bool,
}

impl TranslationServiceEditState {
    #[must_use]
    pub fn new(
        service: pholix_subtitle::translate::Service,
        setting: &TranslationServiceSetting,
    ) -> Self {
        use pholix_subtitle::translate::{Config, Service};
        let mut fields = Vec::new();
        if service.has_key() {
            let config = Config::new(service, "", &setting.key, "");
            let help = match service {
                Service::Cloudflare => {
                    pholix_ui::t!("settings.translation_endpoint_help_cloudflare").to_owned()
                }
                Service::Custom => {
                    pholix_ui::t!("settings.translation_endpoint_help_custom").to_owned()
                }
                _ => pholix_ui::tf!(
                    "settings.translation_endpoint_help_default",
                    ("endpoint", &config.default_endpoint())
                ),
            };
            fields.push(TranslationFieldEdit {
                kind: TranslationFieldKind::Endpoint,
                label: pholix_ui::t!("settings.translation_endpoint_label"),
                key: "translation-endpoint-field",
                help,
                edit: TextEdit::new(setting.endpoint.trim()),
            });
            let key_help = if service == Service::Custom {
                pholix_ui::t!("settings.translation_key_help_custom").to_owned()
            } else if service == Service::OpenAi {
                pholix_ui::t!("settings.translation_key_help_openai").to_owned()
            } else {
                pholix_ui::t!("settings.translation_key_help").to_owned()
            };
            fields.push(TranslationFieldEdit {
                kind: TranslationFieldKind::Key,
                label: pholix_ui::t!("settings.translation_key_label"),
                key: "translation-key-field",
                help: key_help,
                edit: TextEdit::new(setting.key.trim()),
            });
        }
        if service.has_model() {
            let config = Config::new(service, &setting.endpoint, &setting.key, "");
            let default_model = config.default_model();
            let help = if default_model.is_empty() {
                pholix_ui::t!("settings.translation_model_help_required").to_owned()
            } else {
                pholix_ui::tf!(
                    "settings.translation_model_help_default",
                    ("model", &default_model)
                )
            };
            fields.push(TranslationFieldEdit {
                kind: TranslationFieldKind::Model,
                label: pholix_ui::t!("settings.translation_model_label"),
                key: "translation-model-field",
                help,
                edit: TextEdit::new(setting.model.trim()),
            });
        }
        Self {
            service,
            fields,
            models: Vec::new(),
            loading_models: false,
            testing: false,
            test_result: None,
            focus: 0,
            saved: false,
        }
    }

    /// 用当前输入构造配置并开始测试；配置不完整时直接记录失败原因。
    pub fn start_test(&mut self) -> Option<pholix_subtitle::translate::Config> {
        if self.testing {
            return None;
        }
        let config = pholix_subtitle::translate::Config::new(
            self.service,
            &self.endpoint(),
            &self.key(),
            &self.model(),
        )
        .with_resolved_model();
        if let Some(field) = config.validate() {
            self.test_result = Some(Err(pholix_ui::tf!(
                "settings.translation_incomplete",
                ("field", &translation_field_label(field))
            )));
            return None;
        }
        self.testing = true;
        self.test_result = None;
        Some(config)
    }

    /// 记录测试结果。
    pub fn finish_test(&mut self, result: Result<String, String>) {
        self.testing = false;
        self.test_result = Some(result);
    }

    /// 是否正在测试。
    #[must_use]
    pub const fn testing(&self) -> bool {
        self.testing
    }

    /// 最近一次测试结果；未测试时为 `None`。
    #[must_use]
    pub fn test_result(&self) -> Option<&Result<String, String>> {
        self.test_result.as_ref()
    }

    /// 标记是否正在获取模型列表。
    pub fn set_models_loading(&mut self, loading: bool) {
        self.loading_models = loading;
    }

    /// 接收模型探测结果；空列表也会清掉加载状态。
    pub fn set_models(&mut self, models: Vec<String>) {
        self.models = models;
        self.loading_models = false;
    }

    /// 当前可选的模型列表。
    #[must_use]
    pub fn models(&self) -> &[String] {
        &self.models
    }

    /// 选中模型列表中的一项，填入模型输入框。
    pub fn select_model(&mut self, index: usize) -> bool {
        let Some(model) = self.models.get(index).cloned() else {
            return false;
        };
        let Some(field) = self
            .fields
            .iter_mut()
            .find(|field| field.kind == TranslationFieldKind::Model)
        else {
            return false;
        };
        field.edit = TextEdit::new(&model);
        true
    }

    #[must_use]
    pub const fn service(&self) -> pholix_subtitle::translate::Service {
        self.service
    }

    fn value(&self, kind: TranslationFieldKind) -> String {
        self.fields
            .iter()
            .find(|field| field.kind == kind)
            .map_or_else(String::new, |field| field.edit.text.trim().to_owned())
    }

    /// 地址输入；服务不支持自定义地址时为空串。
    #[must_use]
    pub fn endpoint(&self) -> String {
        self.value(TranslationFieldKind::Endpoint)
    }

    /// 密钥输入；免密钥服务为空串。
    #[must_use]
    pub fn key(&self) -> String {
        self.value(TranslationFieldKind::Key)
    }

    /// 模型输入；无模型服务为空串。
    #[must_use]
    pub fn model(&self) -> String {
        self.value(TranslationFieldKind::Model)
    }

    #[must_use]
    pub const fn saved(&self) -> bool {
        self.saved
    }

    /// 点击「保存」按钮后提交；由宿主保存配置并关闭编辑页。
    pub fn mark_saved(&mut self) {
        self.saved = true;
    }

    fn move_focus(&mut self, delta: isize) -> bool {
        if self.fields.is_empty() {
            return false;
        }
        let next = (self.focus as isize + delta).rem_euclid(self.fields.len() as isize) as usize;
        if next == self.focus {
            return false;
        }
        self.focus = next;
        true
    }

    /// Enter：切到下一字段，最后一个字段时提交保存。
    pub fn activate(&mut self) -> bool {
        if self.focus + 1 < self.fields.len() {
            self.focus += 1;
        } else {
            self.saved = true;
        }
        true
    }

    #[must_use]
    pub fn view(&self, theme: &pholix_ui::Theme) -> El {
        self.view_in::<Self>(theme, |state| Some(state))
    }

    /// 嵌入根状态（`AppState`）时使用：输入事件与焦点按 `access` 投影到本状态。
    #[must_use]
    pub fn view_in<S: 'static>(
        &self,
        theme: &pholix_ui::Theme,
        access: fn(&mut S) -> Option<&mut Self>,
    ) -> El {
        let pal = theme.tv();
        let help = self
            .fields
            .get(self.focus)
            .map_or(pholix_ui::t!("settings.translation_edit_empty"), |field| {
                field.help.as_str()
            });
        let mut body = col().w_full().max_w(760.0).gap(16.0).child(
            text(help.to_owned())
                .key("translation-edit-help")
                .w_full()
                .wrap()
                .font(pholix_ui::tv::caption_style())
                .color(pal.ink_muted),
        );
        for (index, field) in self.fields.iter().enumerate() {
            let focused = index == self.focus;
            body = body.child(
                text(field.label)
                    .key(format!("translation-label-{index}"))
                    .font(pholix_ui::tv::group_style())
                    .color(if focused { pal.ink } else { pal.ink_muted }),
            );
            body = body.child(pholix_ui::field_box_state(
                text_input(&field.edit, pholix_ui::tv::body_style().lh(24.0))
                    .key(field.key)
                    .w_full()
                    .label(field.label.to_owned())
                    .color(pal.ink)
                    .on_edit_opt(move |root: &mut S| {
                        access(root).map(|state| &mut state.fields[index].edit)
                    })
                    .on_input_key(move |root: &mut S, event: &KeyEvent, _tx: &mut Tx| {
                        let Some(state) = access(root) else {
                            return false;
                        };
                        match event.key {
                            Key::Down => state.move_focus(1),
                            Key::Up => state.move_focus(-1),
                            Key::Enter => state.activate(),
                            _ => false,
                        }
                    }),
                theme,
                focused,
            ));
        }
        if !self.fields.is_empty() {
            body = body.child(pholix_ui::tap_button(
                if self.testing {
                    pholix_ui::t!("settings.translation_testing")
                } else {
                    pholix_ui::t!("settings.translation_test")
                },
                "translation-test".to_owned(),
                theme,
                pholix_ui::Tap::TranslationTest,
            ));
        }
        if let Some(result) = &self.test_result {
            let message = match result {
                Ok(translation) => {
                    pholix_ui::tf!("settings.translation_test_passed", ("result", translation))
                }
                Err(error) => {
                    pholix_ui::tf!("settings.translation_test_failed", ("error", error))
                }
            };
            body = body.child(
                text(message)
                    .key("translation-test-result")
                    .font(pholix_ui::tv::badge_style())
                    .color(pal.ink),
            );
        }
        if self.service.has_model() {
            if self.models.is_empty() {
                if self.loading_models {
                    body = body.child(
                        text(pholix_ui::t!("settings.translation_models_loading"))
                            .key("translation-models-loading")
                            .font(pholix_ui::tv::badge_style())
                            .color(pal.ink_muted),
                    );
                }
            } else {
                body = body.child(
                    text(pholix_ui::t!("settings.translation_models_help"))
                        .key("translation-models-help")
                        .font(pholix_ui::tv::badge_style())
                        .color(pal.ink_muted),
                );
                let model_rows: Vec<El> = self
                    .models
                    .iter()
                    .enumerate()
                    .map(|(index, model)| {
                        let selected = self.model() == *model;
                        pholix_ui::tap_row(
                            model,
                            selected,
                            format!("translation-model-{index}"),
                            theme,
                            pholix_ui::Tap::TranslationModel(index),
                        )
                    })
                    .collect();
                body = body.child(pholix_ui::card_group(
                    "translation-models",
                    model_rows,
                    theme,
                ));
            }
        }
        body = body.child(row().w_full().gap(12.0).child(pholix_ui::tap_button(
            pholix_ui::t!("settings.save"),
            "translation-save".to_owned(),
            theme,
            pholix_ui::Tap::SaveEdit,
        )));
        if pholix_ui::responsive::show_shortcuts() {
            body = body.child(
                text(pholix_ui::t!("settings.translation_edit_footer"))
                    .key("translation-edit-footer")
                    .font(pholix_ui::tv::caption_style())
                    .color(pal.ink_faint),
            );
        }
        pholix_ui::page(
            &pholix_ui::tf!(
                "settings.translation_edit_title",
                ("service", &translation_service_label(self.service))
            ),
            theme,
            body,
        )
    }
}

/// 单行文本设置页的类别。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TextSettingKind {
    ConfigUrl,
    UserAgent,
    DanmakuApiUrl,
}

/// 单行文本设置页：Enter 保存，Esc 返回由宿主处理。
#[derive(Debug)]
pub struct TextSettingState {
    kind: TextSettingKind,
    edit: TextEdit,
    saved: bool,
}

impl TextSettingState {
    #[must_use]
    pub fn config_url(url: &str) -> Self {
        Self::new(TextSettingKind::ConfigUrl, url)
    }

    #[must_use]
    pub fn user_agent(value: &str) -> Self {
        Self::new(TextSettingKind::UserAgent, value)
    }

    #[must_use]
    pub fn danmaku_api_url(value: &str) -> Self {
        Self::new(TextSettingKind::DanmakuApiUrl, value)
    }

    fn new(kind: TextSettingKind, value: &str) -> Self {
        Self {
            kind,
            edit: TextEdit::new(value.trim()),
            saved: false,
        }
    }

    #[must_use]
    pub const fn kind(&self) -> TextSettingKind {
        self.kind
    }

    /// 去掉首尾空白后的当前输入。
    #[must_use]
    pub fn value(&self) -> String {
        self.edit.text.trim().to_owned()
    }

    #[must_use]
    pub const fn saved(&self) -> bool {
        self.saved
    }

    /// 点击「保存」按钮后提交；由宿主读取内容并关闭本页。
    pub fn mark_saved(&mut self) {
        self.saved = true;
    }

    fn copy(&self) -> (&'static str, &'static str, &'static str, &'static str) {
        match self.kind {
            TextSettingKind::ConfigUrl => (
                pholix_ui::t!("settings.config_url"),
                "config",
                pholix_ui::t!("settings.config_url_help"),
                pholix_ui::t!("settings.config_url_footer"),
            ),
            TextSettingKind::UserAgent => (
                pholix_ui::t!("settings.user_agent"),
                "ua",
                pholix_ui::t!("settings.user_agent_help"),
                pholix_ui::t!("settings.user_agent_footer"),
            ),
            TextSettingKind::DanmakuApiUrl => (
                pholix_ui::t!("settings.danmaku_api"),
                "danmaku-api",
                pholix_ui::t!("settings.danmaku_api_help"),
                pholix_ui::t!("settings.danmaku_api_footer"),
            ),
        }
    }

    #[must_use]
    pub fn view(&self, theme: &pholix_ui::Theme) -> El {
        self.view_in::<Self>(theme, |state| Some(state))
    }

    /// 嵌入根状态（`AppState`）时使用：输入事件按 `access` 投影到本状态。
    #[must_use]
    pub fn view_in<S: 'static>(
        &self,
        theme: &pholix_ui::Theme,
        access: fn(&mut S) -> Option<&mut Self>,
    ) -> El {
        let pal = theme.tv();
        let (title, key, help, footer) = self.copy();
        let mut body = col()
            .w_full()
            .max_w(760.0)
            .gap(16.0)
            .child(
                text(help)
                    .key(format!("{key}-help"))
                    .w_full()
                    .wrap()
                    .font(pholix_ui::tv::caption_style())
                    .color(pal.ink_muted),
            )
            .child(pholix_ui::field_box_state(
                text_input(&self.edit, pholix_ui::tv::body_style().lh(24.0))
                    .key(format!("{key}-field"))
                    .w_full()
                    .label(title.to_owned())
                    .color(pal.ink)
                    .on_edit_opt(move |root: &mut S| access(root).map(|state| &mut state.edit))
                    .on_input_key(move |root: &mut S, event: &KeyEvent, _tx: &mut Tx| {
                        let Some(state) = access(root) else {
                            return false;
                        };
                        if event.key == Key::Enter {
                            state.saved = true;
                            return true;
                        }
                        false
                    }),
                theme,
                true,
            ))
            .child({
                let mut actions = row().w_full().gap(12.0).child(pholix_ui::tap_button(
                    pholix_ui::t!("settings.save"),
                    format!("{key}-save"),
                    theme,
                    pholix_ui::Tap::SaveEdit,
                ));
                // 剪贴板导入只对配置地址有意义；首页空态不再堆第三个按钮。
                if self.kind == TextSettingKind::ConfigUrl {
                    actions = actions.child(pholix_ui::tap_button(
                        pholix_ui::t!("home.empty_action_paste"),
                        "config-paste".to_owned(),
                        theme,
                        pholix_ui::Tap::PasteConfig,
                    ));
                }
                actions
            });
        if pholix_ui::responsive::show_shortcuts() {
            body = body.child(
                text(footer)
                    .key(format!("{key}-footer"))
                    .font(pholix_ui::tv::caption_style())
                    .color(pal.ink_faint),
            );
        }
        pholix_ui::page(title, theme, body)
    }
}

/// 吸附到最近档位。
fn theme_label(theme: u8) -> &'static str {
    match theme {
        1 => pholix_ui::t!("settings.theme_dark"),
        2 => pholix_ui::t!("settings.theme_light"),
        _ => pholix_ui::t!("language.follow_system"),
    }
}

fn nearest(values: &[u8], value: u8) -> u8 {
    values
        .iter()
        .copied()
        .min_by_key(|candidate| candidate.abs_diff(value))
        .unwrap_or(value)
}

/// 字幕边线样式的显示文案。
fn edge_text(edge: u8) -> &'static str {
    match edge.min(3) {
        1 => pholix_ui::t!("settings.edge_outline"),
        2 => pholix_ui::t!("settings.edge_shadow"),
        3 => pholix_ui::t!("settings.edge_outline_shadow"),
        _ => pholix_ui::t!("settings.edge_none"),
    }
}

/// 字幕文字颜色档位的显示文案。
fn subtitle_color_text(color: u8) -> &'static str {
    match color.min(3) {
        1 => pholix_ui::t!("settings.color_yellow"),
        2 => pholix_ui::t!("settings.color_green"),
        3 => pholix_ui::t!("settings.color_blue"),
        _ => pholix_ui::t!("settings.color_white"),
    }
}

/// 长按倍速合法区间与步长。
pub const HOLD_SPEED_MIN: f32 = 2.0;
pub const HOLD_SPEED_MAX: f32 = 5.0;
pub const HOLD_SPEED_STEP: f32 = 0.5;

/// 把任意倍速夹进长按档位：2.0–5.0，四舍五入到 0.5。
#[must_use]
pub fn clamp_hold_speed(speed: f32) -> f32 {
    let steps = ((speed - HOLD_SPEED_MIN) / HOLD_SPEED_STEP).round();
    (HOLD_SPEED_MIN + steps * HOLD_SPEED_STEP).clamp(HOLD_SPEED_MIN, HOLD_SPEED_MAX)
}

/// 在档位表中循环。
fn cycle(values: &[u8], value: u8, step: i32) -> u8 {
    let index = values
        .iter()
        .position(|candidate| *candidate == nearest(values, value))
        .unwrap_or(0);
    values[(index as i32 + step).rem_euclid(values.len() as i32) as usize]
}

fn bottom_label(bottom: u8) -> String {
    match nearest(&SUBTITLE_BOTTOMS, bottom) {
        20 => pholix_ui::t!("settings.position_low"),
        32 => pholix_ui::t!("settings.position_lower"),
        44 => pholix_ui::t!("settings.default"),
        60 => pholix_ui::t!("settings.position_higher"),
        _ => pholix_ui::t!("settings.position_high"),
    }
    .to_owned()
}

/// 三种模式。
fn scale_label(mode: u8) -> String {
    match mode {
        1 => pholix_ui::t!("settings.scale_stretch"),
        2 => pholix_ui::t!("settings.scale_crop"),
        _ => pholix_ui::t!("settings.scale_fit"),
    }
    .to_owned()
}

fn on_off(value: bool) -> String {
    if value {
        pholix_ui::t!("settings.on").to_owned()
    } else {
        pholix_ui::t!("settings.off").to_owned()
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, reason = "测试断言用 unwrap 失败即失败")]

    use super::*;

    #[test]
    fn update_rows_toggle_auto_check_and_trigger_manual_check() {
        let mut state = SettingsState::new(Settings::default());
        assert!(state.settings.update);
        assert!(state.select(43));
        assert!(state.activate());
        assert!(!state.settings.update);
        assert_eq!(state.take_action(), Some(SettingsAction::Changed));
        assert!(state.select(44));
        assert!(state.activate());
        assert_eq!(state.take_action(), Some(SettingsAction::CheckUpdate));
    }

    #[test]
    fn audio_settings_round_trip_and_clamp_stored_values() {
        let settings = Settings {
            audio_preset: pholix_playback::audio_effect::PRESET_ROCK,
            audio_levels: vec![150, -300],
            audio_preamp: -600,
            audio_dialogue: 40,
            audio_channel: pholix_audio::ChannelMode::LeftOnly.name().to_owned(),
            ..Settings::default()
        };
        let json = serde_json::to_string(&settings).unwrap();
        let restored: Settings = serde_json::from_str(&json).unwrap();
        assert_eq!(restored, settings);

        let stored: Settings = serde_json::from_str(
            r#"{"audio_preset":99,"audio_levels":[9999,-9999],"audio_preamp":-5000,
                "audio_dialogue":900,"audio_channel":"bogus"}"#,
        )
        .unwrap();
        let state = SettingsState::new(stored);
        assert_eq!(
            state.audio_preset(),
            pholix_playback::audio_effect::PRESET_CUSTOM
        );
        assert_eq!(
            state.audio_levels(),
            vec![1200, -1200, 0, 0, 0, 0, 0, 0, 0, 0]
        );
        assert_eq!(
            state.audio_preamp(),
            pholix_playback::audio_effect::MIN_PREAMP
        );
        assert_eq!(
            state.audio_dialogue(),
            pholix_playback::audio_effect::MAX_DIALOGUE
        );
        assert_eq!(
            state.audio_channel_mode(),
            pholix_audio::ChannelMode::Stereo
        );
    }

    #[test]
    fn language_row_cycles_preferences() {
        let mut state = SettingsState::new(Settings::default());
        assert!(state.select(42));
        assert_eq!(state.settings().language, "");
        assert!(state.activate());
        assert_eq!(state.settings().language, "zh-Hans");
        assert_eq!(state.take_action(), Some(SettingsAction::Changed));
        assert!(state.cycle(1));
        assert_eq!(state.settings().language, "zh-Hant");
        assert!(state.cycle(-1));
        assert_eq!(state.settings().language, "zh-Hans");
        assert!(!state.select(61), "越界选择被拒绝");
    }

    #[test]
    fn subtitle_font_row_picks_and_resets_the_font() {
        let mut state = SettingsState::new(Settings::default());
        assert_eq!(
            font_summary(&state.settings().subtitle_font_file),
            pholix_ui::t!("settings.default")
        );
        assert!(state.select(23));
        assert!(state.activate());
        assert_eq!(state.take_action(), Some(SettingsAction::SubtitleFont));
        let mut settings = state.settings();
        settings.subtitle_font_file = "思源黑体.ttf".to_owned();
        state.replace_settings(settings);
        assert_eq!(
            font_summary(&state.settings().subtitle_font_file),
            "思源黑体.ttf"
        );
        assert!(state.select(24));
        assert!(state.activate());
        assert_eq!(state.take_action(), Some(SettingsAction::Changed));
        assert_eq!(state.settings().subtitle_font_file, "");
        assert!(state.activate());
        assert_eq!(state.take_action(), None);
    }

    #[test]
    fn danmaku_font_row_picks_and_resets_the_font() {
        let mut state = SettingsState::new(Settings::default());
        assert!(state.select(25));
        assert!(state.activate());
        assert_eq!(state.take_action(), Some(SettingsAction::DanmakuFont));
        let mut settings = state.settings();
        settings.danmaku_font_file = "弹幕体.otf".to_owned();
        state.replace_settings(settings);
        assert_eq!(
            font_summary(&state.settings().danmaku_font_file),
            "弹幕体.otf"
        );
        assert!(state.select(26));
        assert!(state.activate());
        assert_eq!(state.take_action(), Some(SettingsAction::Changed));
        assert_eq!(state.settings().danmaku_font_file, "");
    }

    #[test]
    fn plugin_row_opens_the_manager() {
        let mut state = SettingsState::new(Settings::default());
        assert!(state.select(39));
        assert!(state.activate());
        assert_eq!(state.take_action(), Some(SettingsAction::Plugins));
    }

    #[test]
    fn user_agent_row_opens_editor_and_summarizes_override() {
        let mut state = SettingsState::new(Settings::default());
        assert!(state.select(40));
        assert!(state.activate());
        assert_eq!(state.take_action(), Some(SettingsAction::UserAgent));
        state.set_user_agent("Custom/1.0".to_owned());
        assert_eq!(state.user_agent(), "Custom/1.0");
        assert_eq!(
            ua_summary(&state.settings()),
            pholix_ui::t!("settings.custom")
        );
        state.set_user_agent("  ".to_owned());
        assert_eq!(state.user_agent(), "");
        assert_eq!(
            ua_summary(&state.settings()),
            pholix_ui::t!("settings.default")
        );
    }

    #[test]
    fn scale_row_cycles_fit_stretch_crop() {
        let mut state = SettingsState::new(Settings::default());
        assert!(state.select(4));
        assert_eq!(state.scale_mode(), 0);
        assert!(state.activate());
        assert_eq!(state.scale_mode(), 1);
        assert!(state.cycle(1));
        assert_eq!(state.scale_mode(), 2);
        assert!(state.activate());
        assert_eq!(state.scale_mode(), 0);
        assert_eq!(state.take_action(), Some(SettingsAction::Changed));
    }

    #[test]
    fn subtitle_rows_cycle_size_and_bottom() {
        let mut state = SettingsState::new(Settings::default());
        assert_eq!(state.subtitle_size(), 100);
        assert_eq!(state.subtitle_bottom(), 44);
        assert!(state.select(5));
        assert!(state.activate());
        assert_eq!(state.subtitle_size(), 125);
        assert!(state.cycle(1));
        assert_eq!(state.subtitle_size(), 150);
        assert!(state.select(6));
        assert!(state.activate());
        assert_eq!(state.subtitle_bottom(), 60);
        assert!(state.cycle(-1));
        assert_eq!(state.subtitle_bottom(), 44);
        state.set_subtitle_size(200);
        assert_eq!(state.subtitle_size(), 175);
        state.set_subtitle_bottom(0);
        assert_eq!(state.subtitle_bottom(), 20);
        assert!(state.select(7));
        assert!(state.activate());
        assert_eq!(state.danmaku_scale(), 125);
        assert!(state.cycle(-1));
        assert_eq!(state.danmaku_scale(), 100);
        assert!(state.select(8));
        assert!(state.activate());
        assert_eq!(state.danmaku_alpha(), 40);
        assert!(state.cycle(-1));
        assert_eq!(state.danmaku_alpha(), 100);
        state.set_danmaku_scale(200);
        assert_eq!(state.danmaku_scale(), 150);
        state.set_danmaku_alpha(0);
        assert_eq!(state.danmaku_alpha(), 40);
        assert!(state.select(9));
        assert!(state.activate());
        assert_eq!(state.danmaku_seconds(), 10);
        assert!(state.cycle(-1));
        assert_eq!(state.danmaku_seconds(), 8);
        state.set_danmaku_seconds(1);
        assert_eq!(state.danmaku_seconds(), 4);
        assert!(state.select(41));
        assert!(state.activate());
        assert_eq!(state.theme(), 1);
        assert!(state.cycle(1));
        assert_eq!(state.theme(), 2);
        assert!(state.cycle(1));
        assert_eq!(state.theme(), 0);
        assert!(state.cycle(-1));
        assert_eq!(state.theme(), 2);
    }

    #[test]
    fn danmaku_display_rows_toggle_each_kind() {
        let mut state = SettingsState::new(Settings::default());
        for (row, get) in [
            (
                10_usize,
                SettingsState::danmaku_show_scroll as fn(&SettingsState) -> bool,
            ),
            (11, SettingsState::danmaku_show_top),
            (12, SettingsState::danmaku_show_bottom),
        ] {
            assert!(state.select(row));
            assert!(get(&state));
            assert!(state.activate());
            assert!(!get(&state));
            assert!(state.cycle(1));
            assert!(get(&state));
        }
        assert_eq!(state.take_action(), Some(SettingsAction::Changed));
    }

    #[test]
    fn old_settings_json_gets_the_new_subtitle_defaults() {
        let settings: Settings = serde_json::from_str(r#"{"speed":1.5,"danmaku":false}"#).unwrap();
        assert_eq!(settings.subtitle_size, 100);
        assert_eq!(settings.subtitle_bottom, 44);
        assert_eq!(settings.danmaku_scale, 100);
        assert_eq!(settings.danmaku_alpha, 100);
        assert_eq!(settings.danmaku_seconds, 8);
        assert!(settings.danmaku_show_scroll);
        assert!(settings.danmaku_show_top);
        assert!(settings.danmaku_show_bottom);
        assert_eq!(settings.theme, 0);
        assert_eq!(settings.volume, 100);
        assert!(!settings.danmaku);
        assert!((settings.speed - 1.5).abs() < f32::EPSILON);
    }

    #[test]
    fn remote_row_toggles_its_own_flag() {
        let mut state = SettingsState::new(Settings::default());
        assert!(state.select(31));
        assert!(state.activate());
        assert_eq!(state.take_action(), Some(SettingsAction::Changed));
        assert!(state.settings().remote_enabled);
        assert!(state.cycle(0));
        assert!(!state.settings().remote_enabled);
    }

    #[test]
    fn config_row_opens_editor_and_summarizes_the_host() {
        let mut state = SettingsState::new(Settings::default());
        assert!(state.select(37));
        assert!(state.activate());
        assert_eq!(state.take_action(), Some(SettingsAction::ConfigUrl));
        assert_eq!(config_summary(&state.settings()), "");
        state.set_config_url("https://example.com/config.json".to_owned());
        assert_eq!(
            config_summary(&state.settings()),
            pholix_ui::i18n::format(
                pholix_ui::i18n::key("settings.configured"),
                &[("host", &"example.com")]
            )
        );
        let editor = TextSettingState::config_url("  https://example.com/a.json ");
        assert_eq!(editor.kind(), TextSettingKind::ConfigUrl);
        assert_eq!(editor.value(), "https://example.com/a.json");
        assert!(!editor.saved());
        let ua = TextSettingState::user_agent("  Custom/1.0 ");
        assert_eq!(ua.kind(), TextSettingKind::UserAgent);
        assert_eq!(ua.value(), "Custom/1.0");
    }

    #[test]
    fn toggles_preferences_and_reports_changes() {
        let mut state = SettingsState::new(Settings::default());
        assert!(state.select(ROW_DANMAKU));
        assert!(state.activate());
        assert_eq!(state.take_action(), Some(SettingsAction::Changed));
        assert!(!state.settings().danmaku);
        assert!(state.select(ROW_SUBTITLE));
        assert!(state.activate());
        assert_eq!(state.take_action(), Some(SettingsAction::Changed));
        assert!(!state.settings().subtitle);
    }

    #[test]
    fn main_page_lists_six_groups_and_enter_opens_one() {
        let mut state = SettingsState::new(Settings::default());
        assert_eq!(state.page(), SettingsPage::Main);
        assert!(state.move_down());
        assert!(state.move_down());
        assert!(state.activate());
        assert_eq!(state.page(), SettingsPage::Sources);
        assert!(state.cursor_row().is_some());
        assert!(state.back_page());
        assert_eq!(state.page(), SettingsPage::Main);
        assert!(!state.back_page(), "一级再返回交给外壳");
        assert!(state.open_group(2));
        assert_eq!(state.page(), SettingsPage::Sources);
        assert!(state.activate());
        assert_eq!(state.take_action(), Some(SettingsAction::Sources));
        assert!(!state.open_group(6), "越界分组被拒绝");
    }

    #[test]
    fn every_row_lands_in_exactly_one_group_without_nested_pages() {
        let mut state = SettingsState::new(Settings::default());
        // 六组两层：不再有「高级」子页；返回一次就回到一级。
        for (group, page) in MAIN_PAGES.into_iter().enumerate() {
            assert!(state.open_group(group));
            assert_eq!(state.page(), page);
            assert!(state.back_page());
            assert_eq!(state.page(), SettingsPage::Main);
            for row in rows_of(page) {
                assert_eq!(page_of_row(*row), Some(page), "行 {row} 归属唯一组页");
            }
        }
        assert!(!state.back_page(), "一级再返回交给外壳");
        // 按行号选择总是切到包含它的组页。
        assert!(state.select(ROW_CONFIG_URL));
        assert_eq!(state.page(), SettingsPage::Sources);
        assert_eq!(state.cursor_row(), Some(ROW_CONFIG_URL));
        assert!(state.select(ROW_USER_AGENT));
        assert_eq!(state.page(), SettingsPage::Sources);
        assert!(state.select(ROW_SUBTITLE_FONT));
        assert_eq!(state.page(), SettingsPage::Subtitles);
        assert!(state.select(ROW_CAST));
        assert_eq!(state.page(), SettingsPage::About);
        assert!(state.select(ROW_INCOGNITO));
        assert_eq!(state.page(), SettingsPage::Data);
    }

    #[test]
    fn groups_follow_the_same_mental_model_as_their_labels() {
        // 播放偏好：播放行为与画面/字幕/弹幕样式。
        for row in [
            ROW_DANMAKU,
            ROW_SUBTITLE,
            ROW_SPEED,
            ROW_HOLD_SPEED,
            ROW_SKIP_SILENCE,
            ROW_PRELOAD,
            ROW_SCALE,
            ROW_SUBTITLE_SIZE,
            ROW_SUBTITLE_BOTTOM,
            ROW_SUBTITLE_COLOR,
            ROW_SUBTITLE_BG,
            ROW_SUBTITLE_EDGE,
            ROW_DANMAKU_SIZE,
            ROW_DANMAKU_ALPHA,
            ROW_DANMAKU_SECONDS,
            ROW_DANMAKU_SCROLL,
            ROW_DANMAKU_TOP,
            ROW_DANMAKU_BOTTOM,
            ROW_DANMAKU_EDGE,
            ROW_DANMAKU_BOLD,
        ] {
            assert_eq!(page_of_row(row), Some(SettingsPage::Playback), "row {row}");
        }
        // 字幕与弹幕：字体、翻译、弹幕匹配与字幕/弹幕源。
        for row in [
            ROW_SUBTITLE_FONT,
            ROW_SUBTITLE_FONT_RESET,
            ROW_DANMAKU_FONT,
            ROW_DANMAKU_FONT_RESET,
            ROW_TRANSLATE_LANG,
            ROW_TRANSLATION_SERVICES,
            ROW_DANMAKU_LOAD,
            ROW_DANMAKU_AUTO,
            ROW_DANMAKU_SPIDER_FIRST,
            ROW_DANMAKU_API,
            ROW_SUBTITLE_SITES,
            ROW_SUBTITLE_KEYS,
        ] {
            assert_eq!(page_of_row(row), Some(SettingsPage::Subtitles), "row {row}");
        }
        // 内容源：片源与配置、插件、User-Agent。
        for row in [
            ROW_SOURCES,
            ROW_RELOAD_CONFIG,
            ROW_CONFIG_URL,
            ROW_PLUGINS,
            ROW_USER_AGENT,
        ] {
            assert_eq!(page_of_row(row), Some(SettingsPage::Sources), "row {row}");
        }
        // 直播：切台、换线与启动进入直播。
        for row in [
            ROW_LIVE_ACROSS,
            ROW_LIVE_CHANGE,
            ROW_LIVE_INVERT,
            ROW_BOOT_LIVE,
        ] {
            assert_eq!(page_of_row(row), Some(SettingsPage::Live), "row {row}");
        }
        // 数据与备份：分范围导入导出、备份、清空与无痕。
        for row in [
            ROW_EXPORT_APP_DATA,
            ROW_IMPORT_APP_DATA,
            ROW_EXPORT_SOURCE_DATA,
            ROW_IMPORT_SOURCE_DATA,
            ROW_EXPORT_ALL_DATA,
            ROW_IMPORT_ALL_DATA,
            ROW_EXPORT_BACKUP,
            ROW_IMPORT_BACKUP,
            ROW_CLEAR_HISTORY,
            ROW_CLEAR_FAVORITES,
            ROW_INCOGNITO,
        ] {
            assert_eq!(page_of_row(row), Some(SettingsPage::Data), "row {row}");
        }
        // 外观与通用：主题语言、窗口置顶、投屏遥控、更新、许可。
        for row in [
            ROW_THEME,
            ROW_LANGUAGE,
            ROW_ALWAYS_ON_TOP,
            ROW_CAST,
            ROW_CAST_RECEIVE,
            ROW_REMOTE,
            ROW_AUTO_UPDATE,
            ROW_CHECK_UPDATE,
            ROW_LICENSE,
        ] {
            assert_eq!(page_of_row(row), Some(SettingsPage::About), "row {row}");
        }
        // 61 个设置项都有归属，没有遗漏也没有重复。
        let mut seen = std::collections::BTreeSet::new();
        for page in MAIN_PAGES {
            for row in rows_of(page) {
                assert!(seen.insert(*row), "row {row} 重复出现");
            }
        }
        assert_eq!(seen.len(), 61, "应覆盖 0..=60 共 61 行");
    }

    #[test]
    fn main_view_shows_only_the_six_groups() {
        fn render(
            state: &(SettingsState, pholix_ui::Taps),
            _cx: &mut rune::Cx<(SettingsState, pholix_ui::Taps)>,
        ) -> El {
            state.0.view(&pholix_ui::Theme::new(true, &state.1))
        }
        let state = (
            SettingsState::new(Settings::default()),
            pholix_ui::Taps::new(),
        );
        let mut rt = rune::Runtime::new(state, render, (960.0, 600.0), rune::Env::new(true, 2.0));
        rt.frame(0.0);
        for index in 0..6 {
            assert!(rt.find(&format!("settings-group-{index}")).is_some());
        }
        assert!(rt.find("setting-0").is_none(), "一级不直接展示 47 个设置项");
        rt.click("settings-group-1");
        assert_eq!(rt.state.1.drain(), vec![pholix_ui::Tap::SettingsGroup(1)]);
    }

    #[test]
    fn cycles_speed_in_both_directions() {
        let mut state = SettingsState::new(Settings::default());
        assert!(state.select(ROW_SPEED));
        assert!(state.cycle(1));
        assert!((state.settings().speed - 1.2).abs() < f32::EPSILON);
        assert!(state.cycle(-1));
        assert!((state.settings().speed - 1.0).abs() < f32::EPSILON);
        assert!(state.cycle(-1));
        assert!((state.settings().speed - 0.8).abs() < f32::EPSILON);
    }

    #[test]
    fn last_row_starts_casting() {
        let mut state = SettingsState::new(Settings::default());
        assert!(state.select(ROW_CAST));
        assert!(state.activate());
        assert_eq!(state.take_action(), Some(SettingsAction::Cast));
    }

    #[test]
    fn backup_rows_report_actions_and_import_needs_confirmation() {
        let mut state = SettingsState::new(Settings::default());
        assert!(state.select(ROW_EXPORT_BACKUP));
        assert!(state.activate());
        assert_eq!(state.take_action(), Some(SettingsAction::ExportBackup));
        assert!(state.select(ROW_IMPORT_BACKUP));
        // 第一次只进入待确认态，不覆盖本机数据。
        assert!(state.activate());
        assert!(state.confirms(ROW_IMPORT_BACKUP));
        assert_eq!(state.take_action(), None);
        // 再次触发才真正恢复。
        assert!(state.activate());
        assert!(!state.confirms(ROW_IMPORT_BACKUP));
        assert_eq!(state.take_action(), Some(SettingsAction::ImportBackup));
    }

    #[test]
    fn data_transfer_rows_report_actions_and_imports_need_confirmation() {
        let mut state = SettingsState::new(Settings::default());
        for (row, action) in [
            (ROW_EXPORT_APP_DATA, SettingsAction::ExportAppData),
            (ROW_EXPORT_SOURCE_DATA, SettingsAction::ExportSourceData),
            (ROW_EXPORT_ALL_DATA, SettingsAction::ExportAllData),
        ] {
            assert!(state.select(row));
            assert!(state.activate());
            assert_eq!(state.take_action(), Some(action));
        }
        for (row, action) in [
            (ROW_IMPORT_APP_DATA, SettingsAction::ImportAppData),
            (ROW_IMPORT_SOURCE_DATA, SettingsAction::ImportSourceData),
            (ROW_IMPORT_ALL_DATA, SettingsAction::ImportAllData),
        ] {
            assert!(state.select(row));
            assert!(state.activate());
            assert!(
                state.confirms(row),
                "导入会覆盖本机数据，第一次只进入确认态"
            );
            assert_eq!(state.take_action(), None);
            assert!(!state.cycle(1), "导入行不响应左右键");
            assert!(state.activate());
            assert!(!state.confirms(row));
            assert_eq!(state.take_action(), Some(action));
        }
    }

    #[test]
    fn library_preferences_default_to_newest_first_by_day() {
        let settings = Settings::default();
        assert!(!settings.library_group_month, "默认按天分组");
        assert!(settings.library_sort_desc, "默认倒序（最新在前）");
        let settings = Settings {
            library_group_month: true,
            library_sort_desc: false,
            ..Settings::default()
        };
        let json = serde_json::to_string(&settings).unwrap();
        let back: Settings = serde_json::from_str(&json).unwrap();
        assert!(back.library_group_month);
        assert!(!back.library_sort_desc);
    }

    #[test]
    fn destructive_rows_require_a_second_confirmation() {
        let mut state = SettingsState::new(Settings::default());
        for (row, action) in [
            (ROW_CLEAR_HISTORY, SettingsAction::ClearHistory),
            (ROW_CLEAR_FAVORITES, SettingsAction::ClearFavorites),
        ] {
            assert!(state.select(row));
            assert!(state.activate());
            assert!(state.confirms(row), "第一次触发只进入确认态");
            assert_eq!(state.take_action(), None);
            assert!(!state.cycle(1), "破坏性行不响应左右键");
            assert!(state.activate());
            assert!(!state.confirms(row));
            assert_eq!(state.take_action(), Some(action));
        }
        // 移走光标会取消待确认，不会在回来时误触发。
        assert!(state.select(ROW_CLEAR_HISTORY));
        assert!(state.activate());
        assert!(state.confirms(ROW_CLEAR_HISTORY));
        assert!(state.move_down());
        assert!(!state.confirms(ROW_CLEAR_HISTORY));
        assert_eq!(state.take_action(), None);
    }

    #[test]
    fn always_on_top_row_toggles_and_round_trips_through_settings() {
        let mut state = SettingsState::new(Settings::default());
        assert!(!state.settings().always_on_top, "默认不置顶");
        assert!(state.select(ROW_ALWAYS_ON_TOP));
        assert!(state.activate());
        assert_eq!(state.take_action(), Some(SettingsAction::Changed));
        assert!(state.settings().always_on_top);
        assert!(state.cycle(1), "左右键也能切换开关");
        assert!(!state.settings().always_on_top);
        let json = serde_json::to_string(&state.settings()).unwrap();
        let restored: Settings = serde_json::from_str(&json).unwrap();
        assert!(!restored.always_on_top);
    }

    #[test]
    fn receive_row_toggles_and_reports_a_preference_change() {
        let mut state = SettingsState::new(Settings::default());
        assert!(state.select(ROW_CAST_RECEIVE));
        assert!(state.activate());
        assert_eq!(state.take_action(), Some(SettingsAction::Changed));
        assert!(state.settings().cast_receive);
    }

    #[test]
    fn key_row_opens_editor_and_counts_configured_sites() {
        let mut state = SettingsState::new(Settings::default());
        assert!(state.select(ROW_SUBTITLE_KEYS));
        assert!(state.activate());
        assert_eq!(state.take_action(), Some(SettingsAction::SubtitleKeys));
        assert_eq!(key_count(&state.settings()), 0);
        state.set_subtitle_keys(
            "subdl".to_owned(),
            "os".to_owned(),
            String::new(),
            String::new(),
        );
        assert_eq!(key_count(&state.settings()), 2);
        state.set_subtitle_keys(
            "subdl".to_owned(),
            "os".to_owned(),
            "ss".to_owned(),
            String::new(),
        );
        assert_eq!(key_count(&state.settings()), 3);
        state.set_subtitle_keys(
            "subdl".to_owned(),
            "os".to_owned(),
            "ss".to_owned(),
            "token".to_owned(),
        );
        assert_eq!(key_count(&state.settings()), 4);
    }

    #[test]
    fn incognito_row_toggles_and_reports_a_change() {
        let mut state = SettingsState::new(Settings::default());
        assert!(state.select(ROW_INCOGNITO));
        assert!(state.activate());
        assert_eq!(state.take_action(), Some(SettingsAction::Changed));
        assert!(state.settings().incognito);
    }

    #[test]
    fn preload_row_toggles_and_reports_a_change() {
        let mut state = SettingsState::new(Settings::default());
        assert!(state.select(ROW_PRELOAD));
        assert!(state.activate());
        assert_eq!(state.take_action(), Some(SettingsAction::Changed));
        assert!(state.settings().preload_next);
        assert!(state.cycle(0));
        assert!(!state.settings().preload_next);
    }

    #[test]
    fn live_rows_toggle_and_default_like_tv() {
        let mut state = SettingsState::new(Settings::default());
        assert!(state.settings().live_across);
        assert!(state.settings().live_change);
        assert!(!state.settings().live_invert);
        assert!(state.select(13));
        assert!(state.activate());
        assert_eq!(state.take_action(), Some(SettingsAction::Changed));
        assert!(!state.settings().live_across);
        assert!(state.select(14));
        assert!(state.cycle(1));
        assert!(!state.settings().live_change);
        assert!(state.select(15));
        assert!(state.activate());
        assert!(state.settings().live_invert);
        assert!(state.select(16));
        assert!(state.activate());
        assert!(state.settings().boot_live);
    }

    #[test]
    fn danmaku_api_rows_toggle_and_open_the_url_editor() {
        let mut state = SettingsState::new(Settings::default());
        assert!(!state.settings().danmaku_load);
        assert!(!state.settings().danmaku_auto);
        assert!(!state.settings().danmaku_spider_first);
        assert!(state.settings().danmaku_api_url.is_empty());
        assert!(state.select(17));
        assert!(state.activate());
        assert_eq!(state.take_action(), Some(SettingsAction::Changed));
        assert!(state.settings().danmaku_load);
        assert!(state.select(18));
        assert!(state.cycle(1));
        assert!(state.settings().danmaku_auto);
        assert!(state.select(19));
        assert!(state.activate());
        assert!(state.settings().danmaku_spider_first);
        assert!(state.select(20));
        assert!(state.activate());
        assert_eq!(state.take_action(), Some(SettingsAction::DanmakuApiUrl));
        let editor = TextSettingState::danmaku_api_url(" https://api.test/s?name={name} ");
        assert_eq!(editor.kind(), TextSettingKind::DanmakuApiUrl);
        assert_eq!(editor.value(), "https://api.test/s?name={name}");
    }

    #[test]
    fn dlna_uuid_survives_round_trips() {
        let mut state = SettingsState::new(Settings::default());
        assert!(state.dlna_uuid().is_empty());
        state.set_dlna_uuid("uuid:abc");
        assert_eq!(state.dlna_uuid(), "uuid:abc");
        assert_eq!(state.settings().dlna_uuid, "uuid:abc");
    }

    #[test]
    fn config_tokens_fill_missing_local_tokens() {
        use pholix_subtitle::service::Service;

        let mut settings = Settings {
            config_subtitle_tokens: std::collections::BTreeMap::from([
                ("ASSRT".to_owned(), "config-token".to_owned()),
                ("SUBDL".to_owned(), "config-subdl".to_owned()),
            ]),
            ..Settings::default()
        };
        assert_eq!(settings.subtitle_token(Service::Assrt), "config-token");
        assert_eq!(settings.subtitle_token(Service::Subdl), "config-subdl");
        assert!(settings.subtitle_service_enabled(Service::Assrt));
        assert!(settings.subtitle_service_ready(Service::Assrt));
        assert!(settings.subtitle_service_ready(Service::Subdl));
        assert!(!settings.subtitle_service_enabled(Service::OpenSubtitles));

        settings.assrt_token = " local-token ".to_owned();
        assert_eq!(settings.subtitle_token(Service::Assrt), "local-token");

        let encoded = serde_json::to_string(&settings).unwrap();
        assert!(!encoded.contains("config-token"));
        let decoded: Settings = serde_json::from_str(&encoded).unwrap();
        assert!(decoded.config_subtitle_tokens.is_empty());
        assert_eq!(decoded.assrt_token, " local-token ");
    }

    #[test]
    fn keys_editor_saves_after_the_last_field() {
        let settings = Settings {
            subdl_key: " a ".to_owned(),
            opensubtitles_key: "b".to_owned(),
            subsource_key: "c".to_owned(),
            assrt_token: "d".to_owned(),
            ..Settings::default()
        };
        let mut keys = SubtitleKeysState::new(&settings);
        assert_eq!(
            keys.values(),
            (
                "a".to_owned(),
                "b".to_owned(),
                "c".to_owned(),
                "d".to_owned()
            )
        );
        assert!(!keys.saved());
        for _ in 0..3 {
            assert!(keys.activate());
            assert!(!keys.saved());
        }
        assert!(keys.activate());
        assert!(keys.saved());
    }

    #[test]
    fn remote_setting_replaces_the_named_key_and_submits() {
        let settings = Settings {
            subdl_key: "a".to_owned(),
            assrt_token: "d".to_owned(),
            ..Settings::default()
        };
        let mut keys = SubtitleKeysState::new(&settings);
        assert!(keys.apply_setting(" ASSRT ", " token-1 "));
        assert!(keys.saved());
        assert_eq!(keys.values().0, "a");
        assert_eq!(keys.values().3, "token-1");
        assert!(!keys.apply_setting("unknown", "x"));
    }

    #[test]
    fn reports_maintenance_actions() {
        let mut state = SettingsState::new(Settings::default());
        assert!(state.select(ROW_RELOAD_CONFIG));
        assert!(state.activate());
        assert_eq!(state.take_action(), Some(SettingsAction::ReloadConfig));
        assert!(state.select(ROW_CLEAR_HISTORY));
        assert!(state.activate());
        assert!(state.activate());
        assert_eq!(state.take_action(), Some(SettingsAction::ClearHistory));
        assert!(state.select(ROW_CLEAR_FAVORITES));
        assert!(state.activate());
        assert!(state.activate());
        assert_eq!(state.take_action(), Some(SettingsAction::ClearFavorites));
    }
    #[test]
    fn translate_language_row_cycles_targets() {
        let mut state = SettingsState::new(Settings::default());
        assert_eq!(state.settings().subtitle_translate_lang, "zh-CN");
        assert!(state.select(27));
        assert!(state.activate());
        assert_eq!(state.take_action(), Some(SettingsAction::Changed));
        assert_eq!(state.settings().subtitle_translate_lang, "en");
        assert!(state.cycle(1));
        assert_eq!(state.settings().subtitle_translate_lang, "ja");
        assert!(state.cycle(1));
        assert_eq!(state.settings().subtitle_translate_lang, "ko");
        assert!(state.cycle(1));
        assert_eq!(state.settings().subtitle_translate_lang, "es");
        assert!(state.cycle(1));
        assert_eq!(state.settings().subtitle_translate_lang, "fr");
        assert!(state.cycle(1));
        assert_eq!(state.settings().subtitle_translate_lang, "de");
        assert!(state.cycle(1));
        assert_eq!(state.settings().subtitle_translate_lang, "pt");
        assert!(state.cycle(1));
        assert_eq!(state.settings().subtitle_translate_lang, "vi");
        assert!(state.cycle(1));
        assert_eq!(state.settings().subtitle_translate_lang, "id");
        assert!(state.cycle(1));
        assert_eq!(state.settings().subtitle_translate_lang, "th");
        assert!(state.cycle(1));
        assert_eq!(state.settings().subtitle_translate_lang, "zh-TW");
        assert!(state.cycle(1));
        assert_eq!(state.settings().subtitle_translate_lang, "zh-CN");
        assert!(state.cycle(-1));
        assert_eq!(state.settings().subtitle_translate_lang, "zh-TW");
        assert_eq!(translate_lang_label("zh-TW"), "繁體中文");
        assert_eq!(translate_lang_label("zh-CN"), "简体中文");
        assert_eq!(translate_lang_label("en"), "English");
        assert_eq!(translate_lang_label("th"), "ไทย");
        state.settings.subtitle_translate_lang = "unknown".to_owned();
        assert!(state.cycle(1));
        assert_eq!(state.settings().subtitle_translate_lang, "en");
    }

    #[test]
    fn subtitle_service_defaults_follow_tv_token_rules() {
        use pholix_subtitle::service::Service;
        let mut settings = Settings::default();
        assert!(settings.subtitle_service_enabled(Service::Shooter));
        assert!(settings.subtitle_service_ready(Service::Shooter));
        assert!(!settings.subtitle_service_enabled(Service::Subdl));
        assert!(!settings.subtitle_service_ready(Service::Subdl));
        assert!(!settings.subtitle_service_enabled(Service::Assrt));
        settings.subdl_key = "key".to_owned();
        assert!(settings.subtitle_service_ready(Service::Subdl));
        settings.assrt_token = "to\nken".to_owned();
        assert!(!settings.subtitle_service_ready(Service::Assrt));
        settings.set_subtitle_service(Service::Shooter, false);
        assert!(!settings.subtitle_service_enabled(Service::Shooter));
        assert!(!settings.subtitle_service_ready(Service::Shooter));
    }

    #[test]
    fn subtitle_services_page_toggles_and_reports_changes() {
        use pholix_subtitle::service::Service;
        let mut page = SubtitleServicesState::new(Settings::default());
        assert!(!page.changed());
        assert_eq!(page.selection_key().as_deref(), Some("subtitle-service-0"));
        assert!(page.toggle_selected());
        assert!(page.changed());
        assert!(!page.settings().subtitle_service_enabled(Service::Shooter));
        assert!(page.move_down());
        assert!(page.select(6));
        assert_eq!(page.selection_key().as_deref(), Some("subtitle-service-6"));
        assert!(page.toggle_selected());
        assert!(
            page.settings()
                .subtitle_service_enabled(Service::OpenSubtitles)
        );
        assert!(
            !page
                .settings()
                .subtitle_service_ready(Service::OpenSubtitles)
        );
    }

    #[test]
    fn text_settings_and_key_pages_expose_save_buttons() {
        fn text_view(
            state: &(TextSettingState, pholix_ui::Taps),
            _cx: &mut rune::Cx<(TextSettingState, pholix_ui::Taps)>,
        ) -> El {
            state.0.view(&pholix_ui::Theme::new(true, &state.1))
        }
        let mut rt = rune::Runtime::new(
            (
                TextSettingState::config_url("https://example.com/vod.json"),
                pholix_ui::Taps::new(),
            ),
            text_view,
            (960.0, 600.0),
            rune::Env::new(true, 2.0),
        );
        rt.frame(0.0);
        assert!(rt.find("config-save").is_some());
        rt.click("config-save");
        assert_eq!(
            rt.state.1.drain(),
            vec![pholix_ui::Tap::SaveEdit],
            "保存按钮应把 SaveEdit 交给根状态处理"
        );

        let settings = Settings {
            subdl_key: " token ".to_owned(),
            ..Settings::default()
        };
        fn keys_view(
            state: &(SubtitleKeysState, pholix_ui::Taps),
            _cx: &mut rune::Cx<(SubtitleKeysState, pholix_ui::Taps)>,
        ) -> El {
            state.0.view(&pholix_ui::Theme::new(true, &state.1))
        }
        let mut rt = rune::Runtime::new(
            (SubtitleKeysState::new(&settings), pholix_ui::Taps::new()),
            keys_view,
            (960.0, 600.0),
            rune::Env::new(true, 2.0),
        );
        rt.frame(0.0);
        rt.click("keys-save");
        assert_eq!(rt.state.1.drain(), vec![pholix_ui::Tap::SaveEdit]);
    }

    #[test]
    fn subtitle_services_row_opens_the_page() {
        let mut state = SettingsState::new(Settings::default());
        assert_eq!(
            subtitle_services_summary(&Settings::default()),
            pholix_ui::i18n::format(
                pholix_ui::i18n::key("settings.available"),
                &[("ready", &5), ("total", &9)]
            )
        );
        assert!(state.select(21));
        assert!(state.activate());
        assert_eq!(state.take_action(), Some(SettingsAction::SubtitleServices));
    }

    #[test]
    fn translation_services_default_to_free_services_and_order_like_tv() {
        use pholix_subtitle::translate::Service;
        let mut settings = Settings::default();
        assert_eq!(
            translation_services_summary(&settings),
            pholix_ui::i18n::format(
                pholix_ui::i18n::key("settings.available"),
                &[("ready", &3), ("total", &12)]
            )
        );
        assert!(settings.translation_service_ready(Service::GoogleGtx));
        assert!(settings.translation_service_ready(Service::IndexTranslate));
        assert!(settings.translation_service_ready(Service::MyMemory));
        assert!(!settings.translation_service_ready(Service::ChatGpt));
        assert!(!settings.translation_service_ready(Service::DeepL));
        assert!(!settings.translation_service_enabled(Service::ChatGpt));
        assert!(!settings.translation_service_enabled(Service::DeepL));
        let names: Vec<_> = settings
            .translation_configs()
            .into_iter()
            .map(|config| config.service.name())
            .collect();
        assert_eq!(names, vec!["GOOGLE_GTX", "INDEX_TRANSLATE", "MYMEMORY"]);

        settings.save_translation_setting(Service::DeepL, "", " key:fx ", "");
        assert!(settings.translation_service_ready(Service::DeepL));
        assert!(!settings.translation_service_ready(Service::ChatGpt));
        let names: Vec<_> = settings
            .translation_configs()
            .into_iter()
            .map(|config| config.service.name())
            .collect();
        assert_eq!(
            names,
            vec!["DEEPL", "GOOGLE_GTX", "INDEX_TRANSLATE", "MYMEMORY"]
        );

        settings.set_translation_enabled(Service::GoogleGtx, false);
        assert!(!settings.translation_service_ready(Service::GoogleGtx));
        assert!(
            !settings
                .translation_configs()
                .iter()
                .any(|config| config.service == Service::GoogleGtx)
        );

        settings.save_translation_setting(Service::OpenAi, "https://example.com/v1", "", "");
        assert!(settings.translation_service_enabled(Service::OpenAi));
        assert!(!settings.translation_service_ready(Service::OpenAi));
        settings.save_translation_setting(Service::OpenAi, "https://example.com/v1", "", "m");
        assert!(settings.translation_service_ready(Service::OpenAi));

        settings.save_translation_setting(Service::Custom, "https://example.com", "", "");
        assert!(settings.translation_service_ready(Service::Custom));
        settings.save_translation_setting(Service::IndexTranslate, "https://ignored", "k", "");
        let setting = settings.translation_setting(Service::IndexTranslate);
        assert!(setting.endpoint.is_empty());
        assert!(setting.key.is_empty());
        assert_eq!(
            settings.translation_config(Service::IndexTranslate).model(),
            "Index-Translate-35B-A3B"
        );
    }

    #[test]
    fn config_translation_fills_defaults_and_priority() {
        use pholix_core::config::{TranslationGroup, TranslationProvider};
        use pholix_subtitle::translate::Service;

        let mut settings = Settings {
            config_translation: TranslationGroup {
                target_language: "en".to_owned(),
                priority: vec!["OPENAI".to_owned(), "MYMEMORY".to_owned()],
                providers: std::collections::BTreeMap::from([
                    (
                        "OPENAI".to_owned(),
                        TranslationProvider {
                            key: "cfg-key".to_owned(),
                            endpoint: "https://api.openai.com/v1".to_owned(),
                            model: "gpt-6-luna".to_owned(),
                            ..TranslationProvider::default()
                        },
                    ),
                    (
                        "DEEPL".to_owned(),
                        TranslationProvider {
                            key: "cfg-deepl".to_owned(),
                            ..TranslationProvider::default()
                        },
                    ),
                    (
                        "CUSTOM".to_owned(),
                        TranslationProvider {
                            endpoint: "https://custom.example".to_owned(),
                            ..TranslationProvider::default()
                        },
                    ),
                ]),
            },
            ..Settings::default()
        };
        let setting = settings.translation_setting(Service::OpenAi);
        assert!(setting.enabled);
        assert_eq!(setting.endpoint, "https://api.openai.com/v1");
        assert_eq!(setting.key, "cfg-key");
        assert_eq!(setting.model, "gpt-6-luna");
        assert!(settings.translation_service_ready(Service::OpenAi));
        assert!(settings.translation_service_ready(Service::DeepL));
        assert_eq!(
            settings.translation_priority_services(),
            [Service::OpenAi, Service::MyMemory, Service::Custom]
        );

        settings.set_translation_priority(&[Service::DeepL, Service::GoogleGtx]);
        assert_eq!(
            settings.translation_priority_services(),
            [Service::OpenAi, Service::MyMemory, Service::Custom]
        );

        settings.save_translation_setting(
            Service::OpenAi,
            "https://local.example/v1",
            "local-key",
            "",
        );
        let setting = settings.translation_setting(Service::OpenAi);
        assert_eq!(setting.endpoint, "https://local.example/v1");
        assert_eq!(setting.key, "local-key");
        assert!(setting.model.is_empty());
        settings.set_translation_enabled(Service::OpenAi, false);
        assert!(!settings.translation_service_enabled(Service::OpenAi));

        let mut local = Settings::default();
        local.set_translation_priority(&[Service::DeepL]);
        local.config_translation = TranslationGroup {
            priority: vec!["OPENAI".to_owned()],
            ..TranslationGroup::default()
        };
        assert_eq!(local.translation_priority_services(), [Service::DeepL]);

        let config_only = Settings {
            config_translation: TranslationGroup {
                priority: vec!["OPENAI".to_owned()],
                ..TranslationGroup::default()
            },
            ..Settings::default()
        };
        assert_eq!(
            config_only.translation_priority_services(),
            [Service::OpenAi]
        );
    }

    #[test]
    fn translation_priority_reorders_services_and_configs() {
        use pholix_subtitle::translate::Service;
        let mut settings = Settings::default();
        assert_eq!(settings.translation_service_order()[0], Service::DeepL);
        assert!(settings.translation_priority_services().is_empty());
        assert!(!settings.apply_translation_probe_order(&[]));
        assert!(!settings.apply_translation_probe_order(&[(Service::GoogleGtx, 0)]));
        assert!(settings.apply_translation_probe_order(&[
            (Service::MyMemory, 900),
            (Service::GoogleGtx, 120),
            (Service::IndexTranslate, 0),
            (Service::DeepL, 10),
        ]));
        assert_eq!(
            settings.translation_priority_services()[..2],
            [Service::GoogleGtx, Service::MyMemory]
        );
        let order = settings.translation_service_order();
        assert_eq!(order[0], Service::GoogleGtx);
        assert_eq!(order[1], Service::MyMemory);
        assert_eq!(order[2], Service::DeepL);
        let configs: Vec<_> = settings
            .translation_configs()
            .into_iter()
            .map(|config| config.service)
            .collect();
        assert_eq!(
            configs,
            vec![
                Service::GoogleGtx,
                Service::MyMemory,
                Service::IndexTranslate
            ]
        );
        settings.set_translation_priority(&[Service::MyMemory, Service::GoogleGtx]);
        assert_eq!(
            settings.translation_priority,
            vec!["MYMEMORY", "GOOGLE_GTX"]
        );
        settings.translation_priority = vec![
            "MYMEMORY".to_owned(),
            "UNKNOWN".to_owned(),
            "MYMEMORY".to_owned(),
        ];
        assert_eq!(
            settings.translation_priority_services(),
            vec![Service::MyMemory]
        );
    }

    #[test]
    fn translation_service_move_reorders_priority_and_persists_order() {
        use pholix_subtitle::translate::Service;
        let mut settings = Settings::default();
        assert!(!settings.move_translation_service(Service::DeepL, -1));
        assert!(!settings.move_translation_service(Service::Custom, 1));

        assert!(settings.move_translation_service(Service::Gemini, -1));
        let order = settings.translation_service_order();
        assert_eq!(order[0], Service::Gemini);
        assert_eq!(order[1], Service::DeepL);
        assert_eq!(settings.translation_priority_services(), order.as_slice());

        assert!(settings.move_translation_service(Service::Gemini, 1));
        assert_eq!(settings.translation_service_order()[0], Service::DeepL);
        assert_eq!(settings.translation_service_order()[1], Service::Gemini);

        // 列表页移动后光标跟随服务并触发保存。
        let mut page = TranslationServicesState::new(settings);
        assert!(page.select(1));
        assert!(page.move_selected(-1));
        assert_eq!(
            page.selection_key().as_deref(),
            Some("translation-service-0")
        );
        assert_eq!(page.ordered_services()[0], Service::Gemini);
        assert!(matches!(
            page.take_action(),
            Some(TranslationServicesAction::Changed)
        ));
        assert!(!page.move_selected(-1));
        page.set_sorting(true);
        assert!(!page.move_selected(1));
    }

    #[test]
    fn translation_services_page_follows_priority_and_sorting_state() {
        use pholix_subtitle::translate::Service;
        let mut settings = Settings::default();
        settings.set_translation_priority(&[Service::GoogleGtx, Service::MyMemory]);
        let mut page = TranslationServicesState::new(settings);
        assert_eq!(page.ordered_services()[0], Service::GoogleGtx);
        assert_eq!(page.ordered_services()[1], Service::MyMemory);
        assert_eq!(page.ordered_services()[2], Service::DeepL);
        assert!(!page.sorting());
        page.set_sorting(true);
        assert!(page.sorting());
        page.set_sorting(false);
        page.set_note("已按测速排序");
        let taps = pholix_ui::Taps::new();
        let _ = page.view(&pholix_ui::Theme::new(true, &taps));
        assert!(page.select(0));
        assert!(page.activate());
        assert_eq!(page.take_action(), Some(TranslationServicesAction::Changed));
        assert!(
            !page
                .settings()
                .translation_service_enabled(Service::GoogleGtx)
        );
    }

    #[test]
    fn translation_services_row_opens_the_page_and_edits_or_toggles() {
        use pholix_subtitle::translate::Service;
        let mut state = SettingsState::new(Settings::default());
        assert!(state.select(28));
        assert!(state.activate());
        assert_eq!(
            state.take_action(),
            Some(SettingsAction::TranslationServices)
        );
        let mut page = TranslationServicesState::new(Settings::default());
        assert_eq!(
            page.selection_key().as_deref(),
            Some("translation-service-0")
        );
        assert!(page.activate());
        assert_eq!(
            page.take_action(),
            Some(TranslationServicesAction::Edit(Service::DeepL))
        );
        assert!(page.select(9));
        assert!(page.activate());
        assert_eq!(page.take_action(), Some(TranslationServicesAction::Changed));
        assert!(
            !page
                .settings()
                .translation_service_enabled(Service::MyMemory)
        );
        assert!(page.cycle(-1));
        assert!(
            page.settings()
                .translation_service_enabled(Service::MyMemory)
        );
        assert!(page.select(10));
        assert!(page.toggle_selected());
        assert!(
            !page
                .settings()
                .translation_service_enabled(Service::GoogleGtx)
        );
        page.replace_settings(Settings::default());
        assert!(
            page.settings()
                .translation_service_enabled(Service::GoogleGtx)
        );
        assert!(page.move_down());
        assert!(page.move_up());
    }

    #[test]
    fn translation_edit_collects_fields_by_service_capability() {
        use pholix_subtitle::translate::Service;
        let mut setting = TranslationServiceSetting {
            enabled: true,
            endpoint: " https://api.example.com ".to_owned(),
            key: " secret ".to_owned(),
            model: " model-x ".to_owned(),
        };
        let mut edit = TranslationServiceEditState::new(Service::DeepL, &setting);
        assert_eq!(edit.service(), Service::DeepL);
        assert_eq!(edit.endpoint(), "https://api.example.com");
        assert_eq!(edit.key(), "secret");
        assert_eq!(edit.model(), "");
        assert!(!edit.saved());
        assert!(edit.activate());
        assert!(!edit.saved());
        assert!(edit.activate());
        assert!(edit.saved());

        let mut gemini = TranslationServiceEditState::new(Service::Gemini, &setting);
        assert_eq!(gemini.model(), "model-x");
        assert!(gemini.activate());
        assert!(gemini.activate());
        assert!(!gemini.saved());
        assert!(gemini.activate());
        assert!(gemini.saved());

        let mut index = TranslationServiceEditState::new(Service::IndexTranslate, &setting);
        assert_eq!(index.endpoint(), "");
        assert_eq!(index.key(), "");
        assert!(index.activate());
        assert!(index.saved());

        setting.key = "".to_owned();
        let custom = TranslationServiceEditState::new(Service::Custom, &setting);
        assert_eq!(custom.endpoint(), "https://api.example.com");
        assert_eq!(custom.key(), "");
        let taps = pholix_ui::Taps::new();
        let _ = custom.view(&pholix_ui::Theme::new(true, &taps));
    }

    #[test]
    fn translation_edit_accepts_probed_models() {
        use pholix_subtitle::translate::Service;
        let setting = TranslationServiceSetting::default();
        let mut edit = TranslationServiceEditState::new(Service::Gemini, &setting);
        assert!(edit.models().is_empty());
        edit.set_models_loading(true);
        edit.set_models(vec![
            "gemini-3.5-flash-lite".to_owned(),
            "gemini-3.8-flash".to_owned(),
        ]);
        assert_eq!(edit.models().len(), 2);
        assert_eq!(edit.model(), "");
        assert!(!edit.select_model(9));
        assert!(edit.select_model(1));
        assert_eq!(edit.model(), "gemini-3.8-flash");
        let taps = pholix_ui::Taps::new();
        let _ = edit.view(&pholix_ui::Theme::new(true, &taps));

        let mut index = TranslationServiceEditState::new(Service::IndexTranslate, &setting);
        assert!(!index.select_model(0), "无模型字段的服务不接受选择");
    }

    #[test]
    fn translation_edit_probe_checks_config_before_starting() {
        use pholix_subtitle::translate::Service;
        let mut edit =
            TranslationServiceEditState::new(Service::DeepL, &TranslationServiceSetting::default());
        assert!(edit.start_test().is_none());
        assert!(!edit.testing());
        assert!(
            matches!(edit.test_result(), Some(Err(message)) if message.contains(pholix_ui::t!("settings.translation_service_needs_key"))),
            "缺密钥时直接给出原因"
        );
        let taps = pholix_ui::Taps::new();
        let _ = edit.view(&pholix_ui::Theme::new(true, &taps));

        let setting = TranslationServiceSetting {
            enabled: true,
            endpoint: String::new(),
            key: "key".to_owned(),
            model: String::new(),
        };
        let mut edit = TranslationServiceEditState::new(Service::DeepL, &setting);
        let config = edit.start_test().unwrap();
        assert_eq!(config.key, "key");
        assert!(edit.testing());
        assert!(edit.start_test().is_none(), "测试中不重复发起");
        edit.finish_test(Ok("你好".to_owned()));
        assert!(!edit.testing());
        assert_eq!(edit.test_result(), Some(&Ok("你好".to_owned())));
    }
    #[test]
    fn chatgpt_account_page_and_service_status() {
        use pholix_subtitle::translate::Service;
        let mut settings = Settings::default();
        settings.set_translation_enabled(Service::ChatGpt, true);
        let mut page = TranslationServicesState::new(settings);
        assert_eq!(
            page.service_status(Service::ChatGpt),
            pholix_ui::t!("settings.translation_service_not_signed_in")
        );
        page.set_chatgpt_account(Some("user@example.com".to_owned()));
        assert_eq!(
            page.service_status(Service::ChatGpt),
            pholix_ui::t!("settings.translation_service_available")
        );
        let chatgpt_index = page
            .ordered_services()
            .iter()
            .position(|service| *service == Service::ChatGpt)
            .unwrap();
        assert!(page.select(chatgpt_index));
        assert!(page.activate());
        assert_eq!(page.take_action(), Some(TranslationServicesAction::ChatGpt));

        let mut account = ChatGptAccountState::new();
        let taps = pholix_ui::Taps::new();
        let _ = account.view(&pholix_ui::Theme::new(true, &taps));
        assert!(!account.cancel());
        assert!(!account.sign_out());
        assert!(!account.open_usage());
        account.set_account(
            None,
            vec![("cid-1".to_owned(), "user@example.com".to_owned())],
        );
        assert!(!account.sign_in_profile(3));
        assert!(account.sign_in_profile(0));
        assert_eq!(
            account.take_action(),
            Some(ChatGptAccountAction::SignIn(Some("cid-1".to_owned())))
        );
        assert!(account.sign_in_new());
        assert_eq!(
            account.take_action(),
            Some(ChatGptAccountAction::SignIn(None))
        );
        account.set_signing_in(true);
        assert!(!account.sign_in_new());
        assert!(account.cancel());
        assert_eq!(account.take_action(), Some(ChatGptAccountAction::Cancel));
        account.set_signing_in(false);
        account.set_account(
            Some("user@example.com".to_owned()),
            vec![("cid-1".to_owned(), "user@example.com".to_owned())],
        );
        assert!(account.open_usage());
        assert_eq!(account.take_action(), Some(ChatGptAccountAction::Usage));
        assert!(account.sign_out());
        assert_eq!(account.take_action(), Some(ChatGptAccountAction::SignOut));
        account.set_signing_out(true);
        assert!(!account.sign_out());
        let _ = account.view(&pholix_ui::Theme::new(true, &taps));
    }
}

#[cfg(test)]
mod hold_speed_tests {
    use super::clamp_hold_speed;

    #[test]
    fn hold_speed_and_subtitle_style_rows_cycle() {
        use super::{
            ROW_DANMAKU_BOLD, ROW_DANMAKU_EDGE, ROW_HOLD_SPEED, ROW_SKIP_SILENCE, ROW_SUBTITLE_BG,
            ROW_SUBTITLE_COLOR, ROW_SUBTITLE_EDGE, SettingsState,
        };
        let mut state = SettingsState::new(super::Settings::default());
        assert!(state.select(ROW_HOLD_SPEED));
        assert!(state.cycle(1));
        assert!((state.settings().speed_long_press - 2.5).abs() < f32::EPSILON);
        assert!(state.select(ROW_SKIP_SILENCE));
        assert!(state.activate());
        assert!(state.settings().skip_silence);
        assert!(state.select(ROW_SUBTITLE_COLOR));
        assert!(state.cycle(1));
        assert_eq!(state.settings().subtitle_color, 1);
        assert!(state.select(ROW_SUBTITLE_BG));
        assert!(state.activate());
        assert!(state.settings().subtitle_background);
        assert!(state.select(ROW_SUBTITLE_EDGE));
        assert_eq!(state.subtitle_edge(), 1);
        assert!(state.cycle(1));
        assert_eq!(state.subtitle_edge(), 2);
        assert!(state.cycle(2));
        assert_eq!(state.subtitle_edge(), 0);
        assert!(state.select(ROW_DANMAKU_EDGE));
        assert_eq!(state.danmaku_edge(), 1);
        assert!(state.cycle(1));
        assert_eq!(state.danmaku_edge(), 2);
        assert!(state.select(ROW_DANMAKU_BOLD));
        assert!(state.activate());
        assert!(state.settings().danmaku_bold);
    }

    #[test]
    fn subtitle_edge_clamps_and_danmaku_visibility_toggles() {
        use super::SettingsState;
        let mut state = SettingsState::new(super::Settings::default());
        state.set_subtitle_edge(9);
        assert_eq!(state.subtitle_edge(), 3);
        state.set_danmaku_show_scroll(false);
        state.set_danmaku_show_top(false);
        state.set_danmaku_show_bottom(false);
        assert!(!state.settings().danmaku_show_scroll);
        assert!(!state.settings().danmaku_show_top);
        assert!(!state.settings().danmaku_show_bottom);
        state.set_danmaku_edge(9);
        assert_eq!(state.danmaku_edge(), 3);
        state.set_danmaku_bold(true);
        assert!(state.danmaku_bold());
    }

    #[test]
    fn clamps_to_half_steps_between_two_and_five() {
        assert!((clamp_hold_speed(1.0) - 2.0).abs() < f32::EPSILON);
        assert!((clamp_hold_speed(2.26) - 2.5).abs() < f32::EPSILON);
        assert!((clamp_hold_speed(2.24) - 2.0).abs() < f32::EPSILON);
        assert!((clamp_hold_speed(9.0) - 5.0).abs() < f32::EPSILON);
    }
}

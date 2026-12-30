//! 投屏：DLNA 发现与命令、接收端、投屏历史与渲染器快照。
//!
//! 原生端走 SSDP + AVTransport；Web 端没有 UDP/局域网能力，返回明确的不可用状态。
//!
//! 从 `app.rs` 拆出；对 `app` 内其它子模块经 `app.rs` 再导出可见。

use super::*;

/// 投屏历史解析结果：从 `History` JSON 取可直接起播的字段。
#[cfg(not(target_arch = "wasm32"))]
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct CastPlayback {
    pub(crate) title: String,
    pub(crate) artist: String,
    pub(crate) artwork: String,
    pub(crate) url: String,
    pub(crate) position_ms: i64,
    pub(crate) site_key: String,
}

/// 投屏历史 JSON：要求 `episodeUrl` 是可播放的 HTTP(S) 地址；其余字段缺省回退。
#[cfg(not(target_arch = "wasm32"))]
pub(crate) fn parse_cast_history(text: &str) -> Result<CastPlayback, String> {
    let value: serde_json::Value =
        serde_json::from_str(text).map_err(|_| pholix_ui::t!("cast.invalid_json").to_owned())?;
    let url = value
        .get("episodeUrl")
        .and_then(serde_json::Value::as_str)
        .map_or("", str::trim);
    if !playable_media_url(url) {
        return Err(pholix_ui::t!("cast.invalid_url").to_owned());
    }
    let text = |key: &str| {
        value
            .get(key)
            .and_then(serde_json::Value::as_str)
            .map_or("", str::trim)
            .to_owned()
    };
    let title = {
        let name = text("vodName");
        if name.is_empty() {
            pholix_ui::t!("cast.default_title").to_owned()
        } else {
            name
        }
    };
    let position_ms = value
        .get("position")
        .and_then(serde_json::Value::as_i64)
        .filter(|position| *position > 0)
        .unwrap_or(0);
    let site_key = value
        .get("key")
        .and_then(serde_json::Value::as_str)
        .and_then(|key| pholix_core::browse::parse_history_key(key))
        .map_or_else(String::new, |(site, _, _)| site.to_owned());
    Ok(CastPlayback {
        title,
        artist: text("vodRemarks"),
        artwork: text("vodPic"),
        url: url.to_owned(),
        position_ms,
        site_key,
    })
}

/// 投屏发送方名称：Device JSON 的 `name`，解析失败回退「局域网设备」。
#[cfg(not(target_arch = "wasm32"))]
pub(crate) fn cast_device_name(text: &str) -> String {
    serde_json::from_str::<serde_json::Value>(text)
        .ok()
        .and_then(|value| {
            value
                .get("name")
                .and_then(serde_json::Value::as_str)
                .map(str::trim)
                .filter(|name| !name.is_empty())
                .map(str::to_owned)
        })
        .unwrap_or_else(|| pholix_ui::t!("cast.default_device").to_owned())
}

/// 后台发现 DLNA 渲染器：SSDP 搜索后逐个抓取设备描述。
#[cfg(not(target_arch = "wasm32"))]
pub(crate) fn spawn_cast_search(wake: Option<Waker>) -> Receiver<CastMsg> {
    let (tx, rx) = mpsc::channel();
    std::thread::spawn(move || {
        let mut devices = Vec::new();
        if let Ok(found) = pholix_dlna::search(Duration::from_secs(2))
            && let Ok(client) =
                pholix_net::http::HttpClient::new(&pholix_net::http::ClientConfig::default())
        {
            for entry in found {
                let Ok(xml) = client.get_text(&entry.location) else {
                    continue;
                };
                let Some(av_control) = pholix_dlna::control_url(&xml, &entry.location) else {
                    continue;
                };
                let rendering_control = pholix_dlna::service_control_url(
                    &xml,
                    &entry.location,
                    pholix_dlna::RENDERING_CONTROL,
                );
                let name =
                    pholix_dlna::friendly_name(&xml).unwrap_or_else(|| entry.location.clone());
                devices.push(CastDevice {
                    name,
                    av_control,
                    rendering_control,
                });
            }
        }
        let _ = tx.send(CastMsg::Devices(devices));
        if let Some(wake) = wake {
            wake();
        }
    });
    rx
}

/// 后台发送 `SetAVTransportURI` 与 `Play`。
#[cfg(not(target_arch = "wasm32"))]
pub(crate) fn spawn_cast(
    device: CastDevice,
    uri: String,
    title: String,
    wake: Option<Waker>,
) -> Receiver<CastMsg> {
    let (tx, rx) = mpsc::channel();
    std::thread::spawn(move || {
        let status =
            match pholix_net::http::HttpClient::new(&pholix_net::http::ClientConfig::default()) {
                Ok(client) => {
                    let body = pholix_dlna::set_uri_body(&uri);
                    match soap_call(&client, &device.av_control, "SetAVTransportURI", &body)
                        .and_then(|()| {
                            soap_call(
                                &client,
                                &device.av_control,
                                "Play",
                                pholix_dlna::play_body(),
                            )
                        }) {
                        Ok(()) => {
                            let _ = tx.send(CastMsg::Started(device.clone()));
                            if let Some(control) = &device.rendering_control
                                && let Ok(text) = soap_call_text(
                                    &client,
                                    control,
                                    pholix_dlna::RENDERING_CONTROL,
                                    "GetVolume",
                                    pholix_dlna::get_volume_body(),
                                )
                                && let Some(volume) = pholix_dlna::parse_volume(&text)
                            {
                                let _ = tx.send(CastMsg::Volume(volume));
                            }
                            pholix_ui::tf!("cast.started", ("title", &title))
                        }
                        Err(error) => pholix_ui::tf!("cast.failed", ("error", &error)),
                    }
                }
                Err(error) => pholix_ui::tf!("cast.failed", ("error", &error)),
            };
        let _ = tx.send(CastMsg::Status(status));
        if let Some(wake) = wake {
            wake();
        }
    });
    rx
}

#[cfg(not(target_arch = "wasm32"))]
pub(crate) fn spawn_cast_volume(
    control: String,
    volume: u8,
    wake: Option<Waker>,
) -> Receiver<CastMsg> {
    let (tx, rx) = mpsc::channel();
    std::thread::spawn(move || {
        let status =
            match pholix_net::http::HttpClient::new(&pholix_net::http::ClientConfig::default()) {
                Ok(client) => match soap_call_text(
                    &client,
                    &control,
                    pholix_dlna::RENDERING_CONTROL,
                    "SetVolume",
                    &pholix_dlna::set_volume_body(volume),
                ) {
                    Ok(_) => {
                        let _ = tx.send(CastMsg::Volume(volume));
                        if volume == 0 {
                            pholix_ui::t!("cast.muted").to_owned()
                        } else {
                            pholix_ui::tf!("cast.volume_set", ("volume", &volume))
                        }
                    }
                    Err(error) => pholix_ui::tf!("cast.volume_failed", ("error", &error)),
                },
                Err(error) => pholix_ui::tf!("cast.volume_failed", ("error", &error)),
            };
        let _ = tx.send(CastMsg::Status(status));
        if let Some(wake) = wake {
            wake();
        }
    });
    rx
}

#[cfg(not(target_arch = "wasm32"))]
pub(crate) fn spawn_cast_seek(
    control: String,
    seconds: u64,
    wake: Option<Waker>,
) -> Receiver<CastMsg> {
    let (tx, rx) = mpsc::channel();
    std::thread::spawn(move || {
        let status =
            match pholix_net::http::HttpClient::new(&pholix_net::http::ClientConfig::default()) {
                Ok(client) => {
                    match soap_call(&client, &control, "Seek", &pholix_dlna::seek_body(seconds)) {
                        Ok(()) => {
                            pholix_ui::tf!("cast.seeked", ("time", &format_seconds(seconds as i64)))
                        }
                        Err(error) => pholix_ui::tf!("cast.seek_failed", ("error", &error)),
                    }
                }
                Err(error) => pholix_ui::tf!("cast.seek_failed", ("error", &error)),
            };
        let _ = tx.send(CastMsg::Status(status));
        if let Some(wake) = wake {
            wake();
        }
    });
    rx
}

/// 每 2 秒读一次远端进度；接收端被丢弃后线程自行退出。
#[cfg(not(target_arch = "wasm32"))]
pub(crate) fn spawn_cast_position(control: String, wake: Option<Waker>) -> Receiver<CastMsg> {
    let (tx, rx) = mpsc::channel();
    std::thread::spawn(move || {
        let Ok(client) =
            pholix_net::http::HttpClient::new(&pholix_net::http::ClientConfig::default())
        else {
            return;
        };
        loop {
            let Ok(text) = soap_call_text(
                &client,
                &control,
                pholix_dlna::AV_TRANSPORT,
                "GetPositionInfo",
                pholix_dlna::get_position_info_body(),
            ) else {
                return;
            };
            let Some((position, duration)) = pholix_dlna::parse_position_info(&text) else {
                return;
            };
            if tx.send(CastMsg::Position { position, duration }).is_err() {
                return;
            }
            if let Some(wake) = &wake {
                wake();
            }
            std::thread::sleep(std::time::Duration::from_secs(2));
        }
    });
    rx
}

#[cfg(not(target_arch = "wasm32"))]
pub(crate) fn spawn_cast_stop(control: String, wake: Option<Waker>) -> Receiver<CastMsg> {
    let (tx, rx) = mpsc::channel();
    std::thread::spawn(move || {
        let status =
            match pholix_net::http::HttpClient::new(&pholix_net::http::ClientConfig::default()) {
                Ok(client) => {
                    match soap_call(&client, &control, "Stop", pholix_dlna::stop_body()) {
                        Ok(()) => pholix_ui::t!("cast.stopped").to_owned(),
                        Err(error) => pholix_ui::tf!("cast.stop_failed", ("error", &error)),
                    }
                }
                Err(error) => pholix_ui::tf!("cast.stop_failed", ("error", &error)),
            };
        let _ = tx.send(CastMsg::Status(status));
        if let Some(wake) = wake {
            wake();
        }
    });
    rx
}

/// Web 宿主的一次性「不支持投屏」结果。
#[cfg(target_arch = "wasm32")]
fn unsupported() -> Receiver<CastMsg> {
    let (tx, rx) = mpsc::channel();
    let _ = tx.send(unsupported_status());
    rx
}

/// Web 宿主的固定文案：局域网投屏需要 UDP。
#[cfg(target_arch = "wasm32")]
fn unsupported_status() -> CastMsg {
    CastMsg::Status(pholix_ui::t!("cast.web_unsupported").to_owned())
}

/// Web 宿主暂时没有 UDP/局域网投屏。
#[cfg(target_arch = "wasm32")]
pub(crate) fn spawn_cast_volume(
    _control: String,
    _volume: u8,
    _wake: Option<Waker>,
) -> Receiver<CastMsg> {
    unsupported()
}

#[cfg(target_arch = "wasm32")]
pub(crate) fn spawn_cast_seek(
    _control: String,
    _seconds: u64,
    _wake: Option<Waker>,
) -> Receiver<CastMsg> {
    unsupported()
}

#[cfg(target_arch = "wasm32")]
pub(crate) fn spawn_cast_position(_control: String, _wake: Option<Waker>) -> Receiver<CastMsg> {
    mpsc::channel().1
}

#[cfg(target_arch = "wasm32")]
pub(crate) fn spawn_cast_stop(_control: String, _wake: Option<Waker>) -> Receiver<CastMsg> {
    unsupported()
}

#[cfg(target_arch = "wasm32")]
pub(crate) fn spawn_cast(
    _device: CastDevice,
    _uri: String,
    _title: String,
    _wake: Option<Waker>,
) -> Receiver<CastMsg> {
    let (tx, rx) = mpsc::channel();
    let _ = tx.send(CastMsg::Devices(Vec::new()));
    let _ = tx.send(unsupported_status());
    rx
}

#[cfg(target_arch = "wasm32")]
pub(crate) fn spawn_cast_search(_wake: Option<Waker>) -> Receiver<CastMsg> {
    unsupported()
}

/// 投屏候选设备。
#[derive(Debug, Clone)]
pub(crate) struct CastDevice {
    pub(crate) name: String,
    pub(crate) av_control: String,
    pub(crate) rendering_control: Option<String>,
}

/// 投屏页后台线程的消息。
#[derive(Debug)]
#[cfg_attr(target_arch = "wasm32", allow(dead_code))]
pub(crate) enum CastMsg {
    Devices(Vec<CastDevice>),
    Started(CastDevice),
    Volume(u8),
    /// 远端 `GetPositionInfo`：已播放秒与总时长秒。
    Position {
        position: u64,
        duration: u64,
    },
    Status(String),
}

/// 插件 `openWeb` 打开的登录页：支持系统 WebView 的平台内嵌登录页，其余平台只提供外部浏览器入口。
#[derive(Debug)]
pub(crate) struct WebState {
    pub(crate) url: String,
    /// 内嵌登录页会话；平台不支持或挂载失败后为 `None`（回退到外部浏览器提示页）。
    pub(crate) session: Option<crate::webparse::WebLogin>,
    /// 登录页上的状态提示（保存结果、挂载失败原因等）。
    pub(crate) note: String,
}

/// 正在运行的 DLNA 接收端及其命令观察状态。
#[cfg(not(target_arch = "wasm32"))]
#[derive(Debug)]
pub(crate) struct DlnaReceive {
    pub(crate) host: pholix_dlna::host::Host,
    pub(crate) uri: String,
}

/// 投屏页状态。
#[derive(Debug, Default)]
pub(crate) struct CastState {
    pub(crate) devices: Vec<CastDevice>,
    pub(crate) cursor: pholix_ui::ListCursor,
    pub(crate) status: String,
    pub(crate) searching: bool,
    pub(crate) active: Option<CastDevice>,
    pub(crate) volume: u8,
    pub(crate) muted: bool,
    pub(crate) volume_before_mute: u8,
    pub(crate) position: u64,
    pub(crate) duration: u64,
}

impl CastState {
    pub(crate) fn selection_key(&self) -> Option<String> {
        self.cursor.selected().map(|index| format!("cast-{index}"))
    }

    pub(crate) fn move_down(&mut self) -> bool {
        self.cursor.move_next()
    }

    pub(crate) fn move_up(&mut self) -> bool {
        self.cursor.move_prev()
    }

    pub(crate) fn select(&mut self, index: usize) -> bool {
        self.cursor.select(index)
    }

    pub(crate) fn apply(&mut self, msg: CastMsg) {
        match msg {
            CastMsg::Devices(devices) => {
                self.searching = false;
                self.status = if devices.is_empty() {
                    pholix_ui::t!("cast.no_devices").to_owned()
                } else {
                    pholix_ui::tf!("cast.found_devices", ("count", &devices.len()))
                };
                self.cursor.reset(devices.len());
                self.devices = devices;
            }
            CastMsg::Started(device) => {
                self.searching = false;
                self.status = pholix_ui::tf!("cast.casting_to", ("name", &device.name));
                self.active = Some(device);
            }
            CastMsg::Volume(volume) => {
                self.volume = volume;
            }
            CastMsg::Position { position, duration } => {
                self.position = position;
                self.duration = duration;
            }
            CastMsg::Status(status) => {
                self.searching = false;
                self.status = status;
            }
        }
    }

    pub(crate) fn view(&self, theme: &pholix_ui::Theme) -> El {
        let pal = theme.tv();
        let mut body = col().key("cast").gap(12.0);
        let device_rows: Vec<El> = self
            .devices
            .iter()
            .enumerate()
            .map(|(index, device)| {
                pholix_ui::tap_row(
                    &device.name,
                    self.cursor.selected() == Some(index),
                    format!("cast-{index}"),
                    theme,
                    pholix_ui::Tap::Cast(index),
                )
            })
            .collect();
        if !device_rows.is_empty() {
            body = body.child(pholix_ui::card_group("cast-devices", device_rows, theme));
        }
        if let Some(active) = &self.active {
            let progress = if self.duration > 0 {
                pholix_ui::tf!(
                    "cast.remote_progress",
                    ("position", &format_seconds(self.position as i64)),
                    ("duration", &format_seconds(self.duration as i64))
                )
            } else {
                String::new()
            };
            let muted = if self.muted {
                pholix_ui::t!("cast.muted_suffix")
            } else {
                ""
            };
            body = body.child(
                text(pholix_ui::tf!(
                    "cast.active",
                    ("name", &active.name),
                    ("volume", &self.volume),
                    ("muted", &muted),
                    ("progress", &progress)
                ))
                .key("cast-active")
                .font(pholix_ui::tv::badge_style())
                .color(pal.ink),
            );
            body = body.child(
                row()
                    .key("cast-controls")
                    .flex_wrap()
                    .gap(8.0)
                    .child(pholix_ui::tap_button(
                        pholix_ui::t!("cast.volume_down"),
                        "cast-volume-down".to_owned(),
                        theme,
                        pholix_ui::Tap::CastVolumeDown,
                    ))
                    .child(pholix_ui::tap_button(
                        pholix_ui::t!("cast.volume_up"),
                        "cast-volume-up".to_owned(),
                        theme,
                        pholix_ui::Tap::CastVolumeUp,
                    ))
                    .child(pholix_ui::tap_button(
                        if self.muted {
                            pholix_ui::t!("player.unmute")
                        } else {
                            pholix_ui::t!("player.mute")
                        },
                        "cast-mute".to_owned(),
                        theme,
                        pholix_ui::Tap::CastMute,
                    ))
                    .child(pholix_ui::tap_button(
                        pholix_ui::t!("cast.seek_back"),
                        "cast-seek-back".to_owned(),
                        theme,
                        pholix_ui::Tap::CastSeekBack,
                    ))
                    .child(pholix_ui::tap_button(
                        pholix_ui::t!("cast.seek_forward"),
                        "cast-seek-forward".to_owned(),
                        theme,
                        pholix_ui::Tap::CastSeekForward,
                    ))
                    .child(pholix_ui::tap_button(
                        pholix_ui::t!("cast.stop"),
                        "cast-stop".to_owned(),
                        theme,
                        pholix_ui::Tap::CastStop,
                    )),
            );
        }
        if !self.status.is_empty() {
            body = body.child(
                text(self.status.clone())
                    .key("cast-status")
                    .font(pholix_ui::tv::badge_style())
                    .color(pal.ink_muted),
            );
        }
        let hint = if self.searching {
            Some(pholix_ui::t!("cast.searching"))
        } else if pholix_ui::responsive::show_shortcuts() {
            Some(pholix_ui::t!("cast.help"))
        } else {
            None
        };
        if let Some(hint) = hint {
            body = body.child(
                text(hint)
                    .key("cast-help")
                    .font(pholix_ui::tv::badge_style())
                    .color(pal.ink_muted),
            );
        }
        pholix_ui::page(pholix_ui::t!("cast.title"), theme, body)
    }
}

/// DLNA 渲染器的一次只读快照。
#[cfg(not(target_arch = "wasm32"))]
pub(crate) struct CastSnapshot {
    pub(crate) uri: String,
    pub(crate) transport: pholix_dlna::renderer::TransportState,
    pub(crate) position: u64,
    pub(crate) duration: u64,
    pub(crate) volume: u8,
    pub(crate) muted: bool,
}

/// 锁住渲染器并取走一份状态；调用方随后可再锁一次回写。
#[cfg(not(target_arch = "wasm32"))]
pub(crate) fn read_cast_snapshot(
    renderer: &std::sync::Arc<std::sync::Mutex<pholix_dlna::renderer::Renderer>>,
) -> CastSnapshot {
    let renderer = renderer
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    CastSnapshot {
        uri: renderer.uri().to_owned(),
        transport: renderer.transport(),
        position: renderer.position(),
        duration: renderer.duration(),
        volume: renderer.volume(),
        muted: renderer.muted(),
    }
}

/// 远端播放态变化时让本机跟随；本机已在此状态则不动。
#[cfg(not(target_arch = "wasm32"))]
pub(crate) fn mirror_play_state(
    clip: &Player,
    transport: pholix_dlna::renderer::TransportState,
) -> bool {
    use pholix_dlna::renderer::TransportState;
    match transport {
        TransportState::Playing if !clip.is_playing() => {
            clip.play();
            true
        }
        TransportState::Paused | TransportState::Stopped if clip.is_playing() => {
            clip.pause();
            true
        }
        _ => false,
    }
}

/// 本机播放态折算成要推给远端的传输状态。
#[cfg(not(target_arch = "wasm32"))]
pub(crate) fn cast_transport_state(
    clip: &Player,
    transport: pholix_dlna::renderer::TransportState,
) -> pholix_dlna::renderer::TransportState {
    use pholix_dlna::renderer::TransportState;
    if clip.is_playing()
        || (transport == TransportState::Playing && clip.state() == rune::PlayerState::Loading)
    {
        TransportState::Playing
    } else if clip.state() == rune::PlayerState::Ended || transport == TransportState::Stopped {
        TransportState::Stopped
    } else {
        TransportState::Paused
    }
}

/// 状态对应的回写命令。
#[cfg(not(target_arch = "wasm32"))]
pub(crate) fn cast_transport_command(
    next: pholix_dlna::renderer::TransportState,
) -> pholix_dlna::renderer::Command {
    use pholix_dlna::renderer::{Command, TransportState};
    match next {
        TransportState::Playing => Command::Play,
        TransportState::Stopped | TransportState::NoMedia => Command::Stop,
        TransportState::Paused => Command::Pause,
    }
}

#[cfg(not(target_arch = "wasm32"))]
pub(crate) fn soap_call(
    client: &pholix_net::http::HttpClient,
    control: &str,
    action: &str,
    body: &str,
) -> Result<(), String> {
    soap_call_text(client, control, pholix_dlna::AV_TRANSPORT, action, body).map(|_| ())
}

#[cfg(not(target_arch = "wasm32"))]
pub(crate) fn soap_call_text(
    client: &pholix_net::http::HttpClient,
    control: &str,
    service: &str,
    action: &str,
    body: &str,
) -> Result<String, String> {
    use pholix_net::http::Request;
    use pholix_net::options::RequestOptions;

    let mut options = RequestOptions {
        method: "POST".to_owned(),
        redirect: false,
        timeout_ms: 10_000,
        ..RequestOptions::default()
    };
    options.headers.insert(
        "Content-Type".to_owned(),
        "text/xml; charset=\"utf-8\"".to_owned(),
    );
    options.headers.insert(
        "SOAPAction".to_owned(),
        pholix_dlna::soap_action_for(service, action),
    );
    options.body = Some(pholix_dlna::envelope_for(service, action, body));
    let request = Request {
        url: control.to_owned(),
        options,
    };
    let response = client
        .execute(&request)
        .map_err(|error| error.to_string())?;
    let text = response.text();
    if let Some(reason) = pholix_dlna::fault(&text) {
        return Err(reason);
    }
    if !response.is_success() {
        return Err(format!("HTTP {}", response.status));
    }
    Ok(text)
}

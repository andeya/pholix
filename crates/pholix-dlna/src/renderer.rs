//! DLNA 接收端（MediaRenderer）的纯协议层。
//!
//! 只负责设备描述、SCPD、SOAP 动作解析与传输状态机；UDP/HTTP 由宿主提供。
//! 动作与错误码遵循 UPnP AVTransport / RenderingControl / ConnectionManager。

use std::collections::BTreeMap;
use std::fmt;

pub use crate::{AV_TRANSPORT, RENDERING_CONTROL, SEARCH_TARGET as DEVICE_TYPE};

/// ConnectionManager 服务类型。
pub const CONNECTION_MANAGER: &str = "urn:schemas-upnp-org:service:ConnectionManager:1";

const AV_CONTROL: &str = "/dlna/control/avt";
const AV_EVENT: &str = "/dlna/event/avt";
const AV_SCPD: &str = "/dlna/scpd/avt.xml";
const RC_CONTROL: &str = "/dlna/control/rc";
const RC_EVENT: &str = "/dlna/event/rc";
const RC_SCPD: &str = "/dlna/scpd/rc.xml";
const CM_CONTROL: &str = "/dlna/control/cm";
const CM_EVENT: &str = "/dlna/event/cm";
const CM_SCPD: &str = "/dlna/scpd/cm.xml";

/// 传输状态，序列化为 UPnP 的 `CurrentTransportState`。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TransportState {
    NoMedia,
    Stopped,
    Playing,
    Paused,
}

impl TransportState {
    #[must_use]
    pub const fn as_upnp(self) -> &'static str {
        match self {
            Self::NoMedia => "NO_MEDIA_PRESENT",
            Self::Stopped => "STOPPED",
            Self::Playing => "PLAYING",
            Self::Paused => "PAUSED_PLAYBACK",
        }
    }
}

/// SOAP 控制点发来的传输命令。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Command {
    SetUri { uri: String, metadata: String },
    Play,
    Pause,
    Stop,
    Seek(u64),
    SetVolume(u8),
    SetMute(bool),
}

/// UPnP 错误；`code` 直接进 SOAP Fault。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct UpnpError {
    pub code: u16,
    pub description: &'static str,
}

impl UpnpError {
    pub const INVALID_ACTION: Self = Self {
        code: 401,
        description: "Invalid Action",
    };
    pub const INVALID_ARGS: Self = Self {
        code: 402,
        description: "Invalid Args",
    };
    pub const TRANSITION_UNAVAILABLE: Self = Self {
        code: 701,
        description: "Transition not available",
    };
    pub const SEEK_MODE_NOT_SUPPORTED: Self = Self {
        code: 710,
        description: "Seek mode not supported",
    };
    pub const ILLEGAL_MIME: Self = Self {
        code: 714,
        description: "Illegal MIME-type",
    };
    pub const ACTION_FAILED: Self = Self {
        code: 501,
        description: "Action Failed",
    };
}

impl fmt::Display for UpnpError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "UPnP {}: {}", self.code, self.description)
    }
}

impl std::error::Error for UpnpError {}

/// 一台被投屏的渲染器状态；时间单位为秒。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Renderer {
    uri: String,
    metadata: String,
    transport: TransportState,
    position: u64,
    duration: u64,
    volume: u8,
    muted: bool,
}

impl Default for Renderer {
    fn default() -> Self {
        Self {
            uri: String::new(),
            metadata: String::new(),
            transport: TransportState::NoMedia,
            position: 0,
            duration: 0,
            volume: 50,
            muted: false,
        }
    }
}

impl Renderer {
    #[must_use]
    pub fn uri(&self) -> &str {
        &self.uri
    }

    #[must_use]
    pub fn transport(&self) -> TransportState {
        self.transport
    }

    #[must_use]
    pub fn position(&self) -> u64 {
        self.position
    }

    #[must_use]
    pub fn duration(&self) -> u64 {
        self.duration
    }

    #[must_use]
    pub fn volume(&self) -> u8 {
        self.volume
    }

    #[must_use]
    pub fn muted(&self) -> bool {
        self.muted
    }

    /// 宿主播放器回填实际时长；总时长为 0 时允许任意 seek 位置。
    pub fn set_duration(&mut self, seconds: u64) {
        self.duration = seconds;
        if seconds > 0 {
            self.position = self.position.min(seconds);
        }
    }

    /// 宿主播放器回填实际进度。
    pub fn set_position(&mut self, seconds: u64) {
        self.position = if self.duration > 0 {
            seconds.min(self.duration)
        } else {
            seconds
        };
    }

    /// 应用一条控制命令。
    ///
    /// # Errors
    /// 未设置媒体时的 `Play`、状态不支持的 `Pause`、越界或非法参数。
    pub fn apply(&mut self, command: &Command) -> Result<(), UpnpError> {
        match command {
            Command::SetUri { uri, metadata } => {
                if uri.trim().is_empty() {
                    return Err(UpnpError::INVALID_ARGS);
                }
                self.uri.clone_from(uri);
                self.metadata.clone_from(metadata);
                self.transport = TransportState::Stopped;
                self.position = 0;
                self.duration = 0;
                Ok(())
            }
            Command::Play => {
                if self.uri.is_empty() {
                    return Err(UpnpError::TRANSITION_UNAVAILABLE);
                }
                if self.transport == TransportState::Stopped
                    && self.duration > 0
                    && self.position >= self.duration
                {
                    self.position = 0;
                }
                self.transport = TransportState::Playing;
                Ok(())
            }
            Command::Pause => match self.transport {
                TransportState::Playing => {
                    self.transport = TransportState::Paused;
                    Ok(())
                }
                _ => Err(UpnpError::TRANSITION_UNAVAILABLE),
            },
            Command::Stop => {
                if self.uri.is_empty() {
                    return Err(UpnpError::TRANSITION_UNAVAILABLE);
                }
                self.transport = TransportState::Stopped;
                self.position = 0;
                Ok(())
            }
            Command::Seek(seconds) => {
                if self.uri.is_empty() {
                    return Err(UpnpError::TRANSITION_UNAVAILABLE);
                }
                if self.transport == TransportState::NoMedia {
                    return Err(UpnpError::TRANSITION_UNAVAILABLE);
                }
                self.set_position(*seconds);
                Ok(())
            }
            Command::SetVolume(volume) => {
                if *volume > 100 {
                    return Err(UpnpError::INVALID_ARGS);
                }
                self.volume = *volume;
                Ok(())
            }
            Command::SetMute(muted) => {
                self.muted = *muted;
                Ok(())
            }
        }
    }
}

/// 解析 `SOAPACTION: "service#Action"`；缺引号也接受。
#[must_use]
pub fn parse_action_header(header: &str) -> Option<(&str, &str)> {
    let header = header.trim().trim_matches('"');
    let (service, action) = header.split_once('#')?;
    if service.is_empty() || action.is_empty() {
        return None;
    }
    Some((service, action))
}

/// 从 SOAP 正文提取所有叶字段名与文本。
#[must_use]
pub fn soap_args(xml: &str) -> BTreeMap<String, String> {
    crate::fields(xml).into_iter().collect()
}

/// 把动作与参数映射成命令。
///
/// # Errors
/// 未知服务/动作、缺少参数、无法解析时间或音量。
pub fn command_for(
    service: &str,
    action: &str,
    args: &BTreeMap<String, String>,
) -> Result<Command, UpnpError> {
    match (service, action) {
        (AV_TRANSPORT, "SetAVTransportURI") => Ok(Command::SetUri {
            uri: args.get("CurrentURI").cloned().unwrap_or_default(),
            metadata: args.get("CurrentURIMetaData").cloned().unwrap_or_default(),
        }),
        (AV_TRANSPORT, "Play") => Ok(Command::Play),
        (AV_TRANSPORT, "Pause") => Ok(Command::Pause),
        (AV_TRANSPORT, "Stop") => Ok(Command::Stop),
        (AV_TRANSPORT, "Seek") => {
            if args
                .get("Unit")
                .is_some_and(|unit| unit != "REL_TIME" && unit != "ABS_TIME")
            {
                return Err(UpnpError::SEEK_MODE_NOT_SUPPORTED);
            }
            let target = args.get("Target").ok_or(UpnpError::INVALID_ARGS)?;
            parse_time(target)
                .map(Command::Seek)
                .ok_or(UpnpError::INVALID_ARGS)
        }
        (RENDERING_CONTROL, "SetVolume") => args
            .get("DesiredVolume")
            .and_then(|value| value.parse::<u8>().ok())
            .filter(|value| *value <= 100)
            .map(Command::SetVolume)
            .ok_or(UpnpError::INVALID_ARGS),
        (RENDERING_CONTROL, "SetMute") => args
            .get("DesiredMute")
            .and_then(|value| match value.as_str() {
                "0" | "false" => Some(false),
                "1" | "true" => Some(true),
                _ => None,
            })
            .map(Command::SetMute)
            .ok_or(UpnpError::INVALID_ARGS),
        _ => Err(UpnpError::INVALID_ACTION),
    }
}

/// 解析 UPnP 的 `H+:MM:SS` / `MM:SS` / 纯秒数。
#[must_use]
pub fn parse_time(text: &str) -> Option<u64> {
    let mut seconds = 0_u64;
    let mut parts = 0;
    for part in text.trim().split(':') {
        if part.is_empty() {
            return None;
        }
        seconds = seconds
            .checked_mul(60)?
            .checked_add(part.parse::<u64>().ok()?)?;
        parts += 1;
        if parts > 3 {
            return None;
        }
    }
    (parts > 0).then_some(seconds)
}

/// 把秒数写成 UPnP 的 `H:MM:SS`。
#[must_use]
pub fn format_time(seconds: u64) -> String {
    format!(
        "{}:{:02}:{:02}",
        seconds / 3600,
        seconds % 3600 / 60,
        seconds % 60
    )
}

/// 处理一个控制请求，返回完整 SOAP 响应；错误也转成 SOAP Fault。
#[must_use]
pub fn invoke(renderer: &mut Renderer, service: &str, action: &str, body: &str) -> String {
    let args = soap_args(body);
    let result = match command_for(service, action, &args) {
        Ok(command) => renderer
            .apply(&command)
            .map(|()| response_fields(renderer, service, action)),
        Err(error) if error == UpnpError::INVALID_ACTION && is_query(service, action) => {
            Ok(response_fields(renderer, service, action))
        }
        Err(error) => Err(error),
    };
    match result {
        Ok(fields) => soap_ok(service, action, &fields),
        Err(error) => soap_fault(error),
    }
}

/// 只读动作没有传输命令，直接回状态字段。
fn is_query(service: &str, action: &str) -> bool {
    matches!(
        (service, action),
        (
            AV_TRANSPORT,
            "GetTransportInfo"
                | "GetPositionInfo"
                | "GetMediaInfo"
                | "GetTransportSettings"
                | "GetDeviceCapabilities"
        ) | (RENDERING_CONTROL, "GetVolume" | "GetMute")
            | (CONNECTION_MANAGER, "GetProtocolInfo")
    )
}

fn response_fields(
    renderer: &Renderer,
    service: &str,
    action: &str,
) -> BTreeMap<&'static str, String> {
    let mut fields = BTreeMap::new();
    match (service, action) {
        (AV_TRANSPORT, "GetTransportInfo") => {
            fields.insert(
                "CurrentTransportState",
                renderer.transport.as_upnp().to_owned(),
            );
            fields.insert("CurrentTransportStatus", "OK".to_owned());
            fields.insert("CurrentSpeed", "1".to_owned());
        }
        (AV_TRANSPORT, "GetPositionInfo") => {
            fields.insert("Track", "1".to_owned());
            fields.insert("TrackDuration", format_time(renderer.duration));
            fields.insert("TrackMetaData", renderer.metadata.clone());
            fields.insert("TrackURI", renderer.uri.clone());
            fields.insert("RelTime", format_time(renderer.position));
            fields.insert("AbsTime", format_time(renderer.position));
            fields.insert("RelCount", "0".to_owned());
            fields.insert("AbsCount", "0".to_owned());
        }
        (AV_TRANSPORT, "GetMediaInfo") => {
            fields.insert(
                "NrTracks",
                if renderer.uri.is_empty() { "0" } else { "1" }.to_owned(),
            );
            fields.insert("MediaDuration", format_time(renderer.duration));
            fields.insert("CurrentURI", renderer.uri.clone());
            fields.insert("CurrentURIMetaData", renderer.metadata.clone());
            fields.insert("NextURI", String::new());
            fields.insert("NextURIMetaData", String::new());
            fields.insert("PlayMedium", "NETWORK".to_owned());
            fields.insert("RecordMedium", "NOT_IMPLEMENTED".to_owned());
            fields.insert("WriteStatus", "NOT_IMPLEMENTED".to_owned());
        }
        (AV_TRANSPORT, "GetTransportSettings") => {
            fields.insert("PlayMode", "NORMAL".to_owned());
            fields.insert("RecQualityMode", "NOT_IMPLEMENTED".to_owned());
        }
        (AV_TRANSPORT, "GetDeviceCapabilities") => {
            fields.insert("PlayMedia", "NETWORK".to_owned());
            fields.insert("RecMedia", "NOT_IMPLEMENTED".to_owned());
            fields.insert("RecQualityModes", "NOT_IMPLEMENTED".to_owned());
        }
        (RENDERING_CONTROL, "GetVolume") => {
            fields.insert("CurrentVolume", renderer.volume.to_string());
        }
        (RENDERING_CONTROL, "GetMute") => {
            fields.insert("CurrentMute", u8::from(renderer.muted).to_string());
        }
        (CONNECTION_MANAGER, "GetProtocolInfo") => {
            fields.insert("Source", String::new());
            fields.insert("Sink", SINK_PROTOCOLS.to_owned());
        }
        _ => {}
    }
    fields
}

/// 接收端声明能播放的 MIME；DLNA 控制点据此选择转码。
pub const SINK_PROTOCOLS: &str = "http-get:*:video/mp4:*,http-get:*:video/webm:*,http-get:*:video/x-matroska:*,http-get:*:audio/mpeg:*,http-get:*:audio/mp4:*,http-get:*:application/vnd.apple.mpegurl:*,http-get:*:application/x-mpegURL:*";

/// SOAP 成功响应。
#[must_use]
pub fn soap_ok(service: &str, action: &str, fields: &BTreeMap<&'static str, String>) -> String {
    let mut body = String::new();
    for (name, value) in fields {
        body.push('<');
        body.push_str(name);
        body.push('>');
        if !value.is_empty() {
            body.push_str(&escape(value));
        }
        body.push_str("</");
        body.push_str(name);
        body.push('>');
    }
    format!(
        "<?xml version=\"1.0\" encoding=\"utf-8\"?><s:Envelope xmlns:s=\"http://schemas.xmlsoap.org/soap/envelope/\" s:encodingStyle=\"http://schemas.xmlsoap.org/soap/encoding/\"><s:Body><u:{action}Response xmlns:u=\"{service}\">{body}</u:{action}Response></s:Body></s:Envelope>"
    )
}

/// SOAP Fault；错误码放在 UPnPError 里。
#[must_use]
pub fn soap_fault(error: UpnpError) -> String {
    format!(
        "<?xml version=\"1.0\" encoding=\"utf-8\"?><s:Envelope xmlns:s=\"http://schemas.xmlsoap.org/soap/envelope/\" s:encodingStyle=\"http://schemas.xmlsoap.org/soap/encoding/\"><s:Body><s:Fault><faultcode>s:Client</faultcode><faultstring>UPnPError</faultstring><detail><UPnPError xmlns=\"urn:schemas-upnp-org:control-1-0\"><errorCode>{}</errorCode><errorDescription>{}</errorDescription></UPnPError></detail></s:Fault></s:Body></s:Envelope>",
        error.code, error.description
    )
}

/// 服务描述（SCPD）文档；未知服务返回 `None`。
#[must_use]
pub fn scpd(service: &str) -> Option<String> {
    let (actions, variables) = match service {
        AV_TRANSPORT => (AV_ACTIONS, AV_VARIABLES),
        RENDERING_CONTROL => (RC_ACTIONS, RC_VARIABLES),
        CONNECTION_MANAGER => (CM_ACTIONS, CM_VARIABLES),
        _ => return None,
    };
    Some(format!(
        "<?xml version=\"1.0\" encoding=\"utf-8\"?><scpd xmlns=\"urn:schemas-upnp-org:service-1-0\"><specVersion><major>1</major><minor>0</minor></specVersion><actionList>{actions}</actionList><serviceStateTable>{variables}</serviceStateTable></scpd>"
    ))
}

const AV_ACTIONS: &str = "<action><name>SetAVTransportURI</name><argumentList><argument><name>InstanceID</name><direction>in</direction><relatedStateVariable>A_ARG_TYPE_InstanceID</relatedStateVariable></argument><argument><name>CurrentURI</name><direction>in</direction><relatedStateVariable>AVTransportURI</relatedStateVariable></argument><argument><name>CurrentURIMetaData</name><direction>in</direction><relatedStateVariable>AVTransportURIMetaData</relatedStateVariable></argument></argumentList></action><action><name>Play</name><argumentList><argument><name>InstanceID</name><direction>in</direction><relatedStateVariable>A_ARG_TYPE_InstanceID</relatedStateVariable></argument><argument><name>Speed</name><direction>in</direction><relatedStateVariable>TransportPlaySpeed</relatedStateVariable></argument></argumentList></action><action><name>Pause</name><argumentList><argument><name>InstanceID</name><direction>in</direction><relatedStateVariable>A_ARG_TYPE_InstanceID</relatedStateVariable></argument></argumentList></action><action><name>Stop</name><argumentList><argument><name>InstanceID</name><direction>in</direction><relatedStateVariable>A_ARG_TYPE_InstanceID</relatedStateVariable></argument></argumentList></action><action><name>Seek</name><argumentList><argument><name>InstanceID</name><direction>in</direction><relatedStateVariable>A_ARG_TYPE_InstanceID</relatedStateVariable></argument><argument><name>Unit</name><direction>in</direction><relatedStateVariable>A_ARG_TYPE_SeekMode</relatedStateVariable></argument><argument><name>Target</name><direction>in</direction><relatedStateVariable>A_ARG_TYPE_SeekTarget</relatedStateVariable></argument></argumentList></action><action><name>GetTransportInfo</name><argumentList><argument><name>InstanceID</name><direction>in</direction><relatedStateVariable>A_ARG_TYPE_InstanceID</relatedStateVariable></argument><argument><name>CurrentTransportState</name><direction>out</direction><relatedStateVariable>TransportState</relatedStateVariable></argument><argument><name>CurrentTransportStatus</name><direction>out</direction><relatedStateVariable>TransportStatus</relatedStateVariable></argument><argument><name>CurrentSpeed</name><direction>out</direction><relatedStateVariable>TransportPlaySpeed</relatedStateVariable></argument></argumentList></action><action><name>GetPositionInfo</name><argumentList><argument><name>InstanceID</name><direction>in</direction><relatedStateVariable>A_ARG_TYPE_InstanceID</relatedStateVariable></argument><argument><name>Track</name><direction>out</direction><relatedStateVariable>CurrentTrack</relatedStateVariable></argument><argument><name>TrackDuration</name><direction>out</direction><relatedStateVariable>CurrentTrackDuration</relatedStateVariable></argument><argument><name>TrackMetaData</name><direction>out</direction><relatedStateVariable>CurrentTrackMetaData</relatedStateVariable></argument><argument><name>TrackURI</name><direction>out</direction><relatedStateVariable>CurrentTrackURI</relatedStateVariable></argument><argument><name>RelTime</name><direction>out</direction><relatedStateVariable>RelativeTimePosition</relatedStateVariable></argument><argument><name>AbsTime</name><direction>out</direction><relatedStateVariable>AbsoluteTimePosition</relatedStateVariable></argument><argument><name>RelCount</name><direction>out</direction><relatedStateVariable>RelativeCounterPosition</relatedStateVariable></argument><argument><name>AbsCount</name><direction>out</direction><relatedStateVariable>AbsoluteCounterPosition</relatedStateVariable></argument></argumentList></action><action><name>GetMediaInfo</name><argumentList><argument><name>InstanceID</name><direction>in</direction><relatedStateVariable>A_ARG_TYPE_InstanceID</relatedStateVariable></argument><argument><name>NrTracks</name><direction>out</direction><relatedStateVariable>NumberOfTracks</relatedStateVariable></argument><argument><name>MediaDuration</name><direction>out</direction><relatedStateVariable>CurrentMediaDuration</relatedStateVariable></argument><argument><name>CurrentURI</name><direction>out</direction><relatedStateVariable>AVTransportURI</relatedStateVariable></argument><argument><name>CurrentURIMetaData</name><direction>out</direction><relatedStateVariable>AVTransportURIMetaData</relatedStateVariable></argument><argument><name>NextURI</name><direction>out</direction><relatedStateVariable>NextAVTransportURI</relatedStateVariable></argument><argument><name>NextURIMetaData</name><direction>out</direction><relatedStateVariable>NextAVTransportURIMetaData</relatedStateVariable></argument><argument><name>PlayMedium</name><direction>out</direction><relatedStateVariable>PlaybackStorageMedium</relatedStateVariable></argument><argument><name>RecordMedium</name><direction>out</direction><relatedStateVariable>RecordStorageMedium</relatedStateVariable></argument><argument><name>WriteStatus</name><direction>out</direction><relatedStateVariable>RecordMediumWriteStatus</relatedStateVariable></argument></argumentList></action><action><name>GetTransportSettings</name><argumentList><argument><name>InstanceID</name><direction>in</direction><relatedStateVariable>A_ARG_TYPE_InstanceID</relatedStateVariable></argument><argument><name>PlayMode</name><direction>out</direction><relatedStateVariable>CurrentPlayMode</relatedStateVariable></argument><argument><name>RecQualityMode</name><direction>out</direction><relatedStateVariable>CurrentRecordQualityMode</relatedStateVariable></argument></argumentList></action><action><name>GetDeviceCapabilities</name><argumentList><argument><name>InstanceID</name><direction>in</direction><relatedStateVariable>A_ARG_TYPE_InstanceID</relatedStateVariable></argument><argument><name>PlayMedia</name><direction>out</direction><relatedStateVariable>PossiblePlaybackStorageMedia</relatedStateVariable></argument><argument><name>RecMedia</name><direction>out</direction><relatedStateVariable>PossibleRecordStorageMedia</relatedStateVariable></argument><argument><name>RecQualityModes</name><direction>out</direction><relatedStateVariable>PossibleRecordQualityModes</relatedStateVariable></argument></argumentList></action>";

const AV_VARIABLES: &str = "<stateVariable sendEvents=\"yes\"><name>TransportState</name><dataType>string</dataType><allowedValueList><allowedValue>STOPPED</allowedValue><allowedValue>PLAYING</allowedValue><allowedValue>PAUSED_PLAYBACK</allowedValue><allowedValue>NO_MEDIA_PRESENT</allowedValue><allowedValue>TRANSITIONING</allowedValue></allowedValueList></stateVariable><stateVariable sendEvents=\"no\"><name>TransportStatus</name><dataType>string</dataType><allowedValueList><allowedValue>OK</allowedValue></allowedValueList></stateVariable><stateVariable sendEvents=\"no\"><name>TransportPlaySpeed</name><dataType>string</dataType><allowedValueList><allowedValue>1</allowedValue></allowedValueList></stateVariable><stateVariable sendEvents=\"no\"><name>AVTransportURI</name><dataType>string</dataType></stateVariable><stateVariable sendEvents=\"no\"><name>AVTransportURIMetaData</name><dataType>string</dataType></stateVariable><stateVariable sendEvents=\"no\"><name>NextAVTransportURI</name><dataType>string</dataType></stateVariable><stateVariable sendEvents=\"no\"><name>NextAVTransportURIMetaData</name><dataType>string</dataType></stateVariable><stateVariable sendEvents=\"no\"><name>CurrentTrack</name><dataType>ui4</dataType></stateVariable><stateVariable sendEvents=\"no\"><name>CurrentTrackDuration</name><dataType>string</dataType></stateVariable><stateVariable sendEvents=\"no\"><name>CurrentTrackMetaData</name><dataType>string</dataType></stateVariable><stateVariable sendEvents=\"no\"><name>CurrentTrackURI</name><dataType>string</dataType></stateVariable><stateVariable sendEvents=\"no\"><name>RelativeTimePosition</name><dataType>string</dataType></stateVariable><stateVariable sendEvents=\"no\"><name>AbsoluteTimePosition</name><dataType>string</dataType></stateVariable><stateVariable sendEvents=\"no\"><name>RelativeCounterPosition</name><dataType>i4</dataType></stateVariable><stateVariable sendEvents=\"no\"><name>AbsoluteCounterPosition</name><dataType>i4</dataType></stateVariable><stateVariable sendEvents=\"no\"><name>NumberOfTracks</name><dataType>ui4</dataType></stateVariable><stateVariable sendEvents=\"no\"><name>CurrentMediaDuration</name><dataType>string</dataType></stateVariable><stateVariable sendEvents=\"no\"><name>PlaybackStorageMedium</name><dataType>string</dataType></stateVariable><stateVariable sendEvents=\"no\"><name>RecordStorageMedium</name><dataType>string</dataType></stateVariable><stateVariable sendEvents=\"no\"><name>RecordMediumWriteStatus</name><dataType>string</dataType></stateVariable><stateVariable sendEvents=\"no\"><name>CurrentPlayMode</name><dataType>string</dataType></stateVariable><stateVariable sendEvents=\"no\"><name>CurrentRecordQualityMode</name><dataType>string</dataType></stateVariable><stateVariable sendEvents=\"no\"><name>PossiblePlaybackStorageMedia</name><dataType>string</dataType></stateVariable><stateVariable sendEvents=\"no\"><name>PossibleRecordStorageMedia</name><dataType>string</dataType></stateVariable><stateVariable sendEvents=\"no\"><name>PossibleRecordQualityModes</name><dataType>string</dataType></stateVariable><stateVariable sendEvents=\"no\"><name>A_ARG_TYPE_InstanceID</name><dataType>ui4</dataType></stateVariable><stateVariable sendEvents=\"no\"><name>A_ARG_TYPE_SeekMode</name><dataType>string</dataType><allowedValueList><allowedValue>REL_TIME</allowedValue><allowedValue>ABS_TIME</allowedValue></allowedValueList></stateVariable><stateVariable sendEvents=\"no\"><name>A_ARG_TYPE_SeekTarget</name><dataType>string</dataType></stateVariable>";

const RC_ACTIONS: &str = "<action><name>GetVolume</name><argumentList><argument><name>InstanceID</name><direction>in</direction><relatedStateVariable>A_ARG_TYPE_InstanceID</relatedStateVariable></argument><argument><name>Channel</name><direction>in</direction><relatedStateVariable>A_ARG_TYPE_Channel</relatedStateVariable></argument><argument><name>CurrentVolume</name><direction>out</direction><relatedStateVariable>Volume</relatedStateVariable></argument></argumentList></action><action><name>SetVolume</name><argumentList><argument><name>InstanceID</name><direction>in</direction><relatedStateVariable>A_ARG_TYPE_InstanceID</relatedStateVariable></argument><argument><name>Channel</name><direction>in</direction><relatedStateVariable>A_ARG_TYPE_Channel</relatedStateVariable></argument><argument><name>DesiredVolume</name><direction>in</direction><relatedStateVariable>Volume</relatedStateVariable></argument></argumentList></action><action><name>GetMute</name><argumentList><argument><name>InstanceID</name><direction>in</direction><relatedStateVariable>A_ARG_TYPE_InstanceID</relatedStateVariable></argument><argument><name>Channel</name><direction>in</direction><relatedStateVariable>A_ARG_TYPE_Channel</relatedStateVariable></argument><argument><name>CurrentMute</name><direction>out</direction><relatedStateVariable>Mute</relatedStateVariable></argument></argumentList></action><action><name>SetMute</name><argumentList><argument><name>InstanceID</name><direction>in</direction><relatedStateVariable>A_ARG_TYPE_InstanceID</relatedStateVariable></argument><argument><name>Channel</name><direction>in</direction><relatedStateVariable>A_ARG_TYPE_Channel</relatedStateVariable></argument><argument><name>DesiredMute</name><direction>in</direction><relatedStateVariable>Mute</relatedStateVariable></argument></argumentList></action>";

const RC_VARIABLES: &str = "<stateVariable sendEvents=\"yes\"><name>Volume</name><dataType>ui2</dataType><allowedValueRange><minimum>0</minimum><maximum>100</maximum><step>1</step></allowedValueRange></stateVariable><stateVariable sendEvents=\"yes\"><name>Mute</name><dataType>boolean</dataType></stateVariable><stateVariable sendEvents=\"no\"><name>A_ARG_TYPE_InstanceID</name><dataType>ui4</dataType></stateVariable><stateVariable sendEvents=\"no\"><name>A_ARG_TYPE_Channel</name><dataType>string</dataType><allowedValueList><allowedValue>Master</allowedValue></allowedValueList></stateVariable>";

const CM_ACTIONS: &str = "<action><name>GetProtocolInfo</name><argumentList><argument><name>Source</name><direction>out</direction><relatedStateVariable>SourceProtocolInfo</relatedStateVariable></argument><argument><name>Sink</name><direction>out</direction><relatedStateVariable>SinkProtocolInfo</relatedStateVariable></argument></argumentList></action>";

const CM_VARIABLES: &str = "<stateVariable sendEvents=\"yes\"><name>SourceProtocolInfo</name><dataType>string</dataType></stateVariable><stateVariable sendEvents=\"yes\"><name>SinkProtocolInfo</name><dataType>string</dataType></stateVariable>";

/// 设备描述 XML。
///
/// `base` 只用于生成绝对 URL；传空串时使用根相对路径。
#[must_use]
pub fn description_xml(friendly_name: &str, uuid: &str, base: &str) -> String {
    let base = base.trim_end_matches('/');
    let uuid = uuid.trim();
    let uuid = if uuid.is_empty() {
        "uuid:pholix-renderer".to_owned()
    } else if uuid.starts_with("uuid:") {
        uuid.to_owned()
    } else {
        format!("uuid:{uuid}")
    };
    format_description(friendly_name, &uuid, base)
}

fn format_description(friendly_name: &str, uuid: &str, base: &str) -> String {
    let service = |kind: &str, service_type: &str, control: &str, event: &str, scpd: &str| {
        format!(
            "<service><serviceType>{service_type}</serviceType><serviceId>urn:upnp-org:serviceId:{kind}</serviceId><controlURL>{base}{control}</controlURL><eventSubURL>{base}{event}</eventSubURL><SCPDURL>{base}{scpd}</SCPDURL></service>"
        )
    };
    format!(
        "<?xml version=\"1.0\" encoding=\"utf-8\"?><root xmlns=\"urn:schemas-upnp-org:device-1-0\" xmlns:dlna=\"urn:schemas-dlna-org:device-1-0\"><specVersion><major>1</major><minor>0</minor></specVersion><device><deviceType>{DEVICE_TYPE}</deviceType><friendlyName>{}</friendlyName><manufacturer>Pholix</manufacturer><manufacturerURL>https://github.com/andeya/pholix</manufacturerURL><modelDescription>Pholix DLNA renderer</modelDescription><modelName>Pholix</modelName><modelNumber>1</modelNumber><serialNumber>1</serialNumber><UDN>{uuid}</UDN><dlna:X_DLNADOC>DMR-1.50</dlna:X_DLNADOC><serviceList>{}{}{}</serviceList></device></root>",
        escape(friendly_name),
        service("AVTransport", AV_TRANSPORT, AV_CONTROL, AV_EVENT, AV_SCPD),
        service(
            "RenderingControl",
            RENDERING_CONTROL,
            RC_CONTROL,
            RC_EVENT,
            RC_SCPD
        ),
        service(
            "ConnectionManager",
            CONNECTION_MANAGER,
            CM_CONTROL,
            CM_EVENT,
            CM_SCPD
        ),
    )
}

/// 控制路径对应的服务类型；HTTP 宿主用它分派 SOAP 请求。
#[must_use]
pub fn service_for_path(path: &str) -> Option<&'static str> {
    match path {
        AV_CONTROL => Some(AV_TRANSPORT),
        RC_CONTROL => Some(RENDERING_CONTROL),
        CM_CONTROL => Some(CONNECTION_MANAGER),
        _ => None,
    }
}

/// SCPD 路径对应的服务类型。
#[must_use]
pub fn service_for_scpd(path: &str) -> Option<&'static str> {
    match path {
        AV_SCPD => Some(AV_TRANSPORT),
        RC_SCPD => Some(RENDERING_CONTROL),
        CM_SCPD => Some(CONNECTION_MANAGER),
        _ => None,
    }
}

/// 响应 M-SEARCH 的 200 OK；`location` 是设备描述地址。
#[must_use]
pub fn ssdp_response(location: &str, usn: &str) -> String {
    format!(
        "HTTP/1.1 200 OK\r\nCACHE-CONTROL: max-age=1800\r\nEXT:\r\nLOCATION: {location}\r\nSERVER: Pholix/1.0 UPnP/1.1 DLNADOC/1.50\r\nST: {DEVICE_TYPE}\r\nUSN: {usn}\r\n\r\n"
    )
}

/// 主动通告 `ssdp:alive`；`location` 是设备描述地址。
#[must_use]
pub fn ssdp_alive(usn: &str, location: &str) -> String {
    format!(
        "NOTIFY * HTTP/1.1\r\nHOST: 239.255.255.255:1900\r\nCACHE-CONTROL: max-age=1800\r\nLOCATION: {location}\r\nNT: {DEVICE_TYPE}\r\nNTS: ssdp:alive\r\nSERVER: Pholix/1.0 UPnP/1.1 DLNADOC/1.50\r\nUSN: {usn}\r\n\r\n"
    )
}

/// 下线通告 `ssdp:byebye`。
#[must_use]
pub fn ssdp_byebye(usn: &str) -> String {
    format!(
        "NOTIFY * HTTP/1.1\r\nHOST: 239.255.255.255:1900\r\nNT: {DEVICE_TYPE}\r\nNTS: ssdp:byebye\r\nUSN: {usn}\r\n\r\n"
    )
}

/// 是否是发给本接收端的 M-SEARCH。
#[must_use]
pub fn is_search_request(text: &str) -> bool {
    text.lines()
        .next()
        .is_some_and(|line| line.trim().eq_ignore_ascii_case("M-SEARCH * HTTP/1.1"))
        && text.lines().any(|line| {
            line.split_once(':').is_some_and(|(name, value)| {
                name.trim().eq_ignore_ascii_case("st")
                    && matches!(value.trim(), DEVICE_TYPE | "ssdp:all" | "upnp:rootdevice")
            })
        })
}

fn escape(value: &str) -> String {
    value
        .replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, reason = "测试断言用 unwrap 失败即失败")]

    use super::*;

    fn args(pairs: &[(&str, &str)]) -> BTreeMap<String, String> {
        pairs
            .iter()
            .map(|(key, value)| ((*key).to_owned(), (*value).to_owned()))
            .collect()
    }

    #[test]
    fn description_lists_three_services_and_escapes_the_name() {
        let xml = description_xml("客厅 & <电视>", "abc", "http://192.168.1.2:8080");
        assert!(xml.contains("<friendlyName>客厅 &amp; &lt;电视&gt;</friendlyName>"));
        assert!(xml.contains("<UDN>uuid:abc</UDN>"));
        assert!(xml.contains(AV_TRANSPORT));
        assert!(xml.contains(RENDERING_CONTROL));
        assert!(xml.contains(CONNECTION_MANAGER));
        assert!(xml.contains("http://192.168.1.2:8080/dlna/control/avt"));
        assert!(xml.contains("DMR-1.50"));
        assert_eq!(
            service_for_path("/dlna/control/rc"),
            Some(RENDERING_CONTROL)
        );
        assert_eq!(
            service_for_scpd("/dlna/scpd/cm.xml"),
            Some(CONNECTION_MANAGER)
        );
        assert!(
            scpd(AV_TRANSPORT)
                .unwrap()
                .contains("<name>GetPositionInfo</name>")
        );
        assert!(scpd("unknown").is_none());
    }

    #[test]
    fn parses_soapaction_and_time() {
        assert_eq!(
            parse_action_header("\"urn:schemas-upnp-org:service:AVTransport:1#Play\""),
            Some((AV_TRANSPORT, "Play"))
        );
        assert_eq!(parse_action_header("x#Y"), Some(("x", "Y")));
        assert_eq!(parse_action_header("Play"), None);
        assert_eq!(parse_time("1:02:03"), Some(3_723));
        assert_eq!(parse_time("02:03"), Some(123));
        assert_eq!(parse_time("42"), Some(42));
        assert_eq!(parse_time("1:2:3:4"), None);
        assert_eq!(parse_time("x"), None);
        assert_eq!(format_time(3_723), "1:02:03");
        assert_eq!(format_time(59), "0:00:59");
    }

    #[test]
    fn maps_actions_to_commands_and_rejects_bad_arguments() {
        assert_eq!(
            command_for(
                AV_TRANSPORT,
                "SetAVTransportURI",
                &args(&[("CurrentURI", "http://a/b.mp4")])
            ),
            Ok(Command::SetUri {
                uri: "http://a/b.mp4".to_owned(),
                metadata: String::new()
            })
        );
        assert_eq!(
            command_for(
                AV_TRANSPORT,
                "Seek",
                &args(&[("Unit", "REL_TIME"), ("Target", "00:01:05")])
            ),
            Ok(Command::Seek(65))
        );
        assert_eq!(
            command_for(
                AV_TRANSPORT,
                "Seek",
                &args(&[("Unit", "TRACK_NR"), ("Target", "1")])
            ),
            Err(UpnpError::SEEK_MODE_NOT_SUPPORTED)
        );
        assert_eq!(
            command_for(
                RENDERING_CONTROL,
                "SetVolume",
                &args(&[("DesiredVolume", "150")])
            ),
            Err(UpnpError::INVALID_ARGS)
        );
        assert_eq!(
            command_for(RENDERING_CONTROL, "SetMute", &args(&[("DesiredMute", "1")])),
            Ok(Command::SetMute(true))
        );
        assert_eq!(
            command_for(AV_TRANSPORT, "Nope", &args(&[])),
            Err(UpnpError::INVALID_ACTION)
        );
    }

    #[test]
    fn renderer_enforces_transport_transitions() {
        let mut renderer = Renderer::default();
        assert_eq!(
            renderer.apply(&Command::Play),
            Err(UpnpError::TRANSITION_UNAVAILABLE)
        );
        assert_eq!(
            renderer.apply(&Command::SetUri {
                uri: "http://a/b.mp4".to_owned(),
                metadata: "<meta/>".to_owned()
            }),
            Ok(())
        );
        assert_eq!(renderer.transport(), TransportState::Stopped);
        renderer.apply(&Command::Play).unwrap();
        assert_eq!(renderer.transport(), TransportState::Playing);
        renderer.apply(&Command::Pause).unwrap();
        assert_eq!(renderer.transport(), TransportState::Paused);
        renderer.apply(&Command::Play).unwrap();
        renderer.set_duration(120);
        renderer.apply(&Command::Seek(999)).unwrap();
        assert_eq!(renderer.position(), 120);
        renderer.apply(&Command::Stop).unwrap();
        assert_eq!(renderer.transport(), TransportState::Stopped);
        assert_eq!(renderer.position(), 0);
    }

    #[test]
    fn invoke_returns_state_fields_and_faults() {
        let mut renderer = Renderer::default();
        let uri = invoke(
            &mut renderer,
            AV_TRANSPORT,
            "SetAVTransportURI",
            "<InstanceID>0</InstanceID><CurrentURI>http://a/b.mp4</CurrentURI>",
        );
        assert!(uri.contains("<u:SetAVTransportURIResponse"));
        let play = invoke(
            &mut renderer,
            AV_TRANSPORT,
            "Play",
            "<InstanceID>0</InstanceID>",
        );
        assert!(play.contains("<u:PlayResponse"));
        renderer.set_duration(65);
        renderer.set_position(5);
        let info = invoke(
            &mut renderer,
            AV_TRANSPORT,
            "GetTransportInfo",
            "<InstanceID>0</InstanceID>",
        );
        assert!(info.contains("<CurrentTransportState>PLAYING</CurrentTransportState>"));
        let position = invoke(
            &mut renderer,
            AV_TRANSPORT,
            "GetPositionInfo",
            "<InstanceID>0</InstanceID>",
        );
        assert!(position.contains("<TrackDuration>0:01:05</TrackDuration>"));
        assert!(position.contains("<RelTime>0:00:05</RelTime>"));
        assert!(position.contains("<TrackURI>http://a/b.mp4</TrackURI>"));
        let volume = invoke(
            &mut renderer,
            RENDERING_CONTROL,
            "GetVolume",
            "<InstanceID>0</InstanceID>",
        );
        assert!(volume.contains("<CurrentVolume>50</CurrentVolume>"));
        let fault = invoke(&mut renderer, AV_TRANSPORT, "Nope", "");
        assert!(fault.contains("<errorCode>401</errorCode>"));
        assert!(fault.contains("Invalid Action"));
        let wrong_service = invoke(&mut renderer, AV_TRANSPORT, "GetVolume", "");
        assert!(wrong_service.contains("<errorCode>401</errorCode>"));
    }

    #[test]
    fn ssdp_messages_advertise_the_renderer_and_filter_searches() {
        let response = ssdp_response("http://192.168.1.2:8080/desc.xml", "uuid:abc");
        assert!(response.starts_with("HTTP/1.1 200 OK"));
        assert!(response.contains("ST: urn:schemas-upnp-org:device:MediaRenderer:1"));
        assert!(response.contains("LOCATION: http://192.168.1.2:8080/desc.xml"));
        let alive = ssdp_alive("uuid:abc", "http://192.168.1.2:8080/desc.xml");
        assert!(alive.starts_with("NOTIFY * HTTP/1.1"));
        assert!(alive.contains("NTS: ssdp:alive"));
        assert!(ssdp_byebye("uuid:abc").contains("NTS: ssdp:byebye"));
        assert!(is_search_request(
            "M-SEARCH * HTTP/1.1\r\nST: urn:schemas-upnp-org:device:MediaRenderer:1\r\n\r\n"
        ));
        assert!(is_search_request(
            "M-SEARCH * HTTP/1.1\r\nST: ssdp:all\r\n\r\n"
        ));
        assert!(!is_search_request(
            "M-SEARCH * HTTP/1.1\r\nST: urn:schemas-upnp-org:device:MediaServer:1\r\n\r\n"
        ));
        assert!(!is_search_request(
            "NOTIFY * HTTP/1.1\r\nST: ssdp:all\r\n\r\n"
        ));
    }

    #[test]
    fn protocol_info_declares_common_media_types() {
        let mut renderer = Renderer::default();
        let response = invoke(&mut renderer, CONNECTION_MANAGER, "GetProtocolInfo", "");
        assert!(response.contains("video/mp4"));
        assert!(response.contains("application/vnd.apple.mpegurl"));
        assert!(response.contains("<Source></Source>"));
    }
}

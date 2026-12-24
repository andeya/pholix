//! SSDP/UPnP 发现与 AVTransport 投屏协议层。
//!
//! 对应 TV `app/src/main/java/com/fongmi/android/tv/dlna/`；HTTP 收发由宿主提供，
//! 本 crate 只负责发现报文、设备描述解析与 SOAP 载荷。

#![cfg(not(target_arch = "wasm32"))]

use std::net::{Ipv4Addr, SocketAddrV4, UdpSocket};
use std::time::{Duration, Instant};

use quick_xml::Reader;
use quick_xml::events::Event;

pub mod host;
pub mod media;
pub mod renderer;

/// 媒体渲染器搜索目标。
pub const SEARCH_TARGET: &str = "urn:schemas-upnp-org:device:MediaRenderer:1";
/// SSDP 组播地址。
pub const SSDP_ADDR: SocketAddrV4 = SocketAddrV4::new(Ipv4Addr::new(239, 255, 255, 255), 1900);
/// AVTransport 服务类型。
pub const AV_TRANSPORT: &str = "urn:schemas-upnp-org:service:AVTransport:1";
/// RenderingControl 服务类型（音量/静音）。
pub const RENDERING_CONTROL: &str = "urn:schemas-upnp-org:service:RenderingControl:1";

/// 一次 SSDP 发现的设备入口。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Device {
    /// 设备描述 URL。
    pub location: String,
    /// 唯一服务名；同一设备可能响应多个 ST。
    pub usn: String,
}

/// M-SEARCH 请求报文。
#[must_use]
pub fn search_request() -> String {
    format!(
        "M-SEARCH * HTTP/1.1\r\nHOST: 239.255.255.255:1900\r\nMAN: \"ssdp:discover\"\r\nMX: 2\r\nST: {SEARCH_TARGET}\r\n\r\n"
    )
}

/// 在 `timeout` 内搜索网络上的媒体渲染器。
///
/// # Errors
/// UDP 套接字绑定、发送失败，或超时值超出平台范围。
pub fn search(timeout: Duration) -> std::io::Result<Vec<Device>> {
    let socket = UdpSocket::bind((Ipv4Addr::UNSPECIFIED, 0))?;
    socket.set_read_timeout(Some(Duration::from_millis(200)))?;
    socket.send_to(search_request().as_bytes(), SSDP_ADDR)?;
    let deadline = Instant::now() + timeout;
    let mut devices: Vec<Device> = Vec::new();
    let mut buffer = [0_u8; 2048];
    while Instant::now() < deadline {
        let Ok((size, _)) = socket.recv_from(&mut buffer) else {
            continue;
        };
        let Ok(text) = std::str::from_utf8(&buffer[..size]) else {
            continue;
        };
        let Some(device) = parse_response(text) else {
            continue;
        };
        if !devices
            .iter()
            .any(|known| known.location == device.location)
        {
            devices.push(device);
        }
    }
    Ok(devices)
}

/// 解析 SSDP 响应中的 `LOCATION` 与 `USN`；缺一不可。
#[must_use]
pub fn parse_response(text: &str) -> Option<Device> {
    let mut location = None;
    let mut usn = None;
    for line in text.lines() {
        let Some((name, value)) = line.split_once(':') else {
            continue;
        };
        let value = value.trim();
        if name.eq_ignore_ascii_case("location") {
            location = Some(value.to_owned());
        } else if name.eq_ignore_ascii_case("usn") {
            usn = Some(value.to_owned());
        }
    }
    Some(Device {
        location: location?,
        usn: usn?,
    })
}

/// 设备描述里展示的名称。
#[must_use]
pub fn friendly_name(xml: &str) -> Option<String> {
    fields(xml)
        .into_iter()
        .find(|(name, _)| name == "friendlyName")
        .map(|(_, value)| value)
}

/// AVTransport 的控制 URL，相对路径按设备描述地址解析。
#[must_use]
pub fn control_url(xml: &str, location: &str) -> Option<String> {
    service_control_url(xml, location, AV_TRANSPORT)
}

/// 指定服务类型的控制 URL；相对路径按设备描述地址解析。
#[must_use]
pub fn service_control_url(xml: &str, location: &str, service: &str) -> Option<String> {
    let mut in_service = false;
    let mut control = None;
    for (name, value) in fields(xml) {
        match name.as_str() {
            "serviceType" => in_service = value == service,
            "controlURL" if in_service && !value.is_empty() => {
                control = Some(resolve(location, &value));
            }
            _ => {}
        }
    }
    control
}

/// 设备描述中 `serviceType`/`controlURL` 等文本字段，按文档顺序返回。
pub(crate) fn fields(xml: &str) -> Vec<(String, String)> {
    let mut reader = Reader::from_str(xml);
    reader.config_mut().trim_text(true);
    let mut current = String::new();
    let mut out = Vec::new();
    loop {
        match reader.read_event() {
            Ok(Event::Start(tag)) => {
                current = String::from_utf8_lossy(tag.name().as_ref()).into_owned();
            }
            Ok(Event::Text(text)) => {
                if !current.is_empty() {
                    let value = text
                        .unescape()
                        .map(|value| value.into_owned())
                        .unwrap_or_default();
                    if !value.is_empty() {
                        out.push((current.clone(), value));
                    }
                }
            }
            Ok(Event::End(_)) => current.clear(),
            Ok(Event::Eof) | Err(_) => break,
            _ => {}
        }
    }
    out
}

/// 把相对 URL 拼到设备描述地址上。
fn resolve(base: &str, path: &str) -> String {
    if path.contains("://") {
        return path.to_owned();
    }
    let Some(scheme) = base.find("://") else {
        return path.to_owned();
    };
    let after = &base[scheme + 3..];
    let host_end = after.find('/').unwrap_or(after.len());
    let origin = &base[..scheme + 3 + host_end];
    if path.starts_with('/') {
        format!("{origin}{path}")
    } else {
        let dir = base.rfind('/').map_or(base, |index| &base[..index]);
        format!("{dir}/{path}")
    }
}

/// SOAP 请求信封。
#[must_use]
pub fn envelope(action: &str, body: &str) -> String {
    envelope_for(AV_TRANSPORT, action, body)
}

/// 指定服务的 SOAP 请求信封。
#[must_use]
pub fn envelope_for(service: &str, action: &str, body: &str) -> String {
    format!(
        "<?xml version=\"1.0\" encoding=\"utf-8\"?><s:Envelope xmlns:s=\"http://schemas.xmlsoap.org/soap/envelope/\" s:encodingStyle=\"http://schemas.xmlsoap.org/soap/encoding/\"><s:Body><u:{action} xmlns:u=\"{service}\">{body}</u:{action}></s:Body></s:Envelope>"
    )
}

/// `SetAVTransportURI` 的参数。
#[must_use]
pub fn set_uri_body(uri: &str) -> String {
    format!(
        "<InstanceID>0</InstanceID><CurrentURI>{}</CurrentURI><CurrentURIMetaData></CurrentURIMetaData>",
        escape(uri)
    )
}

/// `Play` 的参数。
#[must_use]
pub const fn play_body() -> &'static str {
    "<InstanceID>0</InstanceID><Speed>1</Speed>"
}

/// `Pause` 的参数。
#[must_use]
pub const fn pause_body() -> &'static str {
    "<InstanceID>0</InstanceID><Speed>1</Speed>"
}

/// `Stop` 的参数。
#[must_use]
pub const fn stop_body() -> &'static str {
    "<InstanceID>0</InstanceID>"
}

/// `Seek` 的参数；`seconds` 转为 `HH:MM:SS`。
#[must_use]
pub fn seek_body(seconds: u64) -> String {
    let seconds = seconds.min(99 * 3600 + 59 * 60 + 59);
    format!(
        "<InstanceID>0</InstanceID><Unit>REL_TIME</Unit><Target>{:02}:{:02}:{:02}</Target>",
        seconds / 3600,
        seconds % 3600 / 60,
        seconds % 60
    )
}

/// `GetPositionInfo` 的参数。
#[must_use]
pub const fn get_position_info_body() -> &'static str {
    "<InstanceID>0</InstanceID>"
}

/// `GetPositionInfo`：返回 `(已播放秒, 总时长秒)`；缺字段或时长为 0 返回 `None`。
#[must_use]
pub fn parse_position_info(xml: &str) -> Option<(u64, u64)> {
    let mut position = None;
    let mut duration = None;
    for (name, value) in fields(xml) {
        match name.as_str() {
            "RelTime" => position = renderer::parse_time(&value),
            "TrackDuration" => duration = renderer::parse_time(&value),
            _ => {}
        }
    }
    let duration = duration.filter(|duration| *duration > 0)?;
    Some((position.unwrap_or(0), duration))
}

/// `SetVolume` 的参数；音量限制在 0..=100。
#[must_use]
pub fn set_volume_body(volume: u8) -> String {
    format!(
        "<InstanceID>0</InstanceID><Channel>Master</Channel><DesiredVolume>{}</DesiredVolume>",
        volume.min(100)
    )
}

/// `GetVolume` 的参数。
#[must_use]
pub const fn get_volume_body() -> &'static str {
    "<InstanceID>0</InstanceID><Channel>Master</Channel>"
}

/// 从 `GetVolume` 响应里取 `CurrentVolume`。
#[must_use]
pub fn parse_volume(xml: &str) -> Option<u8> {
    fields(xml)
        .into_iter()
        .find(|(name, _)| name == "CurrentVolume")
        .and_then(|(_, value)| value.parse::<u16>().ok())
        .map(|value| value.min(100) as u8)
}

/// SOAPAction 头的值（含引号）。
#[must_use]
pub fn soap_action(action: &str) -> String {
    soap_action_for(AV_TRANSPORT, action)
}

/// 指定服务的 SOAPAction 头值（含引号）。
#[must_use]
pub fn soap_action_for(service: &str, action: &str) -> String {
    format!("\"{service}#{action}\"")
}

/// SOAP Fault 的错误描述；成功响应返回 `None`。
#[must_use]
pub fn fault(text: &str) -> Option<String> {
    let fields = fields(text);
    fields
        .iter()
        .find(|(name, _)| name == "errorDescription")
        .map(|(_, value)| value.clone())
        .or_else(|| {
            fields
                .iter()
                .find(|(name, _)| name == "errorCode")
                .map(|(_, value)| format!("SOAP {value}"))
        })
}

pub(crate) fn escape(value: &str) -> String {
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

    const DESCRIPTION: &str = r#"<?xml version="1.0"?>
<root xmlns="urn:schemas-upnp-org:device-1-0">
  <device>
    <friendlyName>客厅电视</friendlyName>
    <serviceList>
      <service>
        <serviceType>urn:schemas-upnp-org:service:RenderingControl:1</serviceType>
        <controlURL>/rc.xml</controlURL>
      </service>
      <service>
        <serviceType>urn:schemas-upnp-org:service:AVTransport:1</serviceType>
        <controlURL>upnp/control/avt</controlURL>
      </service>
    </serviceList>
  </device>
</root>"#;

    #[test]
    fn position_info_reads_rel_time_and_duration() {
        let xml = "<u:GetPositionInfoResponse><TrackDuration>00:45:10</TrackDuration><RelTime>00:12:34</RelTime></u:GetPositionInfoResponse>";
        assert_eq!(parse_position_info(xml), Some((754, 2710)));
        assert_eq!(
            parse_position_info("<TrackDuration>NOT_IMPLEMENTED</TrackDuration>"),
            None
        );
    }

    #[test]
    fn reads_the_renderer_name_and_av_control_url() {
        assert_eq!(friendly_name(DESCRIPTION).as_deref(), Some("客厅电视"));
        assert_eq!(
            control_url(DESCRIPTION, "http://10.0.0.8:49152/desc.xml").as_deref(),
            Some("http://10.0.0.8:49152/upnp/control/avt")
        );
        assert_eq!(
            control_url(DESCRIPTION, "http://10.0.0.8:49152/x/desc.xml").as_deref(),
            Some("http://10.0.0.8:49152/x/upnp/control/avt")
        );
    }

    #[test]
    fn absolute_control_urls_stay_untouched() {
        let xml = DESCRIPTION.replace("upnp/control/avt", "http://192.168.1.2:8080/avt");
        assert_eq!(
            control_url(&xml, "http://10.0.0.8/desc.xml").as_deref(),
            Some("http://192.168.1.2:8080/avt")
        );
    }

    #[test]
    fn parses_ssdp_headers_case_insensitively() {
        let text = "HTTP/1.1 200 OK\r\nLOCATION: http://10.0.0.8:49152/desc.xml\r\nUsn: uuid:1::urn:schemas-upnp-org:device:MediaRenderer:1\r\n\r\n";
        let device = parse_response(text).unwrap();
        assert_eq!(device.location, "http://10.0.0.8:49152/desc.xml");
        assert_eq!(
            device.usn,
            "uuid:1::urn:schemas-upnp-org:device:MediaRenderer:1"
        );
        assert!(parse_response("HTTP/1.1 200 OK\r\n\r\n").is_none());
    }

    #[test]
    fn set_uri_escapes_xml_and_wraps_the_action() {
        let body = set_uri_body("http://a/b?x=1&y=<2>");
        assert!(body.contains("x=1&amp;y=&lt;2&gt;"));
        let xml = envelope("SetAVTransportURI", &body);
        assert!(xml.starts_with("<?xml"));
        assert!(xml.contains("<u:SetAVTransportURI"));
        assert!(xml.contains("</u:SetAVTransportURI>"));
        assert_eq!(
            soap_action("Play"),
            "\"urn:schemas-upnp-org:service:AVTransport:1#Play\""
        );
    }

    #[test]
    fn finds_rendering_control_and_builds_volume_actions() {
        assert_eq!(
            service_control_url(DESCRIPTION, "http://10.0.0.8/desc.xml", RENDERING_CONTROL)
                .as_deref(),
            Some("http://10.0.0.8/rc.xml")
        );
        assert!(set_volume_body(200).contains("<DesiredVolume>100</DesiredVolume>"));
        assert!(set_volume_body(35).contains("<DesiredVolume>35</DesiredVolume>"));
        assert_eq!(parse_volume("<CurrentVolume>42</CurrentVolume>"), Some(42));
        assert_eq!(
            parse_volume("<CurrentVolume>420</CurrentVolume>"),
            Some(100)
        );
        assert_eq!(parse_volume("<Volume>42</Volume>"), None);
    }

    #[test]
    fn seek_formats_rel_time_and_wraps_the_av_envelope() {
        assert!(seek_body(65).contains("<Target>00:01:05</Target>"));
        assert!(seek_body(3_723).contains("<Target>01:02:03</Target>"));
        let xml = envelope_for(RENDERING_CONTROL, "SetVolume", &set_volume_body(10));
        assert!(xml.contains(&format!("xmlns:u=\"{RENDERING_CONTROL}\"")));
        assert_eq!(
            soap_action_for(RENDERING_CONTROL, "SetVolume"),
            "\"urn:schemas-upnp-org:service:RenderingControl:1#SetVolume\""
        );
    }

    #[test]
    fn reports_a_soap_fault_description() {
        let fault_xml = r#"<s:Envelope><s:Body><s:Fault><detail><UPnPError><errorCode>714</errorCode><errorDescription>Illegal MIME-type</errorDescription></UPnPError></detail></s:Fault></s:Body></s:Envelope>"#;
        assert_eq!(fault(fault_xml).as_deref(), Some("Illegal MIME-type"));
        assert_eq!(fault("<ok/>"), None);
    }
}

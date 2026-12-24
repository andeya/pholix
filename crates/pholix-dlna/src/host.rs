//! DLNA 接收端的 HTTP/SSDP 宿主。
//!
//! `handle` 是纯请求分派，可直接测试；`start` 绑定 HTTP 端口、启动 M-SEARCH 响应线程，
//! 并在退出时发送 `ssdp:byebye`。播放器进度通过共享的 [`Renderer`] 回填。

use std::io::Write as _;
use std::net::{Ipv4Addr, SocketAddr, TcpListener, TcpStream, UdpSocket};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;
use std::time::Duration;

use pholix_server::{Request, Response};

use crate::renderer::{
    Renderer, description_xml, invoke, is_search_request, parse_action_header, scpd,
    service_for_path, service_for_scpd, ssdp_alive, ssdp_byebye, ssdp_response,
};
use crate::{SEARCH_TARGET, SSDP_ADDR};

const XML: &str = "text/xml; charset=\"utf-8\"";
const EVENT_TIMEOUT: &str = "Second-1800";
const EVENT_XML: &str = "text/xml; charset=\"utf-8\"";

/// 一个 GENA 订阅；`last` 是上次已发送的事件正文，用于去重。
#[derive(Debug)]
struct Subscription {
    sid: String,
    callback: String,
    path: String,
    seq: u32,
    last: String,
}

/// GENA 订阅表；`handle` 只登记，事件由 `Host::notify_events` 发送。
#[derive(Debug, Default)]
pub struct Eventing {
    subs: Mutex<Vec<Subscription>>,
    next: AtomicU64,
}

impl Eventing {
    /// 登记 `SUBSCRIBE`；返回 `SID` 响应。
    #[must_use]
    pub fn subscribe(&self, request: &Request) -> Response {
        let Some(callback) = request
            .headers
            .get("callback")
            .and_then(|value| parse_callback(value))
        else {
            return Response::text(412, "text/plain; charset=\"utf-8\"", "missing CALLBACK");
        };
        let sid = format!(
            "uuid:pholix-event-{}",
            self.next.fetch_add(1, Ordering::Relaxed) + 1
        );
        let subscription = Subscription {
            sid: sid.clone(),
            callback,
            path: request.path.clone(),
            seq: 0,
            last: String::new(),
        };
        self.subs
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .push(subscription);
        let mut response = Response::text(200, EVENT_XML, "");
        response.headers.insert("SID".to_owned(), sid);
        response
            .headers
            .insert("TIMEOUT".to_owned(), EVENT_TIMEOUT.to_owned());
        response
    }

    /// 取消 `SUBSCRIBE`；未知 `SID` 返回 412。
    #[must_use]
    pub fn unsubscribe(&self, request: &Request) -> Response {
        let Some(sid) = request.headers.get("sid") else {
            return Response::text(412, "text/plain; charset=\"utf-8\"", "missing SID");
        };
        let mut subs = self
            .subs
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let before = subs.len();
        subs.retain(|sub| &sub.sid != sid);
        if subs.len() == before {
            return Response::text(412, "text/plain; charset=\"utf-8\"", "unknown SID");
        }
        Response::text(200, EVENT_XML, "")
    }

    /// 把当前状态推给变化了的订阅；每个订阅串行发送，失败即移除。
    pub fn notify(&self, renderer: &Renderer) {
        let mut subs = self
            .subs
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if subs.is_empty() {
            return;
        }
        subs.retain_mut(|sub| {
            let body = event_body(&sub.path, renderer);
            if body == sub.last {
                return true;
            }
            sub.last.clone_from(&body);
            let result = send_notify(&sub.callback, &sub.sid, sub.seq, &body);
            sub.seq = sub.seq.saturating_add(1);
            result.is_ok()
        });
    }

    /// 当前订阅数。
    #[must_use]
    pub fn len(&self) -> usize {
        self.subs
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .len()
    }

    /// 是否没有订阅。
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }
}

fn parse_callback(value: &str) -> Option<String> {
    let start = value.find('<')? + 1;
    let end = start + value[start..].find('>')?;
    let url = &value[start..end];
    let rest = url.strip_prefix("http://")?;
    (!rest.is_empty() && !rest.contains(char::is_whitespace)).then(|| url.to_owned())
}

fn event_body(path: &str, renderer: &Renderer) -> String {
    let (service, namespace, body) = if path.ends_with("/rc") {
        (
            "urn:schemas-upnp-org:service:RenderingControl:1",
            "urn:schemas-upnp-org:metadata-1-0/RCS/",
            format!(
                "<Volume channel=\"Master\" val=\"{}\"/><Mute channel=\"Master\" val=\"{}\" />",
                renderer.volume(),
                u8::from(renderer.muted())
            ),
        )
    } else {
        (
            "urn:schemas-upnp-org:service:AVTransport:1",
            "urn:schemas-upnp-org:metadata-1-0/AVT/",
            format!(
                "<TransportState val=\"{}\"/><CurrentTrackURI val=\"{}\"/><CurrentTrackDuration val=\"{}\"/><CurrentTransportActions val=\"{}\"/>",
                transport(renderer.transport()),
                escape(renderer.uri()),
                duration(renderer.duration()),
                actions(renderer.transport())
            ),
        )
    };
    format!(
        "<?xml version=\"1.0\" encoding=\"utf-8\"?>\
<e:propertyset xmlns:e=\"urn:schemas-upnp-org:event-1-0\"><e:property><LastChange>\
&lt;Event xmlns=\"{namespace}\"&gt;&lt;InstanceID val=\"0\"&gt;\
&lt;{}&gt;{}&lt;/{}&gt;\
&lt;/InstanceID&gt;&lt;/Event&gt;\
</LastChange></e:property></e:propertyset>",
        service, body, service
    )
}

fn transport(state: crate::renderer::TransportState) -> &'static str {
    use crate::renderer::TransportState;
    match state {
        TransportState::NoMedia => "NO_MEDIA_PRESENT",
        TransportState::Stopped => "STOPPED",
        TransportState::Playing => "PLAYING",
        TransportState::Paused => "PAUSED_PLAYBACK",
    }
}

fn duration(seconds: u64) -> String {
    format!(
        "{:02}:{:02}:{:02}",
        seconds / 3600,
        (seconds / 60) % 60,
        seconds % 60
    )
}

fn actions(state: crate::renderer::TransportState) -> &'static str {
    use crate::renderer::TransportState;
    match state {
        TransportState::Playing => "Pause,Stop,Seek",
        TransportState::Paused => "Play,Stop,Seek",
        TransportState::Stopped => "Play,Stop,Seek",
        TransportState::NoMedia => "Stop",
    }
}

fn escape(value: &str) -> String {
    value
        .replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
}

fn send_notify(callback: &str, sid: &str, seq: u32, body: &str) -> Result<(), String> {
    let target = callback
        .strip_prefix("http://")
        .ok_or_else(|| "callback must be http".to_owned())?;
    let (host, path) = target
        .split_once('/')
        .map_or((target, ""), |(host, path)| (host, path));
    let mut stream = TcpStream::connect(host).map_err(|error| error.to_string())?;
    let _ = stream.set_write_timeout(Some(Duration::from_secs(2)));
    let request = format!(
        "NOTIFY /{path} HTTP/1.1\r\nHOST: {host}\r\nCONTENT-TYPE: {EVENT_XML}\r\n\
NT: upnp:event\r\nNTS: upnp:propchange\r\nSID: {sid}\r\nSEQ: {seq}\r\n\
CONTENT-LENGTH: {}\r\nCONNECTION: close\r\n\r\n{body}",
        body.len()
    );
    stream
        .write_all(request.as_bytes())
        .map_err(|error| error.to_string())
}

/// 接收端对外暴露的信息。
#[derive(Debug, Clone)]
pub struct HostConfig {
    /// 控制点看到的设备名。
    pub friendly_name: String,
    /// `uuid:...` 或裸 uuid；空值使用固定回退。
    pub uuid: String,
    /// 设备描述基地址，带末尾 `/`。
    pub base_url: String,
    /// 事件订阅表；`start` 与描述共用。
    pub events: Arc<Eventing>,
}

impl HostConfig {
    /// 用 `http://<ip>:<port>/` 生成配置。
    #[must_use]
    pub fn new(
        friendly_name: impl Into<String>,
        uuid: impl Into<String>,
        ip: Ipv4Addr,
        port: u16,
    ) -> Self {
        Self {
            friendly_name: friendly_name.into(),
            uuid: uuid.into(),
            base_url: format!("http://{ip}:{port}/"),
            events: Arc::new(Eventing::default()),
        }
    }

    /// SSDP `LOCATION`。
    #[must_use]
    pub fn location(&self) -> String {
        format!("{}/description.xml", self.base_url.trim_end_matches('/'))
    }

    /// SSDP `USN`；uuid 缺 `uuid:` 前缀时补齐。
    #[must_use]
    pub fn usn(&self) -> String {
        let uuid = self.uuid.trim();
        let uuid = if uuid.is_empty() {
            "uuid:pholix-renderer".to_owned()
        } else if uuid.starts_with("uuid:") {
            uuid.to_owned()
        } else {
            format!("uuid:{uuid}")
        };
        format!("{uuid}::{SEARCH_TARGET}")
    }
}

/// 处理一个 HTTP 请求；不执行网络 I/O。
#[must_use]
pub fn handle(request: &Request, renderer: &mut Renderer, config: &HostConfig) -> Response {
    match (request.method.as_str(), request.path.as_str()) {
        ("GET", "/description.xml") => Response::text(
            200,
            XML,
            description_xml(&config.friendly_name, &config.uuid, &config.base_url),
        ),
        ("GET", path) if service_for_scpd(path).is_some() => {
            match scpd(service_for_scpd(path).unwrap_or_default()) {
                Some(body) => Response::text(200, XML, body),
                None => not_found(),
            }
        }
        ("POST", path) if service_for_path(path).is_some() => {
            let service = service_for_path(path).unwrap_or_default();
            let Some(action) = request
                .headers
                .get("soapaction")
                .and_then(|header| parse_action_header(header))
                .map(|(_, action)| action)
            else {
                return Response::text(400, "text/plain; charset=\"utf-8\"", "missing SOAPACTION");
            };
            let body = String::from_utf8_lossy(&request.body);
            let response = invoke(renderer, service, action, &body);
            let status = if response.contains("<s:Fault>") {
                500
            } else {
                200
            };
            Response::text(status, XML, response)
        }
        ("SUBSCRIBE", path) if path.starts_with("/dlna/event/") => config.events.subscribe(request),
        ("UNSUBSCRIBE", path) if path.starts_with("/dlna/event/") => {
            config.events.unsubscribe(request)
        }
        _ => not_found(),
    }
}

fn not_found() -> Response {
    Response::text(404, "text/plain; charset=\"utf-8\"", "not found")
}

/// 运行中的接收端；丢弃时停止 SSDP 并通告下线。
#[derive(Debug)]
pub struct Host {
    addr: SocketAddr,
    location: String,
    renderer: Arc<Mutex<Renderer>>,
    events: Arc<Eventing>,
    ssdp: Ssdp,
}

impl Host {
    /// HTTP 监听地址。
    #[must_use]
    pub fn addr(&self) -> SocketAddr {
        self.addr
    }

    /// 设备描述地址；使用配置的局域网 IP，不是监听用的 `0.0.0.0`。
    #[must_use]
    pub fn location(&self) -> &str {
        &self.location
    }

    /// 当前渲染器状态。
    #[must_use]
    pub fn renderer(&self) -> Arc<Mutex<Renderer>> {
        Arc::clone(&self.renderer)
    }

    /// 把渲染器当前状态推给 GENA 订阅；未变化时不发网络请求。
    pub fn notify_events(&self) {
        let renderer = self
            .renderer
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        self.events.notify(&renderer);
    }

    /// 当前事件订阅数。
    #[must_use]
    pub fn subscribers(&self) -> usize {
        self.events.len()
    }
}

impl Drop for Host {
    fn drop(&mut self) {
        self.ssdp.stop();
    }
}

/// 启动 HTTP 接收端与 SSDP 响应线程。
///
/// `ip` 必须是对局域网可见的地址；`bind` 通常是 `0.0.0.0:0`。
///
/// # Errors
/// HTTP 绑定、线程创建或 SSDP `1900` 绑定失败。
pub fn start(
    renderer: Arc<Mutex<Renderer>>,
    friendly_name: &str,
    uuid: &str,
    ip: Ipv4Addr,
    bind: SocketAddr,
) -> Result<Host, String> {
    let listener = TcpListener::bind(bind).map_err(|error| error.to_string())?;
    let addr = listener.local_addr().map_err(|error| error.to_string())?;
    let config = HostConfig::new(friendly_name, uuid, ip, addr.port());
    let events = Arc::clone(&config.events);
    let location = config.location();
    let usn = config.usn();

    let handler = {
        let renderer = Arc::clone(&renderer);
        let config = config.clone();
        Arc::new(move |request: Request| {
            let mut renderer = renderer
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            handle(&request, &mut renderer, &config)
        })
    };
    let server =
        pholix_server::serve_listener(listener, handler).map_err(|error| error.to_string())?;
    let addr = server.addr();
    let ssdp = Ssdp::start(location.clone(), usn)?;
    Ok(Host {
        addr,
        location,
        renderer,
        events,
        ssdp,
    })
}

/// 选择一个对局域网可见的 IPv4；无网络接口时回退回环。
#[must_use]
pub fn local_ipv4() -> Ipv4Addr {
    UdpSocket::bind((Ipv4Addr::UNSPECIFIED, 0))
        .and_then(|socket| {
            socket.connect((Ipv4Addr::new(8, 8, 8, 8), 80))?;
            socket.local_addr()
        })
        .ok()
        .and_then(|addr| match addr.ip() {
            std::net::IpAddr::V4(ip) if !ip.is_unspecified() => Some(ip),
            _ => None,
        })
        .unwrap_or(Ipv4Addr::LOCALHOST)
}

#[derive(Debug)]
struct Ssdp {
    stop: Arc<AtomicBool>,
    handle: Option<JoinHandle<()>>,
    usn: String,
}

impl Ssdp {
    fn start(location: String, usn: String) -> Result<Self, String> {
        let socket = UdpSocket::bind((Ipv4Addr::UNSPECIFIED, 1900))
            .map_err(|error| format!("ssdp bind: {error}"))?;
        socket
            .join_multicast_v4(SSDP_ADDR.ip(), &Ipv4Addr::UNSPECIFIED)
            .map_err(|error| format!("ssdp multicast: {error}"))?;
        socket
            .set_read_timeout(Some(Duration::from_millis(300)))
            .map_err(|error| error.to_string())?;
        let stop = Arc::new(AtomicBool::new(false));
        let thread_stop = Arc::clone(&stop);
        let thread_usn = usn.clone();
        let alive = ssdp_alive(&usn, &location);
        let _ = socket.send_to(alive.as_bytes(), SSDP_ADDR);
        let handle = std::thread::Builder::new()
            .name("pholix-dlna-ssdp".to_owned())
            .spawn(move || {
                let mut buffer = [0_u8; 2048];
                while !thread_stop.load(Ordering::Relaxed) {
                    let Ok((size, peer)) = socket.recv_from(&mut buffer) else {
                        continue;
                    };
                    let Ok(text) = std::str::from_utf8(&buffer[..size]) else {
                        continue;
                    };
                    if renderer_search(text) {
                        let _ =
                            socket.send_to(ssdp_response(&location, &thread_usn).as_bytes(), peer);
                    }
                }
            })
            .map_err(|error| error.to_string())?;
        Ok(Self {
            stop,
            handle: Some(handle),
            usn,
        })
    }

    fn stop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        if let Some(handle) = self.handle.take() {
            let _ = handle.join();
        }
        if let Ok(socket) = UdpSocket::bind((Ipv4Addr::UNSPECIFIED, 0)) {
            let _ = socket.send_to(ssdp_byebye(&self.usn).as_bytes(), SSDP_ADDR);
        }
    }
}

fn renderer_search(text: &str) -> bool {
    is_search_request(text)
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, reason = "测试断言用 unwrap 失败即失败")]

    use std::io::{Read, Write};
    use std::net::TcpStream;

    use super::*;
    use crate::renderer::{AV_TRANSPORT, TransportState};

    fn config() -> HostConfig {
        HostConfig::new("客厅", "uuid:test", Ipv4Addr::new(192, 168, 1, 2), 8888)
    }

    fn request(method: &str, path: &str) -> Request {
        Request {
            method: method.to_owned(),
            path: path.to_owned(),
            query: std::collections::BTreeMap::new(),
            headers: std::collections::BTreeMap::new(),
            body: Vec::new(),
            remote: None,
        }
    }

    #[test]
    fn description_and_scpd_use_the_configured_base() {
        let mut renderer = Renderer::default();
        let response = handle(
            &request("GET", "/description.xml"),
            &mut renderer,
            &config(),
        );
        assert_eq!(response.status, 200);
        let body = String::from_utf8(response.body).unwrap();
        assert!(body.contains("<friendlyName>客厅</friendlyName>"));
        assert!(body.contains("http://192.168.1.2:8888/dlna/control/avt"));
        assert!(body.contains("<UDN>uuid:test</UDN>"));

        let response = handle(
            &request("GET", "/dlna/scpd/avt.xml"),
            &mut renderer,
            &config(),
        );
        assert_eq!(response.status, 200);
        let body = String::from_utf8(response.body).unwrap();
        assert!(body.contains("SetAVTransportURI"));
    }

    #[test]
    fn soap_actions_mutate_the_renderer_and_queries_return_state() {
        let mut renderer = Renderer::default();
        let mut set = request("POST", "/dlna/control/avt");
        set.headers.insert(
            "soapaction".to_owned(),
            format!("\"{AV_TRANSPORT}#SetAVTransportURI\""),
        );
        set.body = br#"<u:SetAVTransportURI xmlns:u="urn:schemas-upnp-org:service:AVTransport:1"><CurrentURI>http://media/a.mp4</CurrentURI><CurrentURIMetaData></CurrentURIMetaData></u:SetAVTransportURI>"#.to_vec();
        let response = handle(&set, &mut renderer, &config());
        assert_eq!(response.status, 200);
        assert!(
            String::from_utf8(response.body)
                .unwrap()
                .contains("SetAVTransportURIResponse")
        );
        assert_eq!(renderer.uri(), "http://media/a.mp4");

        let mut play = request("POST", "/dlna/control/avt");
        play.headers
            .insert("soapaction".to_owned(), format!("\"{AV_TRANSPORT}#Play\""));
        play.body = br#"<u:Play xmlns:u="urn:schemas-upnp-org:service:AVTransport:1"><Speed>1</Speed></u:Play>"#.to_vec();
        assert_eq!(handle(&play, &mut renderer, &config()).status, 200);
        assert!(matches!(renderer.transport(), TransportState::Playing));

        let mut query = request("POST", "/dlna/control/avt");
        query.headers.insert(
            "soapaction".to_owned(),
            format!("\"{AV_TRANSPORT}#GetPositionInfo\""),
        );
        let response = handle(&query, &mut renderer, &config());
        let body = String::from_utf8(response.body).unwrap();
        assert!(body.contains("<TrackURI>http://media/a.mp4</TrackURI>"));
    }

    #[test]
    fn bad_requests_and_faults_use_http_statuses() {
        let mut renderer = Renderer::default();
        assert_eq!(
            handle(&request("GET", "/nope"), &mut renderer, &config()).status,
            404
        );
        assert_eq!(
            handle(
                &request("POST", "/dlna/control/avt"),
                &mut renderer,
                &config()
            )
            .status,
            400
        );
        let mut play = request("POST", "/dlna/control/avt");
        play.headers
            .insert("soapaction".to_owned(), format!("\"{AV_TRANSPORT}#Play\""));
        let response = handle(&play, &mut renderer, &config());
        assert_eq!(response.status, 500);
        assert!(
            String::from_utf8(response.body)
                .unwrap()
                .contains("<errorCode>701</errorCode>")
        );
    }

    #[test]
    fn subscribe_returns_a_sid_and_timeout() {
        let mut renderer = Renderer::default();
        let response = handle(
            &req(
                "SUBSCRIBE",
                "/dlna/event/avt",
                &[("callback", "<http://127.0.0.1:9/event>")],
            ),
            &mut renderer,
            &config(),
        );
        assert_eq!(response.status, 200);
        assert!(response.headers["SID"].starts_with("uuid:pholix-event-"));
        assert_eq!(response.headers["TIMEOUT"], EVENT_TIMEOUT);
    }

    #[test]
    fn http_listener_serves_the_description() {
        let listener = TcpListener::bind(("127.0.0.1", 0)).unwrap();
        let addr = listener.local_addr().unwrap();
        let config = HostConfig::new("test", "uuid:test", Ipv4Addr::LOCALHOST, addr.port());
        let renderer = Arc::new(Mutex::new(Renderer::default()));
        let handler = {
            let renderer = Arc::clone(&renderer);
            Arc::new(move |request: Request| {
                let mut renderer = renderer.lock().unwrap();
                handle(&request, &mut renderer, &config)
            })
        };
        let server = pholix_server::serve_listener(listener, handler).unwrap();
        let mut stream = TcpStream::connect(server.addr()).unwrap();
        stream
            .write_all(b"GET /description.xml HTTP/1.1\r\nHost: x\r\nConnection: close\r\n\r\n")
            .unwrap();
        let mut response = String::new();
        stream.read_to_string(&mut response).unwrap();
        assert!(response.starts_with("HTTP/1.1 200 OK"));
        assert!(response.contains("Pholix DLNA renderer"));
    }

    #[test]
    fn usn_and_location_are_absolute() {
        let config = config();
        assert_eq!(config.location(), "http://192.168.1.2:8888/description.xml");
        assert_eq!(config.usn(), format!("uuid:test::{SEARCH_TARGET}"));
    }

    fn req(method: &str, path: &str, headers: &[(&str, &str)]) -> Request {
        Request {
            method: method.to_owned(),
            path: path.to_owned(),
            query: std::collections::BTreeMap::new(),
            headers: headers
                .iter()
                .map(|(name, value)| ((*name).to_owned(), (*value).to_owned()))
                .collect(),
            body: Vec::new(),
            remote: None,
        }
    }

    #[test]
    fn subscribe_requires_a_callback_and_tracks_the_sid() {
        let config = config();
        let missing = handle(
            &req("SUBSCRIBE", "/dlna/event/rc", &[]),
            &mut Renderer::default(),
            &config,
        );
        assert_eq!(missing.status, 412);
        let subscribed = handle(
            &req(
                "SUBSCRIBE",
                "/dlna/event/rc",
                &[("callback", "<http://127.0.0.1:9/event>")],
            ),
            &mut Renderer::default(),
            &config,
        );
        assert_eq!(subscribed.status, 200);
        let sid = subscribed.headers.get("SID").unwrap();
        assert!(sid.starts_with("uuid:pholix-event-"));
        assert_eq!(config.events.len(), 1);
        let wrong = handle(
            &req("UNSUBSCRIBE", "/dlna/event/rc", &[("sid", "uuid:nope")]),
            &mut Renderer::default(),
            &config,
        );
        assert_eq!(wrong.status, 412);
        let removed = handle(
            &req("UNSUBSCRIBE", "/dlna/event/rc", &[("sid", sid)]),
            &mut Renderer::default(),
            &config,
        );
        assert_eq!(removed.status, 200);
        assert!(config.events.is_empty());
    }

    #[test]
    fn notify_posts_the_changed_state_to_the_callback() {
        let listener = TcpListener::bind(("127.0.0.1", 0)).unwrap();
        let addr = listener.local_addr().unwrap();
        let config = config();
        let callback = format!("<http://{addr}/event>");
        let response = config.events.subscribe(&req(
            "SUBSCRIBE",
            "/dlna/event/avt",
            &[("callback", &callback)],
        ));
        assert_eq!(response.status, 200);
        let server = std::thread::spawn(move || {
            let (mut stream, _) = listener.accept().unwrap();
            let mut buffer = [0_u8; 4096];
            let size = stream.read(&mut buffer).unwrap();
            String::from_utf8_lossy(&buffer[..size]).into_owned()
        });
        let renderer = Renderer::default();
        config.events.notify(&renderer);
        let request = server.join().unwrap();
        assert!(request.starts_with("NOTIFY /event HTTP/1.1"));
        assert!(request.contains("SEQ: 0"));
        assert!(request.contains("NO_MEDIA_PRESENT"));
        assert_eq!(config.events.len(), 1);
    }

    #[test]
    fn event_body_reports_transport_and_volume() {
        let config = config();
        let mut renderer = Renderer::default();
        renderer.set_duration(65);
        let body = event_body("/dlna/event/avt", &renderer);
        assert!(body.contains("NO_MEDIA_PRESENT"));
        assert!(body.contains("00:01:05"));
        let body = event_body("/dlna/event/rc", &renderer);
        assert!(body.contains("<Volume channel=\"Master\""));
        assert!(config.events.is_empty());
    }
}

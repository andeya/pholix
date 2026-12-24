//! `youtubei/v1/player` 请求：POST 播放器 JSON，交给 [`crate::extract`] 解析。
//!
//! TV 走 NewPipe 的 extractor；这里直接按 InnerTube 协议请求，客户端档位与
//! `clientVersion` 需要真实响应校正（见 `PORTING.md`）。

use pholix_net::http::{ClientConfig, HttpClient, Request};
use pholix_net::options::RequestOptions;

use crate::extract::ExtractError;

/// 请求失败的分类。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RequestError {
    /// 网络层失败（DNS、TLS、超时）或正文不是 UTF-8。
    Network(String),
    /// 非 2xx 状态码。
    Status(u16),
    /// 正文不是 JSON，或缺少 `streamingData`。
    Extract(ExtractError),
}

impl std::fmt::Display for RequestError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Network(error) => write!(f, "player request failed: {error}"),
            Self::Status(status) => write!(f, "player request returned {status}"),
            Self::Extract(error) => error.fmt(f),
        }
    }
}

impl std::error::Error for RequestError {}

impl From<ExtractError> for RequestError {
    fn from(error: ExtractError) -> Self {
        Self::Extract(error)
    }
}

/// 播放器客户端档位（TV `clientInfo`）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ClientProfile {
    pub name: &'static str,
    pub version: &'static str,
    /// `ANDROID` 客户端需要 `androidSdkVersion`，其它为 `None`。
    pub android_sdk: Option<u32>,
}

/// TV 默认档位：`ANDROID`（SABR 与 `ustreamerConfig` 只在移动客户端返回）。
pub const ANDROID: ClientProfile = ClientProfile {
    name: "ANDROID",
    version: "19.44.38",
    android_sdk: Some(30),
};

/// `403`/限制时的回退档位。
pub const WEB: ClientProfile = ClientProfile {
    name: "WEB",
    version: "2.20241126.01.00",
    android_sdk: None,
};

/// `player` 端点（`prettyPrint=false`，TV 同款）。
pub const PLAYER_URL: &str = "https://www.youtube.com/youtubei/v1/player?prettyPrint=false";

/// 请求正文：InnerTube context + `videoId`。
#[must_use]
pub fn player_body(video_id: &str, client: &ClientProfile) -> String {
    let sdk = client
        .android_sdk
        .map(|sdk| format!(",\"androidSdkVersion\":{sdk}"))
        .unwrap_or_default();
    format!(
        "{{\"context\":{{\"client\":{{\"clientName\":\"{}\",\"clientVersion\":\"{}\",\"hl\":\"en\",\"gl\":\"US\"{sdk}}}}},\"videoId\":\"{video_id}\",\"contentCheckOk\":true,\"racyCheckOk\":true}}",
        client.name, client.version
    )
}

/// 一次 `player` 请求的结果：原始正文 + 实际生效的档位。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PlayerResponse {
    pub body: String,
    pub client: ClientProfile,
}

/// 用 [`ANDROID`] 请求播放器 JSON，`403`/限制时回退 [`WEB`] 再试一次。
///
/// # Errors
/// 网络失败、两次请求都不是 2xx，或正文不是 UTF-8。
pub fn request_player(video_id: &str) -> Result<PlayerResponse, RequestError> {
    match request_with(video_id, &ANDROID, PLAYER_URL) {
        Ok(body) => Ok(PlayerResponse {
            body,
            client: ANDROID,
        }),
        Err(RequestError::Status(_)) | Err(RequestError::Extract(ExtractError::Unavailable(_))) => {
            let body = request_with(video_id, &WEB, PLAYER_URL)?;
            Ok(PlayerResponse { body, client: WEB })
        }
        Err(error) => Err(error),
    }
}

/// 指定档位与端点请求一次（插件自定义客户端与测试使用）。
///
/// # Errors
/// 网络失败或非 2xx。
pub fn request_with(
    video_id: &str,
    client: &ClientProfile,
    url: &str,
) -> Result<String, RequestError> {
    let http = HttpClient::new(&ClientConfig {
        user_agent: format!("{}/{}", client.name, client.version),
        cookie_store: false,
        ..ClientConfig::default()
    })
    .map_err(|error| RequestError::Network(error.to_string()))?;
    let request = Request {
        url: url.to_owned(),
        options: RequestOptions {
            method: "POST".to_owned(),
            timeout_ms: 20_000,
            redirect: true,
            cookie: false,
            headers: [
                ("content-type", "application/json"),
                ("x-youtube-client-version", client.version),
                ("accept", "application/json"),
            ]
            .into_iter()
            .map(|(name, value)| (name.to_owned(), value.to_owned()))
            .collect(),
            body: Some(player_body(video_id, client)),
        },
    };
    let response = http
        .execute(&request)
        .map_err(|error| RequestError::Network(error.to_string()))?;
    if !(200..300).contains(&response.status) {
        return Err(RequestError::Status(response.status));
    }
    Ok(response.text())
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, reason = "测试断言用 unwrap 失败即失败")]

    use std::io::{Read as _, Write as _};
    use std::net::TcpListener;

    use super::*;
    use crate::extract::parse_player;

    fn fixture() -> &'static str {
        include_str!("../tests/fixtures/player.json")
    }

    /// 单次请求的 mock：固定状态与正文，并把请求全文发回主线程。
    fn serve(
        status: &'static str,
        body: &'static str,
    ) -> (String, std::sync::mpsc::Receiver<String>) {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let address = listener.local_addr().unwrap();
        let (tx, rx) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            let Ok((mut stream, _)) = listener.accept() else {
                return;
            };
            let mut seen = Vec::new();
            let mut chunk = [0u8; 1024];
            while let Ok(count) = stream.read(&mut chunk) {
                if count == 0 {
                    break;
                }
                seen.extend_from_slice(&chunk[..count]);
                if let Some(head_end) = find(&seen, b"\r\n\r\n") {
                    let head = String::from_utf8_lossy(&seen[..head_end]).to_ascii_lowercase();
                    let length = head
                        .lines()
                        .find_map(|line| line.strip_prefix("content-length:"))
                        .and_then(|value| value.trim().parse::<usize>().ok())
                        .unwrap_or(0);
                    if seen.len() >= head_end + 4 + length {
                        break;
                    }
                }
            }
            let _ = tx.send(String::from_utf8_lossy(&seen).into_owned());
            let head = format!(
                "HTTP/1.1 {status}\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n\r\n",
                body.len()
            );
            let _ = stream.write_all(head.as_bytes());
            let _ = stream.write_all(body.as_bytes());
        });
        (
            format!("http://{address}/youtubei/v1/player?prettyPrint=false"),
            rx,
        )
    }

    fn find(bytes: &[u8], needle: &[u8]) -> Option<usize> {
        bytes
            .windows(needle.len())
            .position(|window| window == needle)
    }

    #[test]
    fn body_carries_context_client_and_video_id() {
        let body = player_body("dQw4w9WgXcQ", &ANDROID);
        assert!(body.contains("\"clientName\":\"ANDROID\""));
        assert!(body.contains("\"clientVersion\":\"19.44.38\""));
        assert!(body.contains("\"androidSdkVersion\":30"));
        assert!(body.contains("\"videoId\":\"dQw4w9WgXcQ\""));
        assert!(!player_body("id", &WEB).contains("androidSdkVersion"));
    }

    #[test]
    fn posts_the_player_body_and_parses_the_reply() {
        let (url, seen) = serve("200 OK", fixture());
        let body = request_with("dQw4w9WgXcQ", &ANDROID, &url).unwrap();
        let extraction = parse_player(&body).unwrap();
        assert_eq!(extraction.audio.len(), 2);
        assert_eq!(
            extraction.select_video(720).map(|format| format.itag),
            Some(136)
        );

        let request = seen.recv().unwrap().to_ascii_lowercase();
        assert!(request.starts_with("post /youtubei/v1/player?prettyprint=false"));
        assert!(request.contains("content-type: application/json"));
        assert!(request.contains("x-youtube-client-version: 19.44.38"));
        assert!(request.contains("\"videoid\":\"dqw4w9wgxcq\""));
        assert!(request.contains("\"androidsdkversion\":30"));
    }

    #[test]
    fn non_success_status_is_reported() {
        let (url, _seen) = serve("403 Forbidden", "{}");
        assert_eq!(
            request_with("id", &ANDROID, &url),
            Err(RequestError::Status(403))
        );
    }
}

//! SABR HTTP 传输（TV `runtime/.../newpipe/SabrConnection`）。

use std::io::Read;

use pholix_net::http::{ClientConfig, HttpClient, Request};
use pholix_net::options::RequestOptions;
use pholix_playback::sabr::{MAX_RESPONSE_BYTES, Response, SabrError, SabrSession, Segment};
use url::Url;

/// 单次响应允许的正文上限（TV `SabrSession.MAX_RESPONSE_BYTES`）。
pub const RESPONSE_BUDGET: usize = MAX_RESPONSE_BYTES;

/// SABR 传输错误：端点非法、协议状态机、网络与内容协商。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TransportError {
    /// 端点不是 `https://*.googlevideo.com:443`。
    Endpoint(String),
    /// 协议状态机错误（验证、取消、分帧）。
    Sabr(SabrError),
    /// 连接、TLS 或读超时。
    Network(String),
    /// 非 2xx 状态码。
    Http(u16),
    /// 响应 `Content-Type` 不是 `vnd.yt-ump`。
    ContentType(String),
    /// 未知的分段压缩算法。
    Compression(i32),
    /// 解压后的总量超过 [`RESPONSE_BUDGET`]。
    Oversized,
    /// 压缩流损坏。
    Decompress,
}

impl std::fmt::Display for TransportError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Endpoint(endpoint) => write!(f, "invalid SABR endpoint: {endpoint}"),
            Self::Sabr(error) => write!(f, "SABR: {error}"),
            Self::Network(error) => write!(f, "SABR network: {error}"),
            Self::Http(status) => write!(f, "SABR HTTP {status}"),
            Self::ContentType(kind) => write!(f, "unexpected SABR content type: {kind}"),
            Self::Compression(kind) => write!(f, "unsupported SABR compression {kind}"),
            Self::Oversized => f.write_str("oversized SABR response"),
            Self::Decompress => f.write_str("corrupt SABR segment"),
        }
    }
}

impl std::error::Error for TransportError {}

impl From<SabrError> for TransportError {
    fn from(error: SabrError) -> Self {
        Self::Sabr(error)
    }
}

/// 一条 SABR 连接：持有会话状态、请求计数与 HTTP 客户端。
pub struct Transport {
    endpoint: Url,
    nonce: String,
    number: u32,
    session: SabrSession,
    client: HttpClient,
}

impl Transport {
    /// 绑定端点与播放器选择的 `cpn`；端点必须是 `https://*.googlevideo.com:443`。
    ///
    /// # Errors
    /// 端点不满足 TV `SabrConnection.parseEndpoint` 的约束，或 HTTP 客户端无法初始化。
    pub fn open(endpoint: &str, nonce: &str, session: SabrSession) -> Result<Self, TransportError> {
        let url = parse_endpoint(endpoint)?;
        let client = HttpClient::new(&ClientConfig {
            cookie_store: false,
            ..ClientConfig::default()
        })
        .map_err(|error| TransportError::Network(error.to_string()))?;
        Ok(Self {
            endpoint: url,
            nonce: nonce.to_owned(),
            number: 0,
            session,
            client,
        })
    }

    #[cfg(test)]
    fn for_test(endpoint: &str, nonce: &str, session: SabrSession, client: HttpClient) -> Self {
        Self {
            endpoint: Url::parse(endpoint).expect("测试端点必须是合法 URL"),
            nonce: nonce.to_owned(),
            number: 0,
            session,
            client,
        }
    }

    /// 请求下一批分段：构造 SABR 请求、POST 并解压，成功返回本次响应的分段。
    ///
    /// 会话的续传令牌与验证状态在返回前已推进，调用方只需消费 `segments`。
    /// 返回 `redirect` 时调用方应 [`Transport::set_endpoint`] 换地址。
    ///
    /// # Errors
    /// 端点、网络、状态码、内容协商、压缩或协议状态机错误。
    pub fn next(
        &mut self,
        position_ms: i64,
        initialized: bool,
    ) -> Result<Response, TransportError> {
        let body = self.session.request(position_ms, initialized)?;
        let url = self.request_url();
        let mut options = RequestOptions {
            method: "POST".to_owned(),
            timeout_ms: 30_000,
            redirect: false,
            ..RequestOptions::default()
        };
        for (name, value) in [
            ("content-type", "application/x-protobuf"),
            ("accept", "application/vnd.yt-ump"),
            ("accept-encoding", "identity"),
        ] {
            options.headers.insert(name.to_owned(), value.to_owned());
        }
        let request = Request {
            url: url.to_string(),
            options,
        };
        let response = self
            .client
            .execute_bytes(&request, &body)
            .map_err(|error| TransportError::Network(error.to_string()))?;
        if !response.is_success() {
            return Err(TransportError::Http(response.status));
        }
        let kind = response
            .header("content-type")
            .unwrap_or_default()
            .to_owned();
        if !kind.to_ascii_lowercase().contains("vnd.yt-ump") {
            return Err(TransportError::ContentType(kind));
        }
        if response.body.len() > RESPONSE_BUDGET {
            return Err(TransportError::Oversized);
        }
        let mut parsed = self.session.read(&response.body)?;
        parsed.segments = decode_segments(parsed.segments)?;
        self.session.advance(&parsed);
        Ok(parsed)
    }

    /// 切到新的端点（`redirect` 或换源后调用），同样要求 `https://*.googlevideo.com:443`。
    ///
    /// # Errors
    /// 端点不满足约束。
    pub fn set_endpoint(&mut self, endpoint: &str) -> Result<(), TransportError> {
        self.endpoint = parse_endpoint(endpoint)?;
        Ok(())
    }

    /// 当前会话（验证状态、取消令牌）。
    #[must_use]
    pub fn session(&self) -> &SabrSession {
        &self.session
    }

    fn request_url(&mut self) -> Url {
        self.number = self.number.wrapping_add(1);
        let mut url = self.endpoint.clone();
        let mut pairs: Vec<(String, String)> = url
            .query_pairs()
            .map(|(key, value)| (key.into_owned(), value.into_owned()))
            .collect();
        pairs.retain(|(key, _)| key != "rn");
        for (key, value) in [("alr", "yes"), ("cpn", self.nonce.as_str())] {
            if !pairs.iter().any(|(existing, _)| existing == key) {
                pairs.push((key.to_owned(), value.to_owned()));
            }
        }
        pairs.push(("rn".to_owned(), self.number.to_string()));
        url.set_query(None);
        url.query_pairs_mut().extend_pairs(pairs);
        url
    }
}

/// TV `SabrConnection.parseEndpoint`：HTTPS + `.googlevideo.com` + 443。
fn parse_endpoint(value: &str) -> Result<Url, TransportError> {
    let url =
        Url::parse(value.trim()).map_err(|error| TransportError::Endpoint(error.to_string()))?;
    let host = url.host_str().unwrap_or_default();
    if url.scheme() != "https" || !host.ends_with(".googlevideo.com") {
        return Err(TransportError::Endpoint(value.to_owned()));
    }
    if url.port().is_some_and(|port| port != 443) {
        return Err(TransportError::Endpoint(value.to_owned()));
    }
    Ok(url)
}

/// 按 `compression` 解压全部分段，并用同一份总量预算限制解压结果。
fn decode_segments(segments: Vec<Segment>) -> Result<Vec<Segment>, TransportError> {
    let mut remaining = RESPONSE_BUDGET;
    let mut decoded = Vec::with_capacity(segments.len());
    for segment in segments {
        let data = decode_payload(segment.compression, &segment.data, &mut remaining)?;
        decoded.push(Segment { data, ..segment });
    }
    Ok(decoded)
}

fn decode_payload(
    compression: i32,
    data: &[u8],
    remaining: &mut usize,
) -> Result<Vec<u8>, TransportError> {
    let decoded = match compression {
        0 => data.to_vec(),
        1 => read_all(flate2::read::GzDecoder::new(data), *remaining)?,
        2 => read_all(brotli::Decompressor::new(data, 8192), *remaining)?,
        other => return Err(TransportError::Compression(other)),
    };
    if decoded.len() > *remaining {
        return Err(TransportError::Oversized);
    }
    *remaining -= decoded.len();
    Ok(decoded)
}

/// 读到 EOF，`budget` 用尽即停（多读 1 字节用于判定超限）。
fn read_all(mut reader: impl Read, budget: usize) -> Result<Vec<u8>, TransportError> {
    let mut out = Vec::new();
    reader
        .by_ref()
        .take(budget as u64 + 1)
        .read_to_end(&mut out)
        .map_err(|_| TransportError::Decompress)?;
    Ok(out)
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, reason = "测试断言用 unwrap 失败即失败")]

    use std::io::Write as _;
    use std::net::TcpListener;
    use std::sync::{Arc, Mutex};

    use pholix_net::http::{ClientConfig, HttpClient};
    use pholix_playback::sabr::{Itag, SabrData, SabrSession};

    use super::*;

    const AUDIO: i32 = 251;
    const VIDEO: i32 = 137;

    fn session() -> SabrSession {
        let data = SabrData {
            client_id: 1,
            client_version: "1.0".to_owned(),
            // URL-safe base64("x")，无填充。
            ustreamer_config: "eA".to_owned(),
        };
        SabrSession::new(
            "video-id",
            &data,
            &Itag {
                id: AUDIO,
                ..Itag::default()
            },
            &Itag {
                id: VIDEO,
                ..Itag::default()
            },
            640,
            360,
            None,
        )
        .unwrap()
    }

    fn client() -> HttpClient {
        HttpClient::new(&ClientConfig {
            cookie_store: false,
            ..ClientConfig::default()
        })
        .unwrap()
    }

    fn transport(endpoint: &str) -> Transport {
        Transport::for_test(endpoint, "NONCE", session(), client())
    }

    // ---- UMP 构造 ----

    fn varint(mut value: u64, out: &mut Vec<u8>) {
        while value >= 0x80 {
            out.push((value as u8) | 0x80);
            value >>= 7;
        }
        out.push(value as u8);
    }

    fn field_varint(out: &mut Vec<u8>, field: u64, value: u64) {
        varint(field << 3, out);
        varint(value, out);
    }

    fn part(out: &mut Vec<u8>, kind: u64, payload: &[u8]) {
        varint(kind, out);
        varint(payload.len() as u64, out);
        out.extend_from_slice(payload);
    }

    fn push_segment(out: &mut Vec<u8>, id: u8, itag: i32, init: bool, seq: u32, data: &[u8]) {
        let mut header = Vec::new();
        field_varint(&mut header, 1, u64::from(id));
        field_varint(&mut header, 3, itag as u64);
        if init {
            field_varint(&mut header, 8, 1);
        }
        field_varint(&mut header, 9, u64::from(seq));
        field_varint(&mut header, 14, data.len() as u64);
        part(out, 20, &header);
        let mut media = vec![id];
        media.extend_from_slice(data);
        part(out, 21, &media);
        part(out, 22, &[id]);
    }

    // ---- 本地 mock 服务器 ----

    struct Reply {
        status: u16,
        content_type: &'static str,
        body: Vec<u8>,
    }

    fn serve(replies: Vec<Reply>) -> (String, Arc<Mutex<Vec<String>>>) {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let address = listener.local_addr().unwrap();
        let seen = Arc::new(Mutex::new(Vec::new()));
        let log = Arc::clone(&seen);
        std::thread::spawn(move || {
            for reply in replies {
                let Ok((mut stream, _)) = listener.accept() else {
                    return;
                };
                let mut buffer = Vec::new();
                let mut chunk = [0u8; 2048];
                loop {
                    let count = stream.read(&mut chunk).unwrap();
                    if count == 0 {
                        break;
                    }
                    buffer.extend_from_slice(&chunk[..count]);
                    if buffer.windows(4).any(|window| window == b"\r\n\r\n") {
                        break;
                    }
                }
                log.lock()
                    .unwrap()
                    .push(String::from_utf8_lossy(&buffer).into_owned());
                let head = format!(
                    "HTTP/1.1 {} X\r\ncontent-type: {}\r\ncontent-length: {}\r\nconnection: close\r\n\r\n",
                    reply.status,
                    reply.content_type,
                    reply.body.len()
                );
                stream.write_all(head.as_bytes()).unwrap();
                stream.write_all(&reply.body).unwrap();
            }
        });
        (format!("http://{address}/videoplayback"), seen)
    }

    // ---- 端点校验 ----

    #[test]
    fn endpoint_must_be_https_googlevideo_on_443() {
        assert!(Transport::open("http://rr1.googlevideo.com/x", "n", session()).is_err());
        assert!(Transport::open("https://rr1.googlevideo.com.evil.io/x", "n", session()).is_err());
        assert!(Transport::open("https://rr1.googlevideo.com:8443/x", "n", session()).is_err());
        assert!(
            Transport::open(
                "https://rr1---sn-abc.googlevideo.com/videoplayback",
                "n",
                session()
            )
            .is_ok()
        );
        assert!(
            Transport::open(
                "https://rr1.googlevideo.com:443/videoplayback",
                "n",
                session()
            )
            .is_ok()
        );
    }

    #[test]
    fn request_url_carries_counter_alr_and_cpn() {
        let mut transport = transport("http://127.0.0.1:1/videoplayback?expire=7&alr=no");
        let first = transport.request_url();
        assert_eq!(
            first.query_pairs().collect::<Vec<_>>(),
            vec![
                ("expire".into(), "7".into()),
                ("alr".into(), "no".into()),
                ("cpn".into(), "NONCE".into()),
                ("rn".into(), "1".into()),
            ]
        );
        let second = transport.request_url();
        assert_eq!(
            second
                .query_pairs()
                .filter(|(key, _)| key == "rn")
                .map(|(_, value)| value.into_owned())
                .collect::<Vec<_>>(),
            vec!["2".to_owned()]
        );
    }

    // ---- 分段解压 ----

    fn gzip(data: &[u8]) -> Vec<u8> {
        use std::io::Write as _;
        let mut encoder = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::fast());
        encoder.write_all(data).unwrap();
        encoder.finish().unwrap()
    }

    fn brotli(data: &[u8]) -> Vec<u8> {
        let mut out = Vec::new();
        {
            let mut writer = brotli::CompressorWriter::new(&mut out, 4096, 5, 22);
            writer.write_all(data).unwrap();
        }
        out
    }

    fn segment(compression: i32, data: Vec<u8>) -> Segment {
        Segment {
            itag: VIDEO,
            sequence: 1,
            compression,
            data,
        }
    }

    #[test]
    fn decodes_plain_gzip_and_brotli_segments() {
        let plain = vec![segment(0, b"plain".to_vec())];
        assert_eq!(decode_segments(plain).unwrap()[0].data, b"plain");

        let gzipped = vec![segment(1, gzip(b"gzip"))];
        assert_eq!(decode_segments(gzipped).unwrap()[0].data, b"gzip");

        let brotlied = vec![segment(2, brotli(b"brotli"))];
        assert_eq!(decode_segments(brotlied).unwrap()[0].data, b"brotli");
    }

    #[test]
    fn unknown_compression_and_corrupt_payload_fail() {
        assert!(matches!(
            decode_segments(vec![segment(9, vec![0])]),
            Err(TransportError::Compression(9))
        ));
        assert!(matches!(
            decode_segments(vec![segment(1, b"not gzip".to_vec())]),
            Err(TransportError::Decompress)
        ));
    }

    // ---- 端到端 ----

    #[test]
    fn posts_protobuf_ump_and_returns_decoded_segments() {
        let mut body = Vec::new();
        push_segment(&mut body, 1, VIDEO, true, 0, b"vid-init");
        push_segment(&mut body, 2, VIDEO, false, 1, b"vid-1");
        let (endpoint, seen) = serve(vec![
            Reply {
                status: 200,
                content_type: "application/vnd.yt-ump",
                body: body.clone(),
            },
            Reply {
                status: 200,
                content_type: "application/vnd.yt-ump",
                body,
            },
        ]);
        let mut transport = transport(&endpoint);

        let first = transport.next(0, true).unwrap();
        assert_eq!(first.segments.len(), 2);
        assert_eq!(first.segments[0].sequence, 0);
        assert_eq!(first.segments[0].data, b"vid-init");
        assert_eq!(first.segments[1].data, b"vid-1");
        assert!(first.redirect.is_none());

        transport.next(5_000, false).unwrap();

        let requests = seen.lock().unwrap();
        assert_eq!(requests.len(), 2);
        let head = requests[0].to_ascii_lowercase();
        assert!(
            head.starts_with("post /videoplayback?alr=yes&cpn=nonce&rn=1 http/1.1"),
            "{head}"
        );
        assert!(
            head.contains("content-type: application/x-protobuf"),
            "{head}"
        );
        assert!(head.contains("accept: application/vnd.yt-ump"), "{head}");
        assert!(head.contains("accept-encoding: identity"), "{head}");
        assert!(requests[1].contains("rn=2"));
    }

    #[test]
    fn http_failure_and_wrong_content_type_are_reported() {
        let (endpoint, _) = serve(vec![Reply {
            status: 403,
            content_type: "application/vnd.yt-ump",
            body: Vec::new(),
        }]);
        assert!(matches!(
            transport(&endpoint).next(0, true),
            Err(TransportError::Http(403))
        ));

        let (endpoint, _) = serve(vec![Reply {
            status: 200,
            content_type: "application/json",
            body: b"{}".to_vec(),
        }]);
        assert!(matches!(
            transport(&endpoint).next(0, true),
            Err(TransportError::ContentType(_))
        ));
    }
}

//! 把 extract / transport / demux 串成一次播放会话。
//!
//! 会话只负责「请求一批分段 → 按 itag 拆轨 → 音频解成 PCM」；视频字节交给宿主媒体后端，
//! 时钟同步由调用方用 `Player::presented_time()` 完成。

use pholix_playback::sabr::{Itag, SabrError, SabrSession, Segment};

use crate::demux;
use crate::extract::{ClientInfo, Extraction, Format};
use crate::transport::{Transport, TransportError};
use pholix_decode::Pcm;
use pholix_decode::container::decode_audio;

/// 一批分段解码后的结果。
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Batch {
    /// 视频轨的 fMP4 字节（init + media 顺序拼接）。
    pub video: Vec<u8>,
    /// 音频轨解出的 PCM；没有音频轨或解码失败时为 `None`（回退平台解码）。
    pub audio: Option<Pcm>,
}

/// 会话错误：格式选择、传输或音频解码。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SessionError {
    /// `player` 响应里没有可用的音频或视频格式。
    NoFormats,
    /// 缺 `ustreamerConfig`，无法构造 SABR 会话。
    MissingSabrData,
    /// SABR 会话构造失败（`ustreamerConfig` 非法）。
    Sabr(SabrError),
    /// 传输失败。
    Transport(TransportError),
}

impl std::fmt::Display for SessionError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::NoFormats => f.write_str("no playable YouTube format"),
            Self::MissingSabrData => f.write_str("missing SABR ustreamer config"),
            Self::Sabr(error) => write!(f, "SABR: {error}"),
            Self::Transport(error) => write!(f, "SABR transport: {error}"),
        }
    }
}

impl std::error::Error for SessionError {}

impl From<TransportError> for SessionError {
    fn from(error: TransportError) -> Self {
        Self::Transport(error)
    }
}

/// 一条 SABR 播放会话：固定音视频 itag，按播放位置批量取流。
pub struct Session {
    transport: Transport,
    audio: Format,
    video: Format,
}

impl Session {
    /// 从 `player` 解析结果开一条会话。
    ///
    /// `target_height` 用于挑视频档位；`width`/`height` 是首屏尺寸，随
    /// `initialized` 请求一起送给 SABR。
    ///
    /// # Errors
    /// 缺音/视频格式或 `ustreamerConfig`、端点非法、`ustreamerConfig` 解码失败。
    pub fn open(
        video_id: &str,
        endpoint: &str,
        nonce: &str,
        extraction: &Extraction,
        client: &ClientInfo,
        width: i32,
        height: i32,
    ) -> Result<Self, SessionError> {
        let (audio, video) = pick(extraction, height)?;
        let data = extraction
            .sabr_data(client)
            .ok_or(SessionError::MissingSabrData)?;
        let session = SabrSession::new(
            video_id,
            &data,
            &itag(&audio),
            &itag(&video),
            width,
            height,
            None,
        )
        .map_err(SessionError::Sabr)?;
        Ok(Self {
            transport: Transport::open(endpoint, nonce, session)?,
            audio,
            video,
        })
    }

    /// 当前选中的音频/视频格式。
    #[must_use]
    pub fn formats(&self) -> (&Format, &Format) {
        (&self.audio, &self.video)
    }

    /// 取下一批分段：视频按 itag 拼成 fMP4，音频解码为 PCM。
    ///
    /// 音频解码失败（容器/编解码器不支持）不视为会话失败——`Batch::audio` 为 `None`，
    /// 调用方回退平台解码并隐藏音效入口。
    ///
    /// # Errors
    /// 传输或 SABR 协议错误（验证、取消、分帧）。
    pub fn next(&mut self, position_ms: i64, initialized: bool) -> Result<Batch, SessionError> {
        let response = self.transport.next(position_ms, initialized)?;
        let segments: Vec<Segment> = response.segments;
        let tracks = demux::tracks(&segments);
        let video = tracks.get(&self.video.itag).cloned().unwrap_or_default();
        let audio = tracks
            .get(&self.audio.itag)
            .cloned()
            .and_then(|bytes| decode_audio(bytes, Some("audio/mp4")).ok());
        Ok(Batch { video, audio })
    }
}

fn pick(extraction: &Extraction, height: i32) -> Result<(Format, Format), SessionError> {
    let audio = extraction.select_audio().ok_or(SessionError::NoFormats)?;
    let video = extraction
        .select_video(height)
        .ok_or(SessionError::NoFormats)?;
    Ok((audio.clone(), video.clone()))
}

fn itag(format: &Format) -> Itag {
    Itag {
        id: format.itag,
        last_modified: format.last_modified,
        xtags: format.xtags.clone(),
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, reason = "测试断言用 unwrap 失败即失败")]

    use std::io::Write as _;
    use std::net::TcpListener;

    use super::*;
    use crate::extract::parse_player;
    use crate::testing::push_segment;

    fn player() -> &'static str {
        include_str!("../tests/fixtures/player.json")
    }

    fn audio_fixture() -> Vec<u8> {
        let path = concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../assets/media/silence.m4a"
        );
        std::fs::read(path).unwrap()
    }

    fn window_is_end(buffer: &[u8]) -> bool {
        buffer.windows(4).any(|window| window == b"\r\n\r\n")
    }

    /// 单次请求的 UMP mock 服务器；每个 body 依次应答一次连接。
    fn serve_ump(bodies: Vec<Vec<u8>>) -> String {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let address = listener.local_addr().unwrap();
        std::thread::spawn(move || {
            for body in bodies {
                let Ok((mut stream, _)) = listener.accept() else {
                    return;
                };
                let mut buffer = vec![0u8; 4096];
                let mut seen = 0;
                while !window_is_end(&buffer[..seen]) {
                    let Ok(count) = std::io::Read::read(&mut stream, &mut buffer[seen..]) else {
                        return;
                    };
                    if count == 0 || seen + count == buffer.len() {
                        break;
                    }
                    seen += count;
                }
                let head = format!(
                    "HTTP/1.1 200 OK\r\ncontent-type: application/vnd.yt-ump\r\ncontent-length: {}\r\nconnection: close\r\n\r\n",
                    body.len()
                );
                let _ = stream.write_all(head.as_bytes());
                let _ = stream.write_all(&body);
            }
        });
        format!("http://{address}/videoplayback")
    }

    fn sabr_for(extraction: &Extraction) -> Result<SabrSession, SessionError> {
        let (audio, video) = pick(extraction, 1080)?;
        let client = ClientInfo {
            id: 1,
            version: "19.09.37".to_owned(),
        };
        let data = extraction
            .sabr_data(&client)
            .ok_or(SessionError::MissingSabrData)?;
        SabrSession::new(
            "video-id",
            &data,
            &itag(&audio),
            &itag(&video),
            1920,
            1080,
            None,
        )
        .map_err(SessionError::Sabr)
    }

    fn for_test(
        endpoint: &str,
        extraction: &Extraction,
        height: i32,
    ) -> Result<Session, SessionError> {
        let (audio, video) = pick(extraction, height)?;
        let session = sabr_for(extraction)?;
        let client = pholix_net::http::HttpClient::new(&pholix_net::http::ClientConfig {
            cookie_store: false,
            ..pholix_net::http::ClientConfig::default()
        })
        .unwrap();
        Ok(Session {
            transport: Transport::for_test(endpoint, "NONCE", session, client),
            audio,
            video,
        })
    }

    #[test]
    fn plays_audio_and_video_bytes_from_a_mock_sabr_endpoint() {
        let audio = audio_fixture();
        let mut body = Vec::new();
        push_segment(&mut body, 1, 251, true, 0, &audio);
        push_segment(&mut body, 2, 137, true, 0, b"vid-init");
        let endpoint = serve_ump(vec![body]);

        let extraction = parse_player(player()).unwrap();
        let mut session = for_test(&endpoint, &extraction, 1080).unwrap();

        let batch = session.next(0, true).unwrap();
        assert_eq!(batch.video, b"vid-init");
        let decoded = batch.audio.expect("音频应解码成功");
        assert_eq!(decoded.sample_rate, 22_050);
        assert_eq!(decoded.channels, 1);
        assert!(decoded.samples.len() >= 23_074);
    }

    #[test]
    fn open_rejects_extractions_without_audio_or_video() {
        let empty = Extraction::default();
        let client = ClientInfo {
            id: 1,
            version: "1".to_owned(),
        };
        assert!(matches!(
            Session::open(
                "id",
                "https://rr1.googlevideo.com/x",
                "n",
                &empty,
                &client,
                640,
                360
            ),
            Err(SessionError::NoFormats)
        ));
    }
}

//! SABR 音频轨解码（symphonia AAC-in-MP4），产出 `pholix-audio` 可消费的交错 PCM。

use std::io::{Cursor, ErrorKind};

use symphonia::core::audio::{SampleBuffer, SignalSpec};
use symphonia::core::codecs::DecoderOptions;
use symphonia::core::errors::Error as SymphoniaError;
use symphonia::core::formats::FormatOptions;
use symphonia::core::io::MediaSourceStream;
use symphonia::core::meta::MetadataOptions;
use symphonia::core::probe::Hint;

/// 解码后的交错 PCM。
#[derive(Debug, Clone, PartialEq)]
pub struct DecodedAudio {
    /// 交错 `f32`，范围 [-1.0, 1.0]。
    pub samples: Vec<f32>,
    pub sample_rate: u32,
    pub channels: u16,
}

/// 音频解码错误。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AudioError {
    /// symphonia 认不出容器或没有可用的 AAC 解码器。
    Unsupported,
    /// 容器里没有音轨（例如纯视频 fMP4 分段）。
    NoAudioTrack,
    /// 码流损坏或没有任何可解码帧。
    Decode,
}

impl std::fmt::Display for AudioError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Self::Unsupported => "unsupported audio container",
            Self::NoAudioTrack => "no audio track",
            Self::Decode => "corrupt audio stream",
        })
    }
}

impl std::error::Error for AudioError {}

/// 把一条自解码音频轨（init 段 + media 段的 fMP4 字节）解成交错 `f32` PCM。
///
/// SABR 的单轨输出里只有一个音轨，`itag` 不参与解码，因此不需要传入。声道数取首帧
/// `SignalSpec`：YouTube 的 `esds` 常常不声明 `channel configuration`，只能由解码器给出。
///
/// # Errors
/// 容器/编解码器不支持、没有音轨或码流损坏。
pub fn decode_audio(data: Vec<u8>) -> Result<DecodedAudio, AudioError> {
    let stream = MediaSourceStream::new(Box::new(Cursor::new(data)), Default::default());
    // SABR 音频轨是裸 AAC-in-fMP4，按 MIME 提示让 isomp4 读取器优先匹配。
    let mut hint = Hint::default();
    hint.mime_type("audio/mp4");
    let probed = symphonia::default::get_probe()
        .format(
            &hint,
            stream,
            &FormatOptions::default(),
            &MetadataOptions::default(),
        )
        .map_err(|_| AudioError::Unsupported)?;
    let mut format = probed.format;
    // 视频轨的 `sample_rate` 为空，按此挑音轨；纯视频流因此报 `NoAudioTrack`。
    let (track_id, params) = {
        let track = format
            .tracks()
            .iter()
            .find(|track| track.codec_params.sample_rate.is_some())
            .ok_or(AudioError::NoAudioTrack)?;
        (track.id, track.codec_params.clone())
    };
    let mut decoder = symphonia::default::get_codecs()
        .make(&params, &DecoderOptions::default())
        .map_err(|_| AudioError::Unsupported)?;

    let mut samples = Vec::new();
    let mut signal: Option<SignalSpec> = None;
    let mut scratch: Option<(SignalSpec, SampleBuffer<f32>)> = None;
    loop {
        let packet = match format.next_packet() {
            Ok(packet) => packet,
            Err(SymphoniaError::IoError(error)) if error.kind() == ErrorKind::UnexpectedEof => {
                break;
            }
            Err(SymphoniaError::ResetRequired) => break,
            Err(_) => return Err(AudioError::Decode),
        };
        if packet.track_id() != track_id {
            continue;
        }
        let decoded = match decoder.decode(&packet) {
            Ok(decoded) => decoded,
            Err(SymphoniaError::DecodeError(_)) => continue,
            Err(_) => return Err(AudioError::Decode),
        };
        let spec = *decoded.spec();
        let frames = decoded.capacity();
        let buffer = match &mut scratch {
            Some((cached, buffer)) if *cached == spec && buffer.capacity() >= frames => buffer,
            slot => {
                let buffer = SampleBuffer::<f32>::new(frames.max(1) as u64, spec);
                &mut slot.insert((spec, buffer)).1
            }
        };
        buffer.copy_interleaved_ref(decoded);
        samples.extend_from_slice(buffer.samples());
        signal.get_or_insert(spec);
    }
    let Some(spec) = signal else {
        return Err(AudioError::Decode);
    };
    Ok(DecodedAudio {
        samples,
        sample_rate: params.sample_rate.unwrap_or(spec.rate),
        channels: spec.channels.count() as u16,
    })
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, reason = "测试断言用 unwrap 失败即失败")]

    use super::*;

    fn fixture() -> Vec<u8> {
        let path = concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../assets/media/silence.m4a"
        );
        std::fs::read(path).unwrap()
    }

    #[test]
    fn decodes_aac_in_mp4_to_interleaved_f32() {
        let audio = decode_audio(fixture()).unwrap();
        assert_eq!(audio.sample_rate, 22_050);
        assert_eq!(audio.channels, 1);
        assert!(
            audio.samples.len() >= 23_074,
            "AAC 末帧补齐只增不减：{}",
            audio.samples.len()
        );
        assert_eq!(audio.samples.len() % usize::from(audio.channels), 0);
        assert!(
            audio.samples.iter().all(|sample| sample.abs() < 1e-3),
            "静音轨应接近 0"
        );
    }

    #[test]
    fn non_media_bytes_are_rejected() {
        assert!(matches!(
            decode_audio(b"not a media file".to_vec()),
            Err(AudioError::Unsupported)
        ));
    }

    #[test]
    fn video_only_stream_has_no_audio_track() {
        let path = concat!(env!("CARGO_MANIFEST_DIR"), "/../../assets/media/rgbw.mp4");
        let data = std::fs::read(path).unwrap();
        assert!(matches!(decode_audio(data), Err(AudioError::NoAudioTrack)));
    }
}

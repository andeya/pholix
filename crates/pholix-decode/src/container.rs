//! 容器/码流解码：symphonia 探格式、挑音轨、逐包解码并交错输出。

use std::io::{Cursor, ErrorKind};

use symphonia::core::audio::{SampleBuffer, SignalSpec};
use symphonia::core::codecs::DecoderOptions;
use symphonia::core::errors::Error as SymphoniaError;
use symphonia::core::formats::FormatOptions;
use symphonia::core::io::MediaSourceStream;
use symphonia::core::meta::MetadataOptions;
use symphonia::core::probe::Hint;

use crate::{DecodeError, Pcm};

/// 把一段完整音频码流解成交错 `f32` PCM。
///
/// 取值的所有权而不是借用：symphonia 的 `MediaSourceStream` 要求 `'static` 媒体源，
/// 借用切片会强制调用方先复制一份。
///
/// `mime_hint` 只用于让 symphonia 优先匹配读取器（例如 HLS 的 fMP4 分段传
/// `Some("audio/mp4")`）；`None` 时按字节探测。音轨按「有采样率」挑选，因此纯视频
/// 容器报 [`DecodeError::NoAudioTrack`] 而不是解出静音。
///
/// # Errors
/// 容器/编解码器不支持、没有音轨或码流损坏。
pub fn decode_audio(
    data: impl AsRef<[u8]> + Send + Sync + 'static,
    mime_hint: Option<&str>,
) -> Result<Pcm, DecodeError> {
    let stream = MediaSourceStream::new(Box::new(Cursor::new(data)), Default::default());
    let mut hint = Hint::default();
    if let Some(mime) = mime_hint {
        hint.mime_type(mime);
    }
    let probed = symphonia::default::get_probe()
        .format(
            &hint,
            stream,
            &FormatOptions::default(),
            &MetadataOptions::default(),
        )
        .map_err(|_| DecodeError::Unsupported)?;
    let mut format = probed.format;
    // 视频轨的 `sample_rate` 为空，按此挑音轨。
    let (track_id, params) = {
        let track = format
            .tracks()
            .iter()
            .find(|track| track.codec_params.sample_rate.is_some())
            .ok_or(DecodeError::NoAudioTrack)?;
        (track.id, track.codec_params.clone())
    };
    let mut decoder = symphonia::default::get_codecs()
        .make(&params, &DecoderOptions::default())
        .map_err(|_| DecodeError::Unsupported)?;

    let mut samples = Vec::with_capacity(
        params
            .n_frames
            .and_then(|frames| usize::try_from(frames).ok())
            .unwrap_or(0),
    );
    let mut signal: Option<SignalSpec> = None;
    let mut scratch: Option<(SignalSpec, SampleBuffer<f32>)> = None;
    loop {
        let packet = match format.next_packet() {
            Ok(packet) => packet,
            Err(SymphoniaError::IoError(error)) if error.kind() == ErrorKind::UnexpectedEof => {
                break;
            }
            Err(SymphoniaError::ResetRequired) => break,
            Err(_) => return Err(DecodeError::Decode),
        };
        if packet.track_id() != track_id {
            continue;
        }
        let decoded = match decoder.decode(&packet) {
            Ok(decoded) => decoded,
            // 单包损坏不终止：转写链路上宁可少一帧，也不要整条流失败。
            Err(SymphoniaError::DecodeError(_)) => continue,
            Err(_) => return Err(DecodeError::Decode),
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
        return Err(DecodeError::Decode);
    };
    Ok(Pcm {
        samples,
        sample_rate: params.sample_rate.unwrap_or(spec.rate),
        channels: u16::try_from(spec.channels.count()).unwrap_or(1),
    })
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, reason = "测试断言用 unwrap 失败即失败")]

    use super::*;

    fn asset(name: &str) -> Vec<u8> {
        let path = format!("{}/../../assets/media/{name}", env!("CARGO_MANIFEST_DIR"));
        std::fs::read(path).unwrap()
    }

    #[test]
    fn decodes_aac_in_mp4_to_interleaved_f32() {
        let pcm = decode_audio(asset("silence.m4a"), Some("audio/mp4")).unwrap();
        assert_eq!(pcm.sample_rate, 22_050);
        assert_eq!(pcm.channels, 1);
        assert!(!pcm.samples.is_empty(), "必须解出样本");
        assert!(pcm.frames() > 0);
        assert!(pcm.duration_ms() > 0);
        // 静音码流的样本应在 0 附近，解码器不该产出满量程噪声。
        let peak = pcm
            .samples
            .iter()
            .fold(0.0_f32, |peak, sample| peak.max(sample.abs()));
        assert!(peak <= 0.05, "静音峰值 {peak} 越界");
    }

    #[test]
    fn video_only_container_reports_no_audio_track() {
        let error = decode_audio(asset("rgbw.mp4"), Some("video/mp4")).unwrap_err();
        assert_eq!(error, DecodeError::NoAudioTrack);
    }

    #[test]
    fn non_media_bytes_are_unsupported() {
        let error = decode_audio(b"<html>not media</html>".to_vec(), None).unwrap_err();
        assert_eq!(error, DecodeError::Unsupported);
    }
}

#[cfg(test)]
pub(crate) fn adts_fixture_for_tests() -> Vec<u8> {
    adts_tests::adts_stream()
}

#[cfg(test)]
mod adts_tests {
    #![allow(clippy::unwrap_used, reason = "测试断言用 unwrap 失败即失败")]

    use super::*;
    use symphonia::core::formats::FormatOptions;
    use symphonia::core::meta::MetadataOptions;
    use symphonia::core::probe::Hint;

    /// 把 M4A 里的 AAC 帧重新包成 ADTS：symphonia 的 AAC 解码器在 `aac` 特性下已注册
    /// ADTS 读取器，因此 HLS 的 `.aac`（裸 ADTS）应当不经我们改造就能解码。
    pub(super) fn adts_stream() -> Vec<u8> {
        let path = format!(
            "{}/../../assets/media/silence.m4a",
            env!("CARGO_MANIFEST_DIR")
        );
        let data = std::fs::read(path).unwrap();
        let stream = symphonia::core::io::MediaSourceStream::new(
            Box::new(std::io::Cursor::new(data)),
            Default::default(),
        );
        let mut hint = Hint::default();
        hint.mime_type("audio/mp4");
        let probed = symphonia::default::get_probe()
            .format(
                &hint,
                stream,
                &FormatOptions::default(),
                &MetadataOptions::default(),
            )
            .unwrap();
        let mut format = probed.format;
        let track = format
            .tracks()
            .iter()
            .find(|track| track.codec_params.sample_rate.is_some())
            .unwrap();
        let sample_rate = track.codec_params.sample_rate.unwrap();
        // M4A 的 `esds` 不声明声道配置（与 SABR 同情形），测试素材是单声道静音。
        let channels = 1_u8;
        let mut out = Vec::new();
        while let Ok(packet) = format.next_packet() {
            let payload = packet.data;
            let header_len = 7;
            let frame_len = header_len + payload.len();
            let rate_index = rate_index(sample_rate);
            let mut header = Vec::with_capacity(header_len);
            header.extend_from_slice(&[0xFF, 0xF1]);
            // 2 位 profile：01 = AAC LC（ADTS 该字段是 profile 减一）。
            header.push((0b01 << 6) | (rate_index << 2) | ((channels >> 2) & 1));
            header.push(((channels & 3) << 6) | (((frame_len >> 11) & 3) as u8));
            header.extend_from_slice(&[
                (((frame_len >> 3) & 0xFF) as u8),
                ((((frame_len & 7) << 5) | 0x1F) as u8),
                // buffer_fullness 低 6 位取满 + raw_data_blocks = 0（VBR 的通行写法）。
                0xFC,
            ]);
            out.extend_from_slice(&header);
            out.extend_from_slice(&payload);
        }
        out
    }

    fn rate_index(rate: u32) -> u8 {
        match rate {
            96_000 => 0,
            88_200 => 1,
            64_000 => 2,
            48_000 => 3,
            44_100 => 4,
            32_000 => 5,
            24_000 => 6,
            22_050 => 7,
            16_000 => 8,
            12_000 => 9,
            11_025 => 10,
            8_000 => 11,
            other => panic!("unexpected rate {other}"),
        }
    }

    #[test]
    fn real_mpeg2_adts_fixture_decodes_through_decode_media() {
        let path = format!(
            "{}/../../assets/media/silence.aac",
            env!("CARGO_MANIFEST_DIR")
        );
        let bytes = std::fs::read(path).unwrap();
        let pcm = decode_media(bytes, None).unwrap();
        assert_eq!(pcm.sample_rate, 22_050);
        assert!(!pcm.samples.is_empty(), "MPEG-2 ADTS 规范后应能解出样本");
    }

    #[test]
    fn raw_adts_stream_is_decodable_through_the_default_probe() {
        let pcm = decode_audio(adts_stream(), Some("audio/aac")).unwrap();
        assert_eq!(pcm.sample_rate, 22_050);
        assert_eq!(pcm.channels, 1);
        assert!(!pcm.samples.is_empty(), "裸 ADTS 应解出样本");
    }
}

/// 解一段媒体字节：MPEG-TS 先解复用再解码，其它容器直接交给 symphonia。
///
/// HLS 的 `.ts` 分段与直连 `mp4/m4a` 都走这一个入口；`mime_hint` 只对非 TS 生效。
///
/// # Errors
/// 容器/编码不支持、没有音轨、TS 里没有音频 ES 或码流损坏。
pub fn decode_media(bytes: Vec<u8>, mime_hint: Option<&str>) -> Result<Pcm, DecodeError> {
    if crate::ts::looks_like_transport_stream(&bytes) {
        let demuxed = crate::ts::demux(&bytes)?;
        let mime = demuxed.mime();
        return decode_elementary(demuxed.elementary, mime);
    }
    if crate::adts::looks_like_adts(&bytes) {
        return decode_elementary(bytes, Some("audio/aac"));
    }
    decode_audio(bytes, mime_hint)
}

/// 裸码流（ADTS / MP3）解码：MPEG-2 ADTS 先规范成 MPEG-4，symphonia 才认。
fn decode_elementary(mut bytes: Vec<u8>, mime: Option<&str>) -> Result<Pcm, DecodeError> {
    if crate::adts::looks_like_adts(&bytes) {
        let _rewritten = crate::adts::normalize(&mut bytes);
    }
    decode_audio(bytes, mime)
}

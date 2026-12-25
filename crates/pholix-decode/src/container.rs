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

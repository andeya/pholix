//! 增量解码：边读边解，不把整段媒体读进内存。
//!
//! 与 [`crate::container::decode_audio`] 共用 symphonia 的读取器/解码器，但输入是任意
//! [`StreamSource`]（网络流、HTTP Range 源或内存游标），每次只产出一小段交错 `f32` PCM。
//! 支持 `FormatReader` 定位的容器可以在不重开流的情况下跳到目标时间附近。

use std::io::{self, Read, Seek, SeekFrom};

use symphonia::core::audio::{SampleBuffer, SignalSpec};
use symphonia::core::codecs::{Decoder, DecoderOptions};
use symphonia::core::errors::Error as SymphoniaError;
use symphonia::core::formats::{FormatOptions, FormatReader, SeekMode, SeekTo};
use symphonia::core::io::{MediaSource, MediaSourceStream};
use symphonia::core::meta::MetadataOptions;
use symphonia::core::probe::Hint;
use symphonia::core::units::{Time, TimeBase};

use crate::{DecodeError, Pcm};

/// 可随机定位的字节流源：网络层（HTTP Range）或内存游标实现它，解码器只依赖这三个能力。
pub trait StreamSource: Read + Send + Sync {
    /// 是否支持从任意字节偏移重新定位、以及让容器读取器随机读取。
    fn is_seekable(&self) -> bool {
        false
    }

    /// 总字节数（若已知）。
    fn byte_len(&self) -> Option<u64> {
        None
    }

    /// 定位到绝对字节偏移；只有 [`Self::is_seekable`] 为真时才会被调用。
    ///
    /// # Errors
    /// 底层重新取流失败或目标偏移不可达。
    fn seek_to(&mut self, _pos: u64) -> io::Result<()> {
        Err(io::Error::new(
            io::ErrorKind::Unsupported,
            "stream is not seekable",
        ))
    }
}

impl StreamSource for io::Cursor<Vec<u8>> {
    fn is_seekable(&self) -> bool {
        true
    }

    fn byte_len(&self) -> Option<u64> {
        u64::try_from(self.get_ref().len()).ok()
    }

    fn seek_to(&mut self, pos: u64) -> io::Result<()> {
        self.set_position(pos);
        Ok(())
    }
}

impl StreamSource for Box<dyn StreamSource> {
    fn is_seekable(&self) -> bool {
        (**self).is_seekable()
    }

    fn byte_len(&self) -> Option<u64> {
        (**self).byte_len()
    }

    fn seek_to(&mut self, pos: u64) -> io::Result<()> {
        (**self).seek_to(pos)
    }
}

/// 把任意只读 `Read` 包成不可定位的 [`StreamSource`]。
pub struct PlainSource<R>(R);

/// 把任意只读 `Read` 包成不可定位的 [`StreamSource`]。
pub fn plain_source<R: Read + Send + Sync + 'static>(reader: R) -> Box<dyn StreamSource> {
    Box::new(PlainSource(reader))
}

impl<R: Read> Read for PlainSource<R> {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        self.0.read(buf)
    }
}

impl<R: Read + Send + Sync> StreamSource for PlainSource<R> {}

struct SourceAdapter {
    source: Box<dyn StreamSource>,
    pos: u64,
}

impl Read for SourceAdapter {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        let read = self.source.read(buf)?;
        self.pos = self
            .pos
            .saturating_add(u64::try_from(read).unwrap_or(u64::MAX));
        Ok(read)
    }
}

impl Seek for SourceAdapter {
    fn seek(&mut self, from: SeekFrom) -> io::Result<u64> {
        let target = match from {
            SeekFrom::Start(pos) => pos,
            SeekFrom::Current(delta) => offset(self.pos, delta)?,
            SeekFrom::End(delta) => {
                let len = self.source.byte_len().ok_or_else(|| {
                    io::Error::new(io::ErrorKind::Unsupported, "stream length is unknown")
                })?;
                offset(len, delta)?
            }
        };
        self.source.seek_to(target)?;
        self.pos = target;
        Ok(target)
    }
}

fn offset(base: u64, delta: i64) -> io::Result<u64> {
    let target = i128::from(base) + i128::from(delta);
    u64::try_from(target).map_err(|_| {
        io::Error::new(
            io::ErrorKind::InvalidInput,
            "seek position is outside the stream",
        )
    })
}

impl MediaSource for SourceAdapter {
    fn is_seekable(&self) -> bool {
        self.source.is_seekable()
    }

    fn byte_len(&self) -> Option<u64> {
        self.source.byte_len()
    }
}

/// 增量音频解码器：逐包解码，按帧数上限切块返回交错 `f32` PCM。
pub struct StreamDecoder {
    format: Box<dyn FormatReader>,
    decoder: Box<dyn Decoder>,
    track_id: u32,
    time_base: Option<TimeBase>,
    seekable: bool,
    scratch: Option<(SignalSpec, SampleBuffer<f32>)>,
    eof: bool,
}

impl StreamDecoder {
    /// 探测容器并选第一条音频轨；`mime_hint` 只用于让 symphonia 优先匹配读取器。
    ///
    /// # Errors
    /// 容器/编解码器不支持、没有音轨或流头损坏。
    pub fn open(
        source: Box<dyn StreamSource>,
        mime_hint: Option<&str>,
    ) -> Result<Self, DecodeError> {
        let seekable = source.is_seekable();
        let adapter = SourceAdapter { source, pos: 0 };
        let stream = MediaSourceStream::new(Box::new(adapter), Default::default());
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
        let format = probed.format;
        let track = format
            .tracks()
            .iter()
            .find(|track| track.codec_params.sample_rate.is_some())
            .ok_or(DecodeError::NoAudioTrack)?;
        let track_id = track.id;
        let params = track.codec_params.clone();
        let time_base = params.time_base;
        let decoder = symphonia::default::get_codecs()
            .make(&params, &DecoderOptions::default())
            .map_err(|_| DecodeError::Unsupported)?;
        Ok(Self {
            format,
            decoder,
            track_id,
            time_base,
            seekable,
            scratch: None,
            eof: false,
        })
    }

    /// 底层字节源是否可随机定位。
    #[must_use]
    pub fn is_seekable(&self) -> bool {
        self.seekable
    }

    /// 跳到目标毫秒附近，返回容器实际落到的毫秒位置（可能略早于请求）。
    ///
    /// # Errors
    /// 容器不支持定位或目标超出范围。
    pub fn seek_ms(&mut self, ms: u64) -> Result<u64, DecodeError> {
        let time = Time::new(ms / 1000, (ms % 1000) as f64 / 1000.0);
        let seeked = self
            .format
            .seek(
                SeekMode::Accurate,
                SeekTo::Time {
                    time,
                    track_id: Some(self.track_id),
                },
            )
            .map_err(|_| DecodeError::Unsupported)?;
        self.decoder.reset();
        self.eof = false;
        Ok(self.actual_ms(seeked.actual_ts).unwrap_or(ms))
    }

    fn actual_ms(&self, ts: u64) -> Option<u64> {
        let base = self.time_base?;
        if base.numer == 0 || base.denom == 0 {
            return None;
        }
        let time = base.calc_time(ts);
        let ms = (time.seconds as f64 + time.frac) * 1000.0;
        (ms.is_finite() && ms >= 0.0).then(|| ms.round() as u64)
    }

    /// 解下一块 PCM；块最多约 `max_frames` 帧（按整包切分，可能多出一包）。
    /// 流尾返回 `Ok(None)`；之后继续调用仍返回 `None`。
    ///
    /// # Errors
    /// 首包之前就读到损坏数据，或解码/参数不支持。
    pub fn next_chunk(&mut self, max_frames: usize) -> Result<Option<Pcm>, DecodeError> {
        if self.eof {
            return Ok(None);
        }
        let max_frames = max_frames.max(1);
        let mut samples: Vec<f32> = Vec::new();
        let mut spec: Option<SignalSpec> = None;
        let mut decoded_any = false;
        loop {
            if let Some(current) = spec {
                let channels = current.channels.count().max(1);
                if samples.len() / channels >= max_frames {
                    break;
                }
            }
            let packet = match self.format.next_packet() {
                Ok(packet) => packet,
                Err(SymphoniaError::IoError(error))
                    if error.kind() == io::ErrorKind::UnexpectedEof =>
                {
                    self.eof = true;
                    break;
                }
                Err(SymphoniaError::ResetRequired) => {
                    self.eof = true;
                    break;
                }
                Err(_) if decoded_any => {
                    self.eof = true;
                    break;
                }
                Err(_) => return Err(DecodeError::Decode),
            };
            if packet.track_id() != self.track_id {
                continue;
            }
            let decoded = match self.decoder.decode(&packet) {
                Ok(decoded) => decoded,
                Err(SymphoniaError::DecodeError(_)) | Err(SymphoniaError::ResetRequired) => {
                    continue;
                }
                Err(_) if decoded_any => break,
                Err(_) => return Err(DecodeError::Decode),
            };
            let packet_spec = *decoded.spec();
            if spec.is_some_and(|current| current != packet_spec) && !samples.is_empty() {
                // 采样格式中途变化：已解出的先交付；这一包丢弃，下一块按新格式继续。
                break;
            }
            let frames = decoded.capacity();
            let buffer = match &mut self.scratch {
                Some((cached, buffer)) if *cached == packet_spec && buffer.capacity() >= frames => {
                    buffer
                }
                slot => {
                    let buffer = SampleBuffer::<f32>::new(frames.max(1) as u64, packet_spec);
                    &mut slot.insert((packet_spec, buffer)).1
                }
            };
            buffer.copy_interleaved_ref(decoded);
            samples.extend_from_slice(buffer.samples());
            spec = Some(packet_spec);
            decoded_any = true;
        }
        let Some(spec) = spec else {
            return Ok(None);
        };
        let channels =
            u16::try_from(spec.channels.count()).map_err(|_| DecodeError::Unsupported)?;
        Ok(Some(Pcm {
            samples,
            sample_rate: spec.rate,
            channels,
        }))
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, reason = "测试断言用 unwrap 失败即失败")]

    use super::*;
    use crate::container::decode_audio;
    use std::io::Cursor;

    fn asset(name: &str) -> Vec<u8> {
        let path = format!("{}/../../assets/media/{name}", env!("CARGO_MANIFEST_DIR"));
        std::fs::read(path).unwrap()
    }

    #[test]
    fn streams_mp4_in_chunks_matching_a_full_decode() {
        let data = asset("silence.m4a");
        let whole = decode_audio(data.clone(), Some("audio/mp4")).unwrap();
        let mut decoder =
            StreamDecoder::open(Box::new(Cursor::new(data)), Some("audio/mp4")).unwrap();
        assert!(decoder.is_seekable());
        let mut frames = 0usize;
        let mut chunks = 0usize;
        let mut rate = 0;
        let mut channels = 0;
        while let Some(pcm) = decoder.next_chunk(1024).unwrap() {
            assert!(!pcm.samples.is_empty());
            rate = pcm.sample_rate;
            channels = pcm.channels;
            frames += pcm.frames();
            chunks += 1;
        }
        assert!(chunks > 1, "应按块增量返回，而不是一次给完");
        assert_eq!(rate, 22_050);
        assert_eq!(channels, 1);
        assert_eq!(frames, whole.frames());
        assert!(
            decoder.next_chunk(1024).unwrap().is_none(),
            "流尾之后一直为空"
        );
    }

    #[test]
    fn seek_lands_at_or_before_the_requested_time() {
        let mut decoder = StreamDecoder::open(
            Box::new(Cursor::new(asset("silence.m4a"))),
            Some("audio/mp4"),
        )
        .unwrap();
        let actual = decoder.seek_ms(500).unwrap();
        assert!(actual <= 500, "精确跳转不应落在请求之后: {actual}");
        assert!(500 - actual <= 120, "应贴近请求位置: {actual}");
        let pcm = decoder.next_chunk(512).unwrap().unwrap();
        assert_eq!(pcm.sample_rate, 22_050);
        assert_eq!(pcm.channels, 1);
        assert!(!pcm.samples.is_empty());
    }

    #[test]
    fn plain_readers_are_not_seekable() {
        let source = plain_source(Cursor::new(asset("silence.m4a")));
        assert!(!source.is_seekable());
        assert_eq!(source.byte_len(), None);
    }
}

//! MPEG-TS 解复用：取出音频 ES（裸 ADTS AAC / MP3；其它编码报不支持）。
//!
//! 对应 TV（ExoPlayer）对 HLS `.ts` 分段的处理：读 PAT 找 PMT、从 PMT 挑音频 ES、
//! 按 PES 头切出码流交给解码器。这里只负责「拿到字节」；解码由
//! [`crate::container`]（ADTS 读取器已随 symphonia 的 `aac` 特性注册）。

use crate::DecodeError;

/// TS 包头固定长度；每个包 188 字节。
const PACKET: usize = 188;

/// 同步字节。
const SYNC: u8 = 0x47;

/// PAT 固定 PID。
const PAT_PID: u16 = 0x0000;

/// 解出的音频 ES。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Demuxed {
    /// PMT 里的 `stream_type`（`0x0F` ADTS AAC、`0x03`/`0x04` MP3 等）。
    pub stream_type: u8,
    /// 音频 ES 的 PID。
    pub pid: u16,
    /// 去掉了 TS/PES 头的音频码流。
    pub elementary: Vec<u8>,
}

impl Demuxed {
    /// 码流对应的 MIME，供 symphonia 读取器做提示；`None` 表示本解码器不支持该编码。
    #[must_use]
    pub fn mime(&self) -> Option<&'static str> {
        match self.stream_type {
            0x0F => Some("audio/aac"),
            0x03 | 0x04 => Some("audio/mpeg"),
            _ => None,
        }
    }
}

/// 字节是否像 MPEG-TS：同步字节在 188 字节栅格上连续出现三次。
///
/// 只用来分流（TS vs 普通容器），不校验里面的表。
#[must_use]
pub fn looks_like_transport_stream(bytes: &[u8]) -> bool {
    let Some(start) = bytes.iter().position(|byte| *byte == SYNC) else {
        return false;
    };
    let needed = start + PACKET * 2 + 1;
    needed <= bytes.len()
        && bytes.get(start + PACKET) == Some(&SYNC)
        && bytes.get(start + PACKET * 2) == Some(&SYNC)
}

/// 从 TS 字节里取出音频 ES。
///
/// HLS 的每个 `.ts` 分段都自带 PAT/PMT；按首次出现的表定位 PID，重复的表直接忽略。
///
/// # Errors
/// 没有同步字节、没有音频 ES，或音频编码本解码器不支持。
pub fn demux(ts: &[u8]) -> Result<Demuxed, DecodeError> {
    let start = ts
        .iter()
        .position(|byte| *byte == SYNC)
        .ok_or(DecodeError::Unsupported)?;
    let packets = (ts.len() - start) / PACKET;
    if packets == 0 {
        return Err(DecodeError::Unsupported);
    }
    let mut pmt_pid: Option<u16> = None;
    let mut audio: Option<(u8, u16)> = None;
    let mut elementary = Vec::new();
    for index in 0..packets {
        let packet = &ts[start + index * PACKET..start + (index + 1) * PACKET];
        let pid = u16::from_be_bytes([packet[1] & 0x1F, packet[2]]);
        let unit_start = packet[1] & 0x40 != 0;
        let mut offset = 4;
        if packet[3] & 0x20 != 0 {
            offset += 1 + usize::from(packet[4]);
        }
        if packet[3] & 0x10 == 0 || offset >= PACKET {
            continue;
        }
        let body = &packet[offset..];
        if pid == PAT_PID && unit_start && pmt_pid.is_none() {
            pmt_pid = parse_pat(body);
            continue;
        }
        if Some(pid) == pmt_pid && unit_start && audio.is_none() {
            audio = parse_pmt(body);
            continue;
        }
        let Some((_, audio_pid)) = audio else {
            continue;
        };
        if audio_pid != pid {
            continue;
        }
        if unit_start {
            if let Some(es) = parse_pes(body) {
                elementary.extend_from_slice(es);
            }
        } else {
            // 非起始包整段都是 ES 负载：PES 头只出现在起始包。
            elementary.extend_from_slice(body);
        }
    }
    let (stream_type, pid) = audio.ok_or(DecodeError::NoAudioTrack)?;
    let demuxed = Demuxed {
        stream_type,
        pid,
        elementary,
    };
    if demuxed.mime().is_none() {
        return Err(DecodeError::Unsupported);
    }
    Ok(demuxed)
}

/// 从 PAT 负载取第一个节目的 PMT PID。
fn parse_pat(body: &[u8]) -> Option<u16> {
    let (table_id, entries) = split_section(body)?;
    if table_id != 0 {
        return None;
    }
    // 段内容前 5 字节是 transport_stream_id(2)/version(1)/section_number(1)/last(1)。
    let mut cursor = 5;
    while cursor + 4 <= entries.len() {
        let program = u16::from_be_bytes([entries[cursor], entries[cursor + 1]]);
        let pid = u16::from_be_bytes([entries[cursor + 2] & 0x1F, entries[cursor + 3]]);
        if program != 0 {
            return Some(pid);
        }
        cursor += 4;
    }
    None
}

/// 从 PMT 负载挑一个音频 ES：`(stream_type, PID)`。
fn parse_pmt(body: &[u8]) -> Option<(u8, u16)> {
    let (table_id, entries) = split_section(body)?;
    if table_id != 2 {
        return None;
    }
    // 段内容前 7 字节：program_number(2)/version(1)/section_number(1)/last(1)/PCR_PID(2)，
    // 之后 2 字节是 program_info_length（12 位），随后是 ES 循环。
    let program_info = usize::from(u16::from_be_bytes([
        entries.get(7)? & 0x0F,
        *entries.get(8)?,
    ]));
    let mut cursor = 9 + program_info;
    while cursor + 5 <= entries.len() {
        let stream_type = entries[cursor];
        let pid = u16::from_be_bytes([entries[cursor + 1] & 0x1F, entries[cursor + 2]]);
        let info_len = usize::from(u16::from_be_bytes([
            entries[cursor + 3] & 0x0F,
            entries[cursor + 4],
        ]));
        if matches!(stream_type, 0x0F | 0x03 | 0x04) {
            return Some((stream_type, pid));
        }
        cursor += 5 + info_len;
    }
    None
}

/// 切出 PSI 段：跳过 `pointer_field`，返回 `(table_id, 去掉 CRC 的段内容)`。
fn split_section(body: &[u8]) -> Option<(u8, &[u8])> {
    let pointer = usize::from(*body.first()?);
    let section = body.get(1 + pointer..)?;
    let table_id = *section.first()?;
    // section_length 是 12 位：高字节低 4 位 + 次字节全 8 位。
    let length = usize::from(u16::from_be_bytes([
        *section.get(1)? & 0x0F,
        *section.get(2)?,
    ]));
    // section_length 从第 3 字节起计（含末尾 4 字节 CRC）。
    let content = section.get(3..3 + length)?;
    content
        .len()
        .checked_sub(4)
        .map(|end| (table_id, &content[..end]))
}

/// 去掉 PES 头，返回 ES 负载。
///
/// `PES_packet_length` 非 0 时以它为准：该长度覆盖头部之后的所有字节，尾部若有多余
/// 填充（TS 剩余空间）就不该算进码流。为 0 表示不定长（音频常用），取到包尾。
fn parse_pes(body: &[u8]) -> Option<&[u8]> {
    if body.len() < 9 || body[0] != 0 || body[1] != 0 || body[2] != 1 {
        return None;
    }
    let declared = usize::from(u16::from_be_bytes([body[4], body[5]]));
    let header_len = usize::from(body[8]);
    let payload = body.get(9 + header_len..)?;
    if declared == 0 {
        return Some(payload);
    }
    // 声明长度包含 3 字节的 `00 00 01` 前缀、长度字段之后的全部内容。
    let end = declared.saturating_sub(3 + header_len).min(payload.len());
    payload.get(..end)
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, reason = "测试断言用 unwrap 失败即失败")]

    use super::*;

    const PMT_PID: u16 = 0x0100;
    const AUDIO_PID: u16 = 0x0101;

    /// 把一个 PSI 段装进 188 字节的 TS 包（不足部分按 0xFF 填充）。
    fn psi_packet(pid: u16, section: &[u8]) -> Vec<u8> {
        let mut packet = vec![0u8; PACKET];
        packet[0] = SYNC;
        packet[1] = 0x40 | ((pid >> 8) & 0x1F) as u8;
        packet[2] = (pid & 0xFF) as u8;
        packet[3] = 0x10;
        packet[4] = 0x00; // pointer_field
        packet[5..5 + section.len()].copy_from_slice(section);
        for byte in &mut packet[5 + section.len()..] {
            *byte = 0xFF;
        }
        packet
    }

    /// PAT：第一个节目 → PMT_PID；CRC 用零字节（解析不校验）。
    fn pat_section() -> Vec<u8> {
        let mut section = vec![0x00, 0x00, 0x0D, 0x00, 0x01, 0xC1, 0x00, 0x00, 0x00, 0x01];
        section.extend_from_slice(&[0xE0 | ((PMT_PID >> 8) & 0x1F) as u8, (PMT_PID & 0xFF) as u8]);
        section.extend_from_slice(&[0, 0, 0, 0]);
        section
    }

    /// PMT：一个 ADTS AAC 音频 ES。
    fn pmt_section(stream_type: u8) -> Vec<u8> {
        let mut section = vec![
            0x02,
            0x00,
            0x12, // table_id、section_length=18
            0x00,
            0x01, // program_number
            0xC1,
            0x00,
            0x00, // version/current、section_number、last
            0x02,
            0x01, // PCR_PID
            0xF0,
            0x00,        // program_info_length
            stream_type, // stream_type
        ];
        section.extend_from_slice(&[
            0xE0 | ((AUDIO_PID >> 8) & 0x1F) as u8,
            (AUDIO_PID & 0xFF) as u8,
        ]);
        section.extend_from_slice(&[0xF0, 0x00]); // ES_info_length
        section.extend_from_slice(&[0, 0, 0, 0]); // CRC
        section
    }

    /// 把一包 ES 负载装成 PES 起始包，其余按 188 字节分片（续包只放负载）。
    fn pes_packets(payload: &[u8]) -> Vec<Vec<u8>> {
        let mut header = vec![0x00, 0x00, 0x01, 0xC0, 0x00, 0x00, 0x80, 0x00, 0x00];
        // PES_packet_length：6 字节头之后的总长（0 表示不定长，音频常用）。
        header[4] = 0;
        header[5] = 0;
        let total: Vec<u8> = header
            .iter()
            .copied()
            .chain(payload.iter().copied())
            .collect();
        let mut packets = Vec::new();
        let mut cursor = 0;
        let mut first = true;
        while cursor < total.len() {
            let mut packet = vec![0u8; PACKET];
            packet[0] = SYNC;
            packet[1] = (if first { 0x40 } else { 0x00 }) | ((AUDIO_PID >> 8) & 0x1F) as u8;
            packet[2] = (AUDIO_PID & 0xFF) as u8;
            let remaining = total.len() - cursor;
            if remaining >= PACKET - 4 {
                packet[3] = 0x10;
                packet[4..].copy_from_slice(&total[cursor..cursor + PACKET - 4]);
                cursor += PACKET - 4;
            } else {
                // 尾巴：用自适应字段填满，负载只放剩余字节。
                let fill = PACKET - 4 - remaining;
                packet[3] = 0x30;
                packet[4] = (fill - 1) as u8;
                for byte in &mut packet[5..5 + fill - 1] {
                    *byte = 0x00;
                }
                packet[5 + fill - 1..5 + fill - 1 + remaining].copy_from_slice(&total[cursor..]);
                cursor = total.len();
            }
            packets.push(packet);
            first = false;
        }
        packets
    }

    fn adts_stream() -> Vec<u8> {
        crate::container::adts_fixture_for_tests()
    }

    fn transport_stream(stream_type: u8) -> Vec<u8> {
        let mut bytes = Vec::new();
        bytes.extend(psi_packet(PAT_PID, &pat_section()));
        bytes.extend(psi_packet(PMT_PID, &pmt_section(stream_type)));
        for packet in pes_packets(&adts_stream()) {
            bytes.extend(packet);
        }
        bytes
    }

    #[test]
    fn demuxes_adts_audio_out_of_a_transport_stream() {
        let demuxed = demux(&transport_stream(0x0F)).unwrap();
        assert_eq!(demuxed.stream_type, 0x0F);
        assert_eq!(demuxed.pid, AUDIO_PID);
        assert_eq!(demuxed.mime(), Some("audio/aac"));
        assert_eq!(demuxed.elementary, adts_stream(), "PES 头要被剥掉");
    }

    #[test]
    fn demuxed_bytes_decode_back_to_pcm() {
        let demuxed = demux(&transport_stream(0x0F)).unwrap();
        let mime = demuxed.mime();
        let pcm = crate::container::decode_audio(demuxed.elementary, mime).unwrap();
        assert_eq!(
            pcm.sample_rate, 22_050,
            "TS 里取出的 ADTS 应能解出原始采样率"
        );
        assert!(!pcm.samples.is_empty());
    }

    #[test]
    fn mpeg2_adts_inside_a_transport_stream_decodes_after_normalization() {
        // 真实素材：Apple afconvert 写的 MPEG-2 ADTS 装进 TS，经 decode_media 应能解。
        let path = format!(
            "{}/../../assets/media/silence.aac",
            env!("CARGO_MANIFEST_DIR")
        );
        let adts = std::fs::read(path).unwrap();
        let mut bytes = Vec::new();
        bytes.extend(psi_packet(PAT_PID, &pat_section()));
        bytes.extend(psi_packet(PMT_PID, &pmt_section(0x0F)));
        for packet in pes_packets(&adts) {
            bytes.extend(packet);
        }
        let pcm = crate::container::decode_media(bytes, None).unwrap();
        assert_eq!(pcm.sample_rate, 22_050);
        assert!(!pcm.samples.is_empty());
    }

    #[test]
    fn mp3_audio_stream_is_selected_with_the_mp3_mime() {
        // 只验证 PMT 选路：MP3 解码器随 symphonia 的 `mp3` 特性注册，但没有编码器
        // 造不出可解码的素材，故此处不解码（矩阵里登记为「已启用、未验证解码」）。
        let mut bytes = Vec::new();
        bytes.extend(psi_packet(PAT_PID, &pat_section()));
        bytes.extend(psi_packet(PMT_PID, &pmt_section(0x03)));
        let demuxed = demux(&bytes).unwrap();
        assert_eq!(demuxed.stream_type, 0x03);
        assert_eq!(demuxed.mime(), Some("audio/mpeg"));
    }

    #[test]
    fn declared_pes_length_trims_trailing_stuffing() {
        // 声明长度只覆盖 3 字节 ES 负载，包尾的多余字节不该进码流。
        // PES_packet_length 覆盖长度字段之后的全部内容：flags(2)+header_len(1)+ES(3)=6。
        let header: Vec<u8> = vec![0x00, 0x00, 0x01, 0xC0, 0x00, 0x06, 0x80, 0x00, 0x00];
        let mut payload = header.to_vec();
        payload.extend_from_slice(&[0xAA, 0xBB, 0xCC, 0xFF, 0xFF]);
        let extracted = parse_pes(&payload).unwrap();
        assert_eq!(extracted, &[0xAA, 0xBB, 0xCC]);
    }

    #[test]
    fn without_an_audio_es_the_stream_is_rejected() {
        let pmt = pmt_section(0x02);
        let mut bytes = Vec::new();
        bytes.extend(psi_packet(PAT_PID, &pat_section()));
        bytes.extend(psi_packet(PMT_PID, &pmt));
        // stream_type 0x02 是 MPEG-2 视频：没有受支持的音频 ES。
        let error = demux(&bytes).unwrap_err();
        assert_eq!(error, DecodeError::NoAudioTrack);
        assert_eq!(
            demux(b"not a transport stream").unwrap_err(),
            DecodeError::Unsupported
        );
    }
}

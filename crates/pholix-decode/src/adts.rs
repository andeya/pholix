//! ADTS 规范：把 MPEG-2 ADTS（`sync=0xFFF9`）改写成 MPEG-4 ADTS（`0xFFF1`）。
//!
//! 为什么需要：HLS 的裸 ADTS（`.aac`）由不同编码器产出，Apple `afconvert` 等写的是
//! MPEG-2 ADTS（`ID=1`），而 symphonia 的 ADTS 读取器只认 MPEG-4（`0xFFF1`）——
//! ExoPlayer 两种都收。两者的 7 字节头只在 `ID` 位不同（profile 位数值一一对应：
//! Main/LC/SSR 的 2 位字段在两套标准里取值相同），码流本身一致，因此只翻 `ID` 位。

/// 判断一段字节是否是 ADTS：同步字 `0xFFF` + layer 位为 0。
#[must_use]
pub fn looks_like_adts(bytes: &[u8]) -> bool {
    let Some(header) = bytes.get(..2) else {
        return false;
    };
    header[0] == 0xFF && (header[1] & 0xF6) == 0xF0
}

/// 把 MPEG-2 ADTS 的 `ID` 位翻成 MPEG-4；返回改写的帧数。
///
/// 输入按 `frame_length` 逐帧走：头不合法时停在上一帧，已改写的部分保持有效。
#[must_use = "返回改写的帧数，调用方通常只是忽略它"]
pub fn normalize(bytes: &mut [u8]) -> usize {
    let mut frames = 0;
    let mut cursor = 0;
    while cursor + 7 <= bytes.len() {
        let header = &bytes[cursor..cursor + 7];
        if header[0] != 0xFF || (header[1] & 0xF6) != 0xF0 {
            break;
        }
        let mpeg2 = header[1] & 0x08 != 0;
        let frame_len = usize::from(header[3] & 0x03) << 11
            | usize::from(header[4]) << 3
            | usize::from(header[5] & 0xE0) >> 5;
        if frame_len < 7 || cursor + frame_len > bytes.len() {
            break;
        }
        if mpeg2 {
            // 只翻 ID 位，其余头字段与负载保持原样。
            bytes[cursor + 1] &= !0x08;
            frames += 1;
        }
        cursor += frame_len;
    }
    frames
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, reason = "测试断言用 unwrap 失败即失败")]

    use super::*;

    fn fixture() -> Vec<u8> {
        let path = format!(
            "{}/../../assets/media/silence.aac",
            env!("CARGO_MANIFEST_DIR")
        );
        std::fs::read(path).unwrap()
    }

    #[test]
    fn detects_and_normalizes_the_apple_mpeg2_stream() {
        let mut bytes = fixture();
        assert!(looks_like_adts(&bytes));
        assert_eq!(bytes[1] & 0x08, 0x08, "Apple 的 afconvert 写 MPEG-2 ADTS");
        let frames = normalize(&mut bytes);
        assert!(frames > 0, "应改写所有帧");
        assert_eq!(bytes[1] & 0x08, 0x00, "ID 位翻成 MPEG-4");
        // 改完后再跑一遍不该再改（幂等）。
        assert_eq!(normalize(&mut bytes), 0);
        assert!(!looks_like_adts(b"<html></html>"));
    }

    #[test]
    fn normalized_stream_decodes_to_pcm() {
        let mut bytes = fixture();
        let _ = normalize(&mut bytes);
        let pcm = crate::container::decode_audio(bytes, Some("audio/aac")).unwrap();
        assert_eq!(pcm.sample_rate, 22_050);
        assert_eq!(pcm.channels, 1);
        assert!(!pcm.samples.is_empty());
    }
}

//! fMP4 分段拼接（TV `SabrConnection.decode` 之后的宿主职责）。

use std::collections::BTreeMap;

use pholix_playback::sabr::Segment;

/// 按 `itag` 分组、保持到达顺序拼接每轨字节流。
///
/// SABR 的 init 段与媒体段同属一条轨道（`sequence == 0` 即 init），宿主顺序写同一份
/// fMP4 即可交给解码器；这里不重排、不去重、不校验盒结构——重连后的重复 init 由
/// 播放器按 `moov` 重新解析（与 TV `SabrConnection` 行为一致）。
#[must_use]
pub fn tracks(segments: &[Segment]) -> BTreeMap<i32, Vec<u8>> {
    let mut sizes: BTreeMap<i32, usize> = BTreeMap::new();
    for segment in segments {
        let size = sizes.entry(segment.itag).or_default();
        *size += segment.data.len();
    }
    let mut tracks: BTreeMap<i32, Vec<u8>> = sizes
        .into_iter()
        .map(|(itag, size)| (itag, Vec::with_capacity(size)))
        .collect();
    for segment in segments {
        if let Some(track) = tracks.get_mut(&segment.itag) {
            track.extend_from_slice(&segment.data);
        }
    }
    tracks
}

#[cfg(test)]
mod tests {
    use super::*;
    use pholix_playback::sabr::Segment;

    fn segment(itag: i32, sequence: i32, data: &[u8]) -> Segment {
        Segment {
            itag,
            sequence,
            compression: 0,
            data: data.to_vec(),
        }
    }

    #[test]
    fn groups_interleaved_segments_by_itag_in_arrival_order() {
        let segments = vec![
            segment(251, 0, b"aud-init"),
            segment(137, 0, b"vid-init"),
            segment(251, 1, b"aud-1"),
            segment(137, 1, b"vid-1"),
            segment(251, 2, b"aud-2"),
        ];
        let tracks = tracks(&segments);
        assert_eq!(tracks[&251], b"aud-initaud-1aud-2");
        assert_eq!(tracks[&137], b"vid-initvid-1");
    }

    #[test]
    fn empty_input_yields_no_tracks() {
        assert!(tracks(&[]).is_empty());
    }

    #[test]
    fn single_track_is_byte_identical() {
        let segments = vec![segment(140, 1, b"only")];
        assert_eq!(tracks(&segments)[&140], b"only");
    }
}

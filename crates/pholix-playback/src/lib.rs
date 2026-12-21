//! 播放内核的纯逻辑：片头/广告/片尾跳过区间。
//!
//! 对应 TV `playback/vod/VodSkipPolicy` 与 `bean/SkipSegment` 的校验部分；
//! 媒体引擎与界面状态留在 `pholix-app`。

pub mod skip;

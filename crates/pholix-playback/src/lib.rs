//! 播放内核的纯逻辑：跳过区间、线路/源回退与验证重试。
//!
//! 对应 TV `playback/vod/{VodSkipPolicy,VodFallbackPolicy,VerificationRetryPolicy}`；
//! 媒体引擎与界面状态留在 `pholix-app`。

pub mod fallback;
pub mod skip;

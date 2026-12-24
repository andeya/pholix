//! YouTube 宿主侧：SABR 传输与 fMP4 分段拼接。
//!
//! 协议状态机与 UMP 分帧在 `pholix-playback::sabr`；这里只做网络与容器拼接，
//! 播放器解复用、DASH 清单解析仍归宿主。

pub mod audio;
pub mod demux;
pub mod extract;
#[cfg(test)]
mod testing;

#[cfg(not(target_arch = "wasm32"))]
pub mod request;

#[cfg(not(target_arch = "wasm32"))]
pub mod session;

#[cfg(not(target_arch = "wasm32"))]
pub mod transport;

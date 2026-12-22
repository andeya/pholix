//! 播放状态回报（TV `PlaybackReporter`）。
//!
//! 插件在 `playerContent` 里下发 `playbackReport` 时，播放器按状态变化与 10 秒心跳
//! 调用插件 `action`，载荷为 `{"type":"playbackReport", ...}`；401/403 永久停止。

use std::time::{SystemTime, UNIX_EPOCH};

use serde_json::{Value, json};

/// 上报状态。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum State {
    Playing,
    Paused,
    Buffering,
}

impl State {
    const fn as_str(self) -> &'static str {
        match self {
            Self::Playing => "playing",
            Self::Paused => "paused",
            Self::Buffering => "buffering",
        }
    }
}

/// 一次播放器采样。
#[derive(Debug, Clone, Copy)]
pub struct Sample {
    /// 当前位置（秒）。
    pub position: f64,
    /// 总时长（秒）；直播为 `None`。
    pub duration: Option<f64>,
    /// 是否正在播放。
    pub playing: bool,
    /// 是否缓冲中。
    pub buffering: bool,
    /// 是否已结束。
    pub ended: bool,
}

/// 待发送的事件快照。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Action {
    pub event: &'static str,
    pub state: State,
    pub position_ms: u64,
    pub duration_ms: u64,
    pub can_seek: bool,
}

/// 一次播放会话。
#[derive(Debug)]
pub struct Reporter {
    item: Value,
    session_id: String,
    state: Option<State>,
    position_ms: u64,
    duration_ms: u64,
    can_seek: bool,
    last_position_ms: u64,
    last_sent: f64,
    last_sample: f64,
    denied: bool,
}

impl Reporter {
    /// 新建会话；`item` 原样回传在载荷的 `item` 字段。
    #[must_use]
    pub fn new(item: Value, now: f64) -> Self {
        Self {
            item,
            session_id: session_id(),
            state: None,
            position_ms: 0,
            duration_ms: 0,
            can_seek: false,
            last_position_ms: 0,
            last_sent: now,
            last_sample: now,
            denied: false,
        }
    }

    /// 插件返回 401/403 后停止上报。
    pub fn deny(&mut self) {
        self.denied = true;
    }

    /// 结束会话并返回 `stop`；没有活动会话时返回 `None`。
    pub fn finish(&mut self, sample: &Sample) -> Option<Action> {
        let state = self.state.take()?;
        self.read(sample);
        Some(self.action("stop", state))
    }

    /// 采样并返回需要发送的事件；`now` 为单调秒数。
    pub fn update(&mut self, now: f64, sample: &Sample) -> Vec<Action> {
        if self.denied {
            return Vec::new();
        }
        self.read(sample);
        if sample.ended {
            return self.finish(sample).into_iter().collect();
        }
        let Some(next) = self.state_of(sample) else {
            return Vec::new();
        };
        let Some(previous) = self.state else {
            if !sample.playing {
                return Vec::new();
            }
            self.state = Some(next);
            self.last_position_ms = self.position_ms;
            self.last_sent = now;
            self.last_sample = now;
            return vec![self.action("start", next)];
        };
        let mut actions = Vec::new();
        if previous != next {
            self.state = Some(next);
            let event = match (previous, next) {
                (State::Playing, State::Paused) => "pause",
                (State::Paused, State::Playing) => "resume",
                _ => "state",
            };
            actions.push(self.action(event, next));
            self.last_sent = now;
        } else if self.seeked(now) {
            actions.push(self.action("seek", next));
            self.last_sent = now;
        } else if now - self.last_sent >= 10.0 {
            actions.push(self.action("progress", next));
            self.last_sent = now;
        }
        self.last_position_ms = self.position_ms;
        self.last_sample = now;
        actions
    }

    /// 构造插件 `action` 的 JSON 字符串。
    #[must_use]
    pub fn payload(&self, action: &Action) -> String {
        json!({
            "type": "playbackReport",
            "item": self.item,
            "sessionId": self.session_id,
            "event": action.event,
            "state": action.state.as_str(),
            "positionMs": action.position_ms,
            "durationMs": action.duration_ms,
            "canSeek": action.can_seek,
        })
        .to_string()
    }

    fn state_of(&self, sample: &Sample) -> Option<State> {
        if sample.playing {
            Some(if sample.buffering {
                State::Buffering
            } else {
                State::Playing
            })
        } else if self.state.is_some() {
            Some(State::Paused)
        } else {
            None
        }
    }

    fn read(&mut self, sample: &Sample) {
        self.position_ms = seconds_to_ms(sample.position);
        if let Some(duration) = sample.duration.filter(|duration| *duration > 0.0) {
            self.duration_ms = seconds_to_ms(duration);
        }
        self.can_seek = sample.duration.is_some();
    }

    /// 位置跳变超过「1.5 秒 + 3 倍采样间隔」视为 seek；正常播放与变速不会误判。
    fn seeked(&self, now: f64) -> bool {
        let elapsed = (now - self.last_sample).max(0.0);
        let allowed_ms = (elapsed.mul_add(3.0, 1.5) * 1000.0) as u64;
        self.position_ms.abs_diff(self.last_position_ms) > allowed_ms
    }

    fn action(&self, event: &'static str, state: State) -> Action {
        Action {
            event,
            state,
            position_ms: self.position_ms,
            duration_ms: self.duration_ms,
            can_seek: self.can_seek,
        }
    }
}

fn seconds_to_ms(seconds: f64) -> u64 {
    (seconds.max(0.0) * 1000.0).round() as u64
}

/// 无 `uuid` 依赖的会话 id；格式与 UUID v4 相同，仅需进程内唯一。
fn session_id() -> String {
    use std::sync::atomic::{AtomicU64, Ordering};
    static COUNTER: AtomicU64 = AtomicU64::new(0);
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |duration| duration.as_nanos() as u64);
    let sequence = COUNTER.fetch_add(1, Ordering::Relaxed);
    let a = (nanos >> 32) as u32;
    let b = (nanos as u32) ^ sequence as u32;
    let c = (sequence as u32).wrapping_mul(0x9E37_79B9);
    let tail = (u64::from(c) << 16) | u64::from((b >> 16) & 0xffff);
    format!(
        "{a:08x}-{:04x}-4{:03x}-a{:03x}-{tail:012x}",
        b as u16,
        (b >> 16) & 0x0fff,
        c & 0x0fff
    )
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, reason = "测试断言用 unwrap 失败即失败")]

    use super::*;

    fn sample(position: f64, playing: bool) -> Sample {
        Sample {
            position,
            duration: Some(120.0),
            playing,
            buffering: false,
            ended: false,
        }
    }

    #[test]
    fn starts_only_while_playing_and_reports_progress_every_ten_seconds() {
        let mut reporter = Reporter::new(json!({"id": "x"}), 0.0);
        assert!(reporter.update(0.0, &sample(0.0, false)).is_empty());
        let start = reporter.update(0.0, &sample(0.0, true));
        assert_eq!(start[0].event, "start");
        assert_eq!(start[0].state, State::Playing);
        assert!(reporter.update(5.0, &sample(5.0, true)).is_empty());
        let progress = reporter.update(10.0, &sample(10.0, true));
        assert_eq!(progress[0].event, "progress");
        assert_eq!(progress[0].position_ms, 10_000);
        assert_eq!(progress[0].duration_ms, 120_000);
        assert!(progress[0].can_seek);
    }

    #[test]
    fn reports_pause_resume_and_seek_without_progress_duplicates() {
        let mut reporter = Reporter::new(json!(null), 0.0);
        reporter.update(0.0, &sample(0.0, true));
        let pause = reporter.update(1.0, &sample(1.0, false));
        assert_eq!(pause[0].event, "pause");
        assert_eq!(pause[0].state, State::Paused);
        let resume = reporter.update(2.0, &sample(2.0, true));
        assert_eq!(resume[0].event, "resume");
        let seek = reporter.update(3.0, &sample(30.0, true));
        assert_eq!(seek[0].event, "seek");
        assert_eq!(seek[0].position_ms, 30_000);
        assert!(reporter.update(4.0, &sample(31.0, true)).is_empty());
    }

    #[test]
    fn finish_emits_stop_once_and_denied_stops_reporting() {
        let mut reporter = Reporter::new(json!({}), 0.0);
        reporter.update(0.0, &sample(0.0, true));
        let stop = reporter.finish(&sample(5.0, true)).unwrap();
        assert_eq!(stop.event, "stop");
        assert_eq!(stop.position_ms, 5_000);
        assert!(reporter.finish(&sample(5.0, true)).is_none());
        let mut denied = Reporter::new(json!({}), 0.0);
        denied.deny();
        assert!(denied.update(0.0, &sample(0.0, true)).is_empty());
    }

    #[test]
    fn payload_has_the_catvod_contract_and_a_uuid_shaped_session() {
        let reporter = Reporter::new(json!({"key": "value"}), 0.0);
        let action = Action {
            event: "start",
            state: State::Playing,
            position_ms: 0,
            duration_ms: 120_000,
            can_seek: true,
        };
        let payload: Value = serde_json::from_str(&reporter.payload(&action)).unwrap();
        assert_eq!(payload["type"], "playbackReport");
        assert_eq!(payload["item"]["key"], "value");
        assert_eq!(payload["event"], "start");
        assert_eq!(payload["state"], "playing");
        assert_eq!(payload["canSeek"], true);
        let session = payload["sessionId"].as_str().unwrap();
        assert_eq!(session.len(), 36);
        assert_eq!(session.as_bytes()[14], b'4');
        assert_eq!(session.as_bytes()[19], b'a');
    }
}

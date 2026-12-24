//! PCM 分窗：把连续的 16 kHz 单声道样本切成「语音段」与「静音间隙」。
//!
//! 切点常量取自 TV `player/subtitle/SpeechAudioWindows.java`：
//! 语音起点概率 `0.5`、静音终点概率 `0.35`、连续 `13` 帧静音判结束。
//! 与 TV 的差异：不做重叠窗口与时间对齐（那部分依赖模型给出的逐帧概率分布，
//! 能量 VAD 下没有意义），窗口边界落在帧粒度的静音起点上。

use crate::vad::{FRAME_SAMPLES, SAMPLE_RATE, Scorer};

/// 判定「进入语音」的概率阈值。
pub const SPEECH_START: f32 = 0.5;

/// 判定「离开语音」的概率阈值。
pub const SPEECH_END: f32 = 0.35;

/// 连续多少帧低于 [`SPEECH_END`] 才认为语音结束。
pub const QUIET_FRAMES: u32 = 13;

/// 一段语音。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SpeechWindow {
    /// 起点（相对本窗输入的毫秒数）。
    pub start_ms: u64,
    /// 终点（不含）。
    pub end_ms: u64,
    /// 该段的 16 kHz 单声道样本，供转写直接使用。
    pub pcm: Vec<i16>,
}

/// 分窗产生的事件。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Event {
    /// 一段语音。
    Speech(SpeechWindow),
    /// 两段语音之间的静音，可用于判断是否需要新字幕行。
    Silence { start_ms: u64, end_ms: u64 },
}

/// 逐帧分窗器。
pub struct Windows<S: Scorer> {
    scorer: S,
    /// 尚未成帧的样本。
    pending: Vec<i16>,
    /// 已消费的样本数（用于换算毫秒）。
    consumed: u64,
    /// 当前语音段的起点样本数。
    speech_from: Option<u64>,
    /// 当前语音段的样本缓冲。
    speech: Vec<i16>,
    /// 语音期间连续静音帧数。
    quiet: u32,
    /// 最近一次静音间隙的起点样本数。
    silence_from: u64,
}

impl<S: Scorer> Windows<S> {
    /// 用给定打分器构造。
    pub fn new(scorer: S) -> Self {
        Self {
            scorer,
            pending: Vec::new(),
            consumed: 0,
            speech_from: None,
            speech: Vec::new(),
            quiet: 0,
            silence_from: 0,
        }
    }

    /// 喂入一段样本，返回已闭合的窗口。
    pub fn push(&mut self, pcm: &[i16]) -> Vec<Event> {
        self.pending.extend_from_slice(pcm);
        let mut events = Vec::new();
        while self.pending.len() >= FRAME_SAMPLES {
            let frame = self.pending.drain(..FRAME_SAMPLES).collect::<Vec<_>>();
            self.consume_frame(&frame, &mut events);
        }
        events
    }

    /// 结束输入：用剩余不足一帧的样本收尾，并闭合打开中的语音段。
    pub fn finish(&mut self) -> Vec<Event> {
        let mut events = Vec::new();
        if !self.pending.is_empty() {
            let frame = std::mem::take(&mut self.pending);
            self.consume_frame(&frame, &mut events);
        }
        if self.speech_from.is_some() {
            events.push(self.close_speech(self.consumed));
        }
        let silence_end = self.consumed;
        if silence_end > self.silence_from {
            events.push(Event::Silence {
                start_ms: ms(self.silence_from),
                end_ms: ms(silence_end),
            });
        }
        events
    }

    fn consume_frame(&mut self, frame: &[i16], events: &mut Vec<Event>) {
        let frame_start = self.consumed;
        self.consumed += frame.len() as u64;
        let probability = self.scorer.score(frame);
        if self.speech_from.is_none() {
            if probability >= SPEECH_START {
                self.speech_from = Some(frame_start);
                self.speech = frame.to_vec();
                self.quiet = 0;
            }
            return;
        }
        if probability < SPEECH_END {
            self.quiet += 1;
        } else {
            self.quiet = 0;
        }
        self.speech.extend_from_slice(frame);
        if self.quiet < QUIET_FRAMES {
            return;
        }
        // 静音从「连续静音的第一帧」开始，窗口止于那里，静音帧留给间隙。
        let end = self.consumed - u64::from(self.quiet) * FRAME_SAMPLES as u64;
        let tail = usize::try_from(self.quiet).unwrap_or_default() * FRAME_SAMPLES;
        self.speech.truncate(self.speech.len().saturating_sub(tail));
        events.push(self.close_speech(end));
    }

    fn close_speech(&mut self, end: u64) -> Event {
        let start = self.speech_from.take().unwrap_or(self.silence_from);
        let pcm = std::mem::take(&mut self.speech);
        self.quiet = 0;
        self.silence_from = end;
        Event::Speech(SpeechWindow {
            start_ms: ms(start),
            end_ms: ms(end),
            pcm,
        })
    }
}

fn ms(samples: u64) -> u64 {
    samples.saturating_mul(1_000) / u64::from(SAMPLE_RATE)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::vad::EnergyVad;

    fn silence_ms(ms: u64) -> Vec<i16> {
        vec![0; (u64::from(SAMPLE_RATE) * ms / 1_000) as usize]
    }

    fn tone_ms(ms: u64, amplitude: i16) -> Vec<i16> {
        let len = (u64::from(SAMPLE_RATE) * ms / 1_000) as usize;
        (0..len)
            .map(|index| {
                let phase = (index % 32) as f32 / 32.0 * std::f32::consts::TAU;
                (phase.sin() * f32::from(amplitude)) as i16
            })
            .collect()
    }

    fn speech_windows(events: &[Event]) -> Vec<&SpeechWindow> {
        events
            .iter()
            .filter_map(|event| match event {
                Event::Speech(window) => Some(window),
                Event::Silence { .. } => None,
            })
            .collect()
    }

    #[test]
    fn silence_produces_no_speech() {
        let mut windows = Windows::new(EnergyVad::default());
        let mut events = windows.push(&silence_ms(1_000));
        events.extend(windows.finish());
        assert!(speech_windows(&events).is_empty(), "静音不应出窗");
        assert!(matches!(events.as_slice(), [Event::Silence { .. }]));
    }

    #[test]
    fn a_tone_burst_becomes_one_window() {
        let mut windows = Windows::new(EnergyVad::default());
        let mut input = silence_ms(500);
        input.extend(tone_ms(600, 20_000));
        input.extend(silence_ms(800));
        let mut events = windows.push(&input);
        events.extend(windows.finish());
        let speech = speech_windows(&events);
        assert_eq!(speech.len(), 1, "应只有一段语音");
        let window = speech[0];
        assert!(
            (480..=520).contains(&window.start_ms),
            "起点应落在语音开始附近：{}",
            window.start_ms
        );
        assert!(
            (1_090..=1_160).contains(&window.end_ms),
            "终点应落在静音累计满 13 帧处：{}",
            window.end_ms
        );
        assert!(!window.pcm.is_empty(), "窗口应带 PCM");
    }

    #[test]
    fn a_short_gap_does_not_split_the_window() {
        let mut windows = Windows::new(EnergyVad::default());
        let mut input = tone_ms(400, 20_000);
        input.extend(tone_ms(120, 0)); // 120 ms 静音 < 13 帧（416 ms）
        input.extend(tone_ms(400, 20_000));
        input.extend(silence_ms(800));
        let mut events = windows.push(&input);
        events.extend(windows.finish());
        assert_eq!(speech_windows(&events).len(), 1, "短停顿不应断开");
    }

    #[test]
    fn finish_closes_an_open_window() {
        let mut windows = Windows::new(EnergyVad::default());
        let mut events = windows.push(&tone_ms(500, 20_000));
        assert!(speech_windows(&events).is_empty(), "未闭合前不产出");
        events.extend(windows.finish());
        assert_eq!(speech_windows(&events).len(), 1);
        assert!((490..=520).contains(&speech_windows(&events)[0].end_ms));
    }
}

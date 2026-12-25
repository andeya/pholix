//! TV 翻译限流辅助：`utils/TranslationRetryAfter`、`SubtitleTranslationApi.retryDelayMillis`、
//! `PublicSubtitleTranslationApi.isGoogleChallenge`、`SubtitleTranslationServices.isRateLimited`、
//! `AudioTranslationRateLimit` 与 `TranslationFailureStreak`。

use std::collections::HashMap;

use chrono::NaiveDateTime;
use serde_json::Value;

use super::Service;

const GEMINI_PEEK_BYTES: usize = 16 * 1024;

/// TV `TranslationRetryAfter.delayMillis(Headers)`：解析 `Retry-After`。
///
/// 纯数字按秒换算（负数与极小值钳到 `-1`）；否则按 HTTP-date（RFC 1123 / RFC 850 /
/// asctime）计算距 `now_ms` 的毫秒数（不小于 0）。缺失或无法解析返回 `-1`。
#[must_use]
pub fn delay_millis(retry_after: Option<&str>, now_ms: i64) -> i64 {
    let Some(value) = retry_after else {
        return -1;
    };
    let value = value.trim();
    if let Ok(seconds) = value.parse::<i64>() {
        return seconds.saturating_mul(1000).max(-1);
    }
    let Some(date_ms) = parse_http_date(value) else {
        return -1;
    };
    date_ms.saturating_sub(now_ms).max(0)
}

fn parse_http_date(value: &str) -> Option<i64> {
    let trimmed = value.trim();
    let without_gmt = trimmed.strip_suffix(" GMT").unwrap_or(trimmed);
    for format in [
        "%a, %d %b %Y %H:%M:%S",
        "%A, %d-%b-%y %H:%M:%S",
        "%a %b %e %H:%M:%S %Y",
        "%a %b %d %H:%M:%S %Y",
    ] {
        if let Ok(date) = NaiveDateTime::parse_from_str(without_gmt, format) {
            return Some(date.and_utc().timestamp_millis());
        }
    }
    None
}

/// TV `SubtitleTranslationApi.retryDelayMillis`：解析 Gemini 429 响应体里的
/// `error.details[].retryDelay`（如 `37s` / `1.5s`），取所有 `RetryInfo` 的最大值。
///
/// 非 Gemini、缺失或非法返回 `-1`；负时长返回 `-1`；只读取正文前 16 KiB。
#[must_use]
pub fn retry_delay_millis(service: Service, body: &str) -> i64 {
    if service != Service::Gemini {
        return -1;
    }
    let Some(details) = gemini_error_details(body) else {
        return -1;
    };
    details
        .iter()
        .fold(-1, |max, detail| max.max(google_retry_info_millis(detail)))
}

/// TV `SubtitleTranslationApi.geminiKeyRejected`：400 且包含
/// `type.googleapis.com/google.rpc.ErrorInfo` 的 `API_KEY_INVALID`。
#[must_use]
pub fn gemini_key_rejected(status: u16, body: &str) -> bool {
    if status != 400 {
        return false;
    }
    let Some(details) = gemini_error_details(body) else {
        return false;
    };
    details.iter().any(|detail| {
        detail.get("@type").and_then(Value::as_str)
            == Some("type.googleapis.com/google.rpc.ErrorInfo")
            && detail.get("reason").and_then(Value::as_str) == Some("API_KEY_INVALID")
    })
}

fn gemini_error_details(body: &str) -> Option<Vec<Value>> {
    let bytes = body.as_bytes();
    let limited = if bytes.len() > GEMINI_PEEK_BYTES {
        String::from_utf8_lossy(&bytes[..GEMINI_PEEK_BYTES]).into_owned()
    } else {
        body.to_owned()
    };
    let root: Value = serde_json::from_str(&limited).ok()?;
    root.get("error")?.get("details")?.as_array().cloned()
}

fn google_retry_info_millis(detail: &Value) -> i64 {
    if detail.get("@type").and_then(Value::as_str)
        != Some("type.googleapis.com/google.rpc.RetryInfo")
    {
        return -1;
    }
    let Some(delay) = detail.get("retryDelay").and_then(Value::as_str) else {
        return -1;
    };
    parse_retry_delay_millis(delay).unwrap_or(-1)
}

/// 解析 `"PT" + field`（Google `RetryInfo.retryDelay`，如 `37s`、`1.5s`、`1m30s`）。
///
/// 负时长返回 `Some(-1)`；非法返回 `None`。
fn parse_retry_delay_millis(value: &str) -> Option<i64> {
    let mut scan = DurationScan::new(value);
    let mut seconds: i128 = 0;
    let mut nanos: i128 = 0;
    let mut any = false;
    while !scan.done() {
        let sign = scan.sign();
        let (whole, fraction) = scan.number()?;
        if scan.done() {
            return None;
        }
        add_component(
            &mut seconds,
            &mut nanos,
            sign,
            whole,
            fraction,
            scan.unit()?,
        )?;
        any = true;
    }
    if !any {
        return None;
    }
    millis_of(seconds, nanos)
}

/// Go `time.ParseDuration` 风格的顺序扫描器：只需要前进一步的光标与三个取词动作。
struct DurationScan<'a> {
    bytes: &'a [u8],
    pos: usize,
}

impl<'a> DurationScan<'a> {
    fn new(value: &'a str) -> Self {
        Self {
            bytes: value.trim().as_bytes(),
            pos: 0,
        }
    }

    fn done(&self) -> bool {
        self.pos >= self.bytes.len()
    }

    fn peek(&self) -> Option<u8> {
        self.bytes.get(self.pos).copied()
    }

    /// 可选正负号。
    fn sign(&mut self) -> i128 {
        match self.peek() {
            Some(b'+') => {
                self.pos += 1;
                1
            }
            Some(b'-') => {
                self.pos += 1;
                -1
            }
            _ => 1,
        }
    }

    /// 整数部分与小数部分的纳秒值（小数最多 9 位）。
    fn number(&mut self) -> Option<(i128, i128)> {
        let whole_start = self.pos;
        self.skip_digits();
        if self.pos == whole_start {
            return None;
        }
        let whole: i128 = std::str::from_utf8(&self.bytes[whole_start..self.pos])
            .ok()?
            .parse()
            .ok()?;
        if self.peek() != Some(b'.') {
            return Some((whole, 0));
        }
        self.pos += 1;
        let fraction_start = self.pos;
        self.skip_digits();
        let digits = self.pos - fraction_start;
        if digits == 0 || digits > 9 {
            return None;
        }
        let mut value: i128 = std::str::from_utf8(&self.bytes[fraction_start..self.pos])
            .ok()?
            .parse()
            .ok()?;
        for _ in digits..9 {
            value *= 10;
        }
        Some((whole, value))
    }

    fn skip_digits(&mut self) {
        while self.peek().is_some_and(|byte| byte.is_ascii_digit()) {
            self.pos += 1;
        }
    }

    /// 单位字母（大小写归一）。
    fn unit(&mut self) -> Option<u8> {
        let unit = self.peek()?.to_ascii_uppercase();
        self.pos += 1;
        Some(unit)
    }
}

/// 把一段 `value+单位` 累加进秒/纳秒；时分不允许小数。
fn add_component(
    seconds: &mut i128,
    nanos: &mut i128,
    sign: i128,
    whole: i128,
    fraction: i128,
    unit: u8,
) -> Option<()> {
    match unit {
        b'H' if fraction == 0 => {
            *seconds = seconds.checked_add(sign * whole * 3600)?;
        }
        b'M' if fraction == 0 => {
            *seconds = seconds.checked_add(sign * whole * 60)?;
        }
        b'S' => {
            *seconds = seconds.checked_add(sign * whole)?;
            *nanos = nanos.checked_add(sign * fraction)?;
        }
        _ => return None,
    }
    Some(())
}

/// 秒 + 纳秒 → 毫秒（毫秒向上取整）；负数按 TV 语义统一成 `-1`。
fn millis_of(seconds: i128, nanos: i128) -> Option<i64> {
    let mut total_seconds = seconds + nanos / 1_000_000_000;
    let mut remainder = nanos % 1_000_000_000;
    if remainder < 0 {
        remainder += 1_000_000_000;
        total_seconds -= 1;
    }
    if total_seconds < 0 {
        return Some(-1);
    }
    let seconds_ms = total_seconds.checked_mul(1000)?;
    let extra_ms = (remainder + 999_999) / 1_000_000;
    i64::try_from(seconds_ms.saturating_add(extra_ms))
        .ok()
        .map_or(Some(i64::MAX), Some)
}

/// TV `PublicSubtitleTranslationApi.isGoogleChallenge`：3xx 且 `Location` 指向
/// `www.google.com/sorry/`。
#[must_use]
pub fn is_google_challenge(status: u16, location: Option<&str>, request_url: &str) -> bool {
    if !(300..=399).contains(&status) {
        return false;
    }
    let Some(location) = location else {
        return false;
    };
    let Ok(base) = url::Url::parse(request_url) else {
        return false;
    };
    let Ok(target) = base.join(location) else {
        return false;
    };
    target.host_str() == Some("www.google.com") && target.path().starts_with("/sorry/")
}

/// TV `SubtitleTranslationServices.isRateLimited`：429、DeepL 456 或 Google 挑战页。
#[must_use]
pub fn is_rate_limited(
    service: Service,
    status: u16,
    location: Option<&str>,
    request_url: &str,
) -> bool {
    status == 429
        || (service == Service::DeepL && status == 456)
        || (service == Service::GoogleGtx && is_google_challenge(status, location, request_url))
}

/// TV `AudioTranslationRateLimit` 的默认重试延迟（毫秒）。
pub const DEFAULT_AUDIO_RETRY_MS: i64 = 2_000;
/// TV `AudioTranslationRateLimit.SHORT_RETRY_MS`。
pub const SHORT_AUDIO_RETRY_MS: i64 = 3_000;
const MIN_FALLBACK_MS: i64 = 30_000;
const MAX_FALLBACK_MS: i64 = 300_000;

/// TV `AudioTranslationRateLimit`：音轨翻译的限流截止与指数退避恢复。
///
/// 截止时间表按 scope 保存；方法接收调用方的单调毫秒时钟，便于测试与宿主替换时钟。
#[derive(Debug, Clone)]
pub struct AudioRateLimit {
    scope: String,
    fallback_ms: i64,
    recovery_at: i64,
    recovered_at: Option<i64>,
    deadlines: HashMap<String, i64>,
}

impl AudioRateLimit {
    #[must_use]
    pub fn new(scope: &str) -> Self {
        Self {
            scope: scope.to_owned(),
            fallback_ms: MIN_FALLBACK_MS,
            recovery_at: 0,
            recovered_at: None,
            deadlines: HashMap::new(),
        }
    }

    /// 当前 scope 剩余限流时间（毫秒）；过期条目顺带删除。
    pub fn remaining_ms(&mut self, now_ms: i64) -> i64 {
        let Some(deadline) = self.deadlines.get(&self.scope).copied() else {
            return 0;
        };
        if deadline > now_ms {
            deadline - now_ms
        } else {
            self.deadlines.remove(&self.scope);
            0
        }
    }

    /// TV `AudioTranslationRateLimit.check`：仍在限流时返回剩余毫秒。
    pub fn check(&mut self, now_ms: i64) -> Option<i64> {
        let delay = self.remaining_ms(now_ms);
        (delay > 0).then_some(delay)
    }

    /// TV `AudioTranslationRateLimit.record`：负延迟按默认 2 秒记录，同 scope 取较晚截止。
    pub fn record(&mut self, retry_ms: i64, now_ms: i64) {
        let delay = if retry_ms < 0 {
            DEFAULT_AUDIO_RETRY_MS
        } else {
            retry_ms
        };
        let deadline = now_ms.saturating_add(delay);
        self.deadlines
            .entry(self.scope.clone())
            .and_modify(|current| *current = (*current).max(deadline))
            .or_insert(deadline);
    }

    /// TV `AudioTranslationRateLimit.deferRecovery`：安排下一次恢复窗口并返回等待毫秒。
    ///
    /// 上次恢复后已满 5 分钟则把退避重置回 30 秒；每次调用后退避翻倍（上限 5 分钟）。
    pub fn defer_recovery(&mut self, now_ms: i64) -> i64 {
        if let Some(recovered_at) = self.recovered_at
            && now_ms - recovered_at >= MAX_FALLBACK_MS
        {
            self.fallback_ms = MIN_FALLBACK_MS;
        }
        self.recovered_at = None;
        self.recovery_at = now_ms.saturating_add(self.fallback_ms);
        self.fallback_ms = (self.fallback_ms * 2).min(MAX_FALLBACK_MS);
        (self.recovery_at - now_ms).max(self.remaining_ms(now_ms))
    }

    /// TV `AudioTranslationRateLimit.canRecover`：恢复窗口已到且没有限流截止。
    pub fn can_recover(&mut self, now_ms: i64) -> bool {
        now_ms >= self.recovery_at && self.remaining_ms(now_ms) == 0
    }

    /// TV `AudioTranslationRateLimit.recovered`：记录最近一次成功恢复时间。
    pub fn recovered(&mut self, now_ms: i64) {
        self.recovered_at = Some(now_ms);
    }
}

/// TV `TranslationFailureStreak`：同一翻译服务连续失败 3 次后切换。
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct FailureStreak {
    failures: u8,
}

impl FailureStreak {
    pub const LIMIT: u8 = 3;

    #[must_use]
    pub fn will_reach_limit(&self) -> bool {
        self.failures >= Self::LIMIT - 1
    }

    /// 记录一次失败；达到上限后返回 `true`（继续记录保持上限并仍返回 `true`）。
    pub fn record_failure(&mut self) -> bool {
        if self.failures < Self::LIMIT {
            self.failures += 1;
        }
        self.failures == Self::LIMIT
    }

    pub fn reset(&mut self) {
        self.failures = 0;
    }

    #[must_use]
    pub fn failures(&self) -> u8 {
        self.failures
    }
}

/// TV `TranslationRetryAfter` 的内存表：按 endpoint 记录重试截止时间。
#[derive(Debug, Default)]
pub struct RetryAfter {
    deadlines: HashMap<String, i64>,
}

impl RetryAfter {
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// TV `TranslationRetryAfter.remainingMillis`：过期条目顺带删除。
    pub fn remaining_millis(&mut self, endpoint: &str, now_ms: i64) -> i64 {
        let Some(deadline) = self.deadlines.get(endpoint).copied() else {
            return 0;
        };
        if deadline > now_ms {
            deadline - now_ms
        } else {
            self.deadlines.remove(endpoint);
            0
        }
    }

    /// TV `TranslationRetryAfter.isWaiting`。
    pub fn is_waiting(&mut self, endpoint: &str, now_ms: i64) -> bool {
        self.remaining_millis(endpoint, now_ms) > 0
    }

    /// TV `TranslationRetryAfter.record`：从 `Retry-After` 头计算并记录延迟。
    pub fn record_headers(
        &mut self,
        endpoint: &str,
        retry_after: Option<&str>,
        now_ms: i64,
        wall_now_ms: i64,
    ) {
        let delay = delay_millis(retry_after, wall_now_ms);
        self.record_delay_millis(endpoint, delay, now_ms);
    }

    /// TV `TranslationRetryAfter.recordDelay`。
    pub fn record_delay_seconds(&mut self, endpoint: &str, seconds: i64, now_ms: i64) {
        self.record_delay_millis(endpoint, seconds.saturating_mul(1000), now_ms);
    }

    /// TV `TranslationRetryAfter.recordDelayMillis`：只记录正延迟，同 endpoint 取较晚截止。
    pub fn record_delay_millis(&mut self, endpoint: &str, delay_ms: i64, now_ms: i64) {
        if delay_ms <= 0 {
            return;
        }
        let deadline = now_ms.saturating_add(delay_ms);
        self.deadlines
            .entry(endpoint.to_owned())
            .and_modify(|current| *current = (*current).max(deadline))
            .or_insert(deadline);
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, reason = "测试断言用 unwrap 失败即失败")]

    use super::*;

    #[test]
    fn parses_retry_after_seconds_and_http_dates() {
        assert_eq!(delay_millis(None, 0), -1);
        assert_eq!(delay_millis(Some("120"), 0), 120_000);
        assert_eq!(delay_millis(Some(" 5 "), 0), 5_000);
        assert_eq!(delay_millis(Some("-5"), 0), -1);
        assert_eq!(delay_millis(Some("not a date"), 0), -1);
        assert_eq!(delay_millis(Some("9223372036854775807"), 0), i64::MAX);

        let rfc1123 = "Wed, 21 Oct 2015 07:28:00 GMT";
        assert_eq!(delay_millis(Some(rfc1123), 1_445_412_478_500), 1_500);
        assert_eq!(delay_millis(Some(rfc1123), 1_445_412_481_000), 0);
        let rfc850 = "Sunday, 06-Nov-94 08:49:37 GMT";
        assert_eq!(delay_millis(Some(rfc850), 784_111_775_000), 2_000);
        let asctime = "Sun Nov  6 08:49:37 1994";
        assert_eq!(delay_millis(Some(asctime), 784_111_775_000), 2_000);
    }

    #[test]
    fn parses_gemini_retry_info_and_key_rejection() {
        let body = r#"{"error":{"details":[{"@type":"type.googleapis.com/google.rpc.RetryInfo","retryDelay":"37s"}]}}"#;
        assert_eq!(retry_delay_millis(Service::Gemini, body), 37_000);
        assert_eq!(retry_delay_millis(Service::OpenAi, body), -1);

        let fractional = r#"{"error":{"details":[{"@type":"type.googleapis.com/google.rpc.RetryInfo","retryDelay":"1.5s"}]}}"#;
        assert_eq!(retry_delay_millis(Service::Gemini, fractional), 1_500);
        let ceil = r#"{"error":{"details":[{"@type":"type.googleapis.com/google.rpc.RetryInfo","retryDelay":"1.0000001s"}]}}"#;
        assert_eq!(retry_delay_millis(Service::Gemini, ceil), 1_001);
        let compound = r#"{"error":{"details":[{"@type":"type.googleapis.com/google.rpc.RetryInfo","retryDelay":"1m30s"}]}}"#;
        assert_eq!(retry_delay_millis(Service::Gemini, compound), 90_000);
        let negative = r#"{"error":{"details":[{"@type":"type.googleapis.com/google.rpc.RetryInfo","retryDelay":"-5s"}]}}"#;
        assert_eq!(retry_delay_millis(Service::Gemini, negative), -1);
        let multiple = r#"{"error":{"details":[{"@type":"type.googleapis.com/google.rpc.RetryInfo","retryDelay":"2s"},{"@type":"type.googleapis.com/google.rpc.RetryInfo","retryDelay":"5s"},{"@type":"other","retryDelay":"9s"}]}}"#;
        assert_eq!(retry_delay_millis(Service::Gemini, multiple), 5_000);
        assert_eq!(retry_delay_millis(Service::Gemini, "not json"), -1);
        assert_eq!(retry_delay_millis(Service::Gemini, "{}"), -1);

        let invalid_key = r#"{"error":{"details":[{"@type":"type.googleapis.com/google.rpc.ErrorInfo","reason":"API_KEY_INVALID"}]}}"#;
        assert!(gemini_key_rejected(400, invalid_key));
        assert!(!gemini_key_rejected(401, invalid_key));
        assert!(!gemini_key_rejected(
            400,
            r#"{"error":{"details":[{"@type":"type.googleapis.com/google.rpc.ErrorInfo","reason":"OTHER"}]}}"#
        ));
        assert!(!gemini_key_rejected(400, "{}"));

        let mut padded = String::from(r#"{"error":{"pad":""#);
        padded.push_str(&"x".repeat(GEMINI_PEEK_BYTES));
        padded.push_str(
            r#"","details":[{"@type":"type.googleapis.com/google.rpc.RetryInfo","retryDelay":"5s"}]}}"#,
        );
        assert_eq!(retry_delay_millis(Service::Gemini, &padded), -1);
    }

    #[test]
    fn detects_rate_limit_responses_and_google_challenge() {
        let base = "https://translate.googleapis.com/translate_a/single?client=gtx";
        assert!(is_rate_limited(Service::DeepL, 456, None, base));
        assert!(is_rate_limited(Service::DeepL, 429, None, base));
        assert!(!is_rate_limited(Service::OpenAi, 456, None, base));
        assert!(is_rate_limited(Service::GoogleGtx, 429, None, base));
        assert!(is_rate_limited(
            Service::GoogleGtx,
            302,
            Some("https://www.google.com/sorry/index?continue=x"),
            base
        ));
        assert!(is_rate_limited(
            Service::GoogleGtx,
            302,
            Some("/sorry/index"),
            "https://www.google.com/translate_a/single"
        ));
        assert!(!is_google_challenge(
            302,
            Some("https://www.google.com/search"),
            base
        ));
        assert!(!is_google_challenge(
            302,
            Some("https://example.com/sorry/index"),
            base
        ));
        assert!(!is_google_challenge(
            200,
            Some("https://www.google.com/sorry/x"),
            base
        ));
        assert!(!is_google_challenge(302, None, base));
        assert!(!is_google_challenge(
            302,
            Some("https://www.google.com/sorry/x"),
            "::"
        ));
    }

    #[test]
    fn audio_rate_limit_tracks_retry_and_backoff() {
        let mut limit = AudioRateLimit::new("scope");
        assert_eq!(limit.remaining_ms(1_000), 0);
        assert_eq!(limit.check(1_000), None);

        limit.record(-1, 1_000);
        assert_eq!(limit.remaining_ms(1_000), 2_000);
        assert_eq!(limit.check(1_000), Some(2_000));
        assert_eq!(limit.remaining_ms(2_999), 1);
        assert_eq!(limit.remaining_ms(3_000), 0);
        assert_eq!(limit.check(3_000), None);

        limit.record(5_000, 0);
        limit.record(3_000, 0);
        assert_eq!(limit.remaining_ms(0), 5_000);
        limit.record(-1, 0);
        assert_eq!(limit.remaining_ms(0), 5_000);
        assert_eq!(SHORT_AUDIO_RETRY_MS, 3_000);

        let mut limit = AudioRateLimit::new("scope");
        assert_eq!(limit.defer_recovery(0), 30_000);
        assert!(!limit.can_recover(29_999));
        assert!(limit.can_recover(30_000));
        assert_eq!(limit.defer_recovery(1_000), 60_000);
        assert!(!limit.can_recover(60_999));
        assert!(limit.can_recover(61_000));
        limit.recovered(2_000);
        assert_eq!(limit.defer_recovery(302_000), 30_000);
        limit.recovered(400_000);
        assert_eq!(limit.defer_recovery(699_999), 60_000);

        let mut limit = AudioRateLimit::new("scope");
        limit.record(50_000, 0);
        assert_eq!(limit.defer_recovery(0), 50_000);
        let mut limit = AudioRateLimit::new("scope");
        limit.record(40_000, 0);
        assert_eq!(limit.defer_recovery(0), 40_000);
        assert!(!limit.can_recover(30_000));
        assert!(limit.can_recover(40_000));
    }

    #[test]
    fn failure_streak_switches_after_three_failures() {
        let mut streak = FailureStreak::default();
        assert_eq!(streak.failures(), 0);
        assert!(!streak.will_reach_limit());
        assert!(!streak.record_failure());
        assert_eq!(streak.failures(), 1);
        assert!(!streak.will_reach_limit());
        assert!(!streak.record_failure());
        assert!(streak.will_reach_limit());
        assert!(streak.record_failure());
        assert_eq!(streak.failures(), 3);
        assert!(streak.will_reach_limit());
        assert!(streak.record_failure());
        assert_eq!(streak.failures(), 3);
        streak.reset();
        assert_eq!(streak.failures(), 0);
        assert!(!streak.will_reach_limit());
    }

    #[test]
    fn retry_after_table_tracks_deadlines_per_endpoint() {
        let mut table = RetryAfter::new();
        assert_eq!(table.remaining_millis("a", 1_000), 0);
        assert!(!table.is_waiting("a", 1_000));

        table.record_delay_seconds("a", 5, 1_000);
        assert_eq!(table.remaining_millis("a", 1_000), 5_000);
        assert_eq!(table.remaining_millis("a", 5_999), 1);
        assert!(table.is_waiting("a", 5_999));
        assert_eq!(table.remaining_millis("a", 6_000), 0);
        assert_eq!(table.remaining_millis("a", 6_001), 0);

        table.record_headers("b", Some("10"), 0, 0);
        assert_eq!(table.remaining_millis("b", 0), 10_000);
        table.record_delay_seconds("b", 3, 0);
        assert_eq!(table.remaining_millis("b", 0), 10_000);
        table.record_delay_millis("b", 20_000, 0);
        assert_eq!(table.remaining_millis("b", 0), 20_000);

        table.record_delay_millis("c", 0, 0);
        table.record_delay_millis("c", -5, 0);
        assert_eq!(table.remaining_millis("c", 0), 0);

        table.record_headers(
            "d",
            Some("Wed, 21 Oct 2015 07:28:00 GMT"),
            100,
            1_445_412_478_500,
        );
        assert_eq!(table.remaining_millis("d", 100), 1_500);
    }
}

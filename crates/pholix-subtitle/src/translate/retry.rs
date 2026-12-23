//! TV 翻译限流辅助：`utils/TranslationRetryAfter`、`SubtitleTranslationApi.retryDelayMillis`、
//! `PublicSubtitleTranslationApi.isGoogleChallenge` 与 `SubtitleTranslationServices.isRateLimited`。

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
    let bytes = value.trim().as_bytes();
    let mut pos = 0;
    let mut seconds: i128 = 0;
    let mut nanos: i128 = 0;
    let mut any = false;
    while pos < bytes.len() {
        let sign = match bytes[pos] {
            b'+' => {
                pos += 1;
                1
            }
            b'-' => {
                pos += 1;
                -1
            }
            _ => 1,
        };
        let start = pos;
        while pos < bytes.len() && bytes[pos].is_ascii_digit() {
            pos += 1;
        }
        if pos == start {
            return None;
        }
        let whole: i128 = std::str::from_utf8(&bytes[start..pos]).ok()?.parse().ok()?;
        let mut fraction_nanos: i128 = 0;
        if pos < bytes.len() && bytes[pos] == b'.' {
            pos += 1;
            let fraction_start = pos;
            while pos < bytes.len() && bytes[pos].is_ascii_digit() {
                pos += 1;
            }
            if pos == fraction_start || pos - fraction_start > 9 {
                return None;
            }
            let fraction = std::str::from_utf8(&bytes[fraction_start..pos]).ok()?;
            let mut value: i128 = fraction.parse().ok()?;
            for _ in fraction.len()..9 {
                value *= 10;
            }
            fraction_nanos = value;
        }
        if pos >= bytes.len() {
            return None;
        }
        let unit = bytes[pos].to_ascii_uppercase();
        pos += 1;
        match unit {
            b'H' => {
                if fraction_nanos != 0 {
                    return None;
                }
                seconds = seconds.checked_add(sign * whole * 3600)?;
            }
            b'M' => {
                if fraction_nanos != 0 {
                    return None;
                }
                seconds = seconds.checked_add(sign * whole * 60)?;
            }
            b'S' => {
                seconds = seconds.checked_add(sign * whole)?;
                nanos = nanos.checked_add(sign * fraction_nanos)?;
            }
            _ => return None,
        }
        any = true;
    }
    if !any {
        return None;
    }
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

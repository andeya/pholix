//! 系统通知封装：经 `rune-notify` 发通知，平台不支持时静默返回 `false`。

/// 系统通知是否可用。
#[must_use]
pub fn available() -> bool {
    rune_notify::available()
}

/// 发送系统通知；同 id 会替换旧通知。
pub fn post(id: &str, title: &str, body: &str) -> bool {
    rune_notify::post(&rune_notify::Notification::new(id, title).body(body))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn post_without_notification_support_is_a_no_op() {
        if !available() {
            assert!(!post("pholix-test", "title", "body"));
        }
    }
}

//! The Rust port of `catvod/src/main/java/com/github/catvod/utils/Json.java`.
//!
//! Replace each `unimplemented!` with the port of the source function. Return `Err` where
//! the source throws or raises: the caller gets an error there too. After changing a
//! signature, run `rust-anything refresh` to regenerate the bindings. `rust-anything diff` checks
//! behavior against what the source recorded.

#![forbid(unsafe_code)]

/// Port of `isObj` (`catvod/src/main/java/com/github/catvod/utils/Json.java:43`).
pub fn is_obj(text: String) -> Result<bool, String> {
    if text.trim().is_empty() {
        return Ok(false);
    }
    Ok(matches!(
        serde_json::from_str::<serde_json::Value>(&text),
        Ok(serde_json::Value::Object(_))
    ))
}

/// Port of `isArray` (`catvod/src/main/java/com/github/catvod/utils/Json.java:53`).
pub fn is_array(text: String) -> Result<bool, String> {
    if text.trim().is_empty() {
        return Ok(false);
    }
    Ok(matches!(
        serde_json::from_str::<serde_json::Value>(&text),
        Ok(serde_json::Value::Array(_))
    ))
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, reason = "测试断言用 unwrap 失败即失败")]

    use super::*;

    #[test]
    fn object_detection_matches_tv() {
        assert!(is_obj(r#"{"a":1}"#.into()).unwrap());
        assert!(!is_obj("  ".into()).unwrap());
        assert!(!is_obj("[1]".into()).unwrap());
        assert!(!is_obj("null".into()).unwrap());
        assert!(!is_obj("{bad}".into()).unwrap());
    }

    #[test]
    fn array_detection_matches_tv() {
        assert!(is_array("[1,2]".into()).unwrap());
        assert!(!is_array("[]{}".into()).unwrap());
        assert!(!is_array("{\"a\":1}".into()).unwrap());
        assert!(!is_array("".into()).unwrap());
    }
}

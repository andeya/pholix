use base64::Engine;
use tracing::{debug, warn};

/// Decode TVBox ext parameter. Tries in order:
/// 1. Plaintext (starts with `{` or `http`)
/// 2. Standard Base64
/// 3. TVBox custom char-mapping then Base64
/// 4. Raw fallback
pub fn decode_ext(ext: &str) -> String {
    let trimmed = ext.trim();
    if trimmed.is_empty() {
        return String::new();
    }

    if is_plaintext(trimmed) {
        debug!("ext decoded as plaintext");
        return trimmed.to_string();
    }

    if let Some(decoded) = try_base64(trimmed) {
        debug!("ext decoded as Base64");
        return decoded;
    }

    if let Some(decoded) = try_char_mapping(trimmed) {
        debug!("ext decoded via TVBox char-mapping");
        return decoded;
    }

    warn!("ext decoding failed, using raw value");
    trimmed.to_string()
}

fn is_plaintext(s: &str) -> bool {
    s.starts_with('{') || s.starts_with('[') || s.starts_with("http://") || s.starts_with("https://")
}

fn try_base64(s: &str) -> Option<String> {
    if !s.chars().all(|c| c.is_ascii_alphanumeric() || c == '+' || c == '/' || c == '=') {
        return None;
    }
    let bytes = base64::engine::general_purpose::STANDARD.decode(s).ok()?;
    let decoded = String::from_utf8(bytes).ok()?;
    if decoded.is_empty() {
        return None;
    }
    Some(decoded)
}

/// TVBox uses a custom char-mapping encoding where digits 0-9 map to letters g-p,
/// and lowercase letters are shifted. The encoded string is then Base64-decoded.
///
/// Mapping (encoding direction, we reverse it for decoding):
///   '0'-'9' → 'g'-'p'  (char + 55 + 2 = char + 57, i.e., '0'(48) → 'g'(103))
///   Actually the common pattern seen in TVBox repos:
///   - digits map: 0→g, 1→h, 2→i, 3→j, 4→k, 5→l, 6→m, 7→n, 8→o, 9→p
///   - lowercase: a→0, b→1, ..., f→5, g→6, h→7, i→8, j→9, k→a, l→b, etc.
///
/// The reverse mapping for decoding:
///   'g'-'p' → '0'-'9'
///   '0'-'9' → decode via offset
///   other lowercase → shift
fn try_char_mapping(s: &str) -> Option<String> {
    if !s.chars().any(|c| ('g'..='p').contains(&c)) {
        return None;
    }

    let demapped: String = s
        .chars()
        .map(|c| match c {
            'g'..='p' => (c as u8 - b'g' + b'0') as char,
            '0'..='9' => (c as u8 - b'0' + b'a') as char,
            'a'..='f' => (c as u8 - b'a' + b'A') as char,
            _ => c,
        })
        .collect();

    let bytes = base64::engine::general_purpose::STANDARD
        .decode(demapped.as_bytes())
        .ok()?;
    let decoded = String::from_utf8(bytes).ok()?;
    if decoded.is_empty() || !decoded.is_ascii() {
        return None;
    }
    Some(decoded)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn plaintext_json() {
        let ext = r#"{"url":"https://example.com"}"#;
        assert_eq!(decode_ext(ext), ext);
    }

    #[test]
    fn plaintext_url() {
        let ext = "https://example.com/api";
        assert_eq!(decode_ext(ext), ext);
    }

    #[test]
    fn empty_ext() {
        assert_eq!(decode_ext(""), "");
        assert_eq!(decode_ext("  "), "");
    }

    #[test]
    fn base64_ext() {
        use base64::Engine;
        let original = r#"{"key":"value"}"#;
        let encoded = base64::engine::general_purpose::STANDARD.encode(original);
        assert_eq!(decode_ext(&encoded), original);
    }
}

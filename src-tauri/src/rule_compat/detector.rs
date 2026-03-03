use serde_json::Value;

/// Detected format of an imported rule file.
#[derive(Debug, Clone, PartialEq)]
pub enum RuleFormat {
    PholixNative,
    TvBox,
    Legado,
    Unknown,
}

/// Auto-detect the format of an imported JSON rule.
pub fn detect_format(json: &Value) -> RuleFormat {
    if is_pholix_native(json) {
        return RuleFormat::PholixNative;
    }
    if is_tvbox(json) {
        return RuleFormat::TvBox;
    }
    if is_legado(json) {
        return RuleFormat::Legado;
    }
    RuleFormat::Unknown
}

fn is_pholix_native(json: &Value) -> bool {
    // Pholix native rules have "source" + "extraction" top-level keys
    json.get("source").is_some() && json.get("extraction").is_some()
}

fn is_tvbox(json: &Value) -> bool {
    // TVBox configs have "sites" array or "spider" field at top level
    if json.get("sites").is_some() || json.get("spider").is_some() {
        return true;
    }
    // Single TVBox site has "type_name" or "api" or "searchable"
    if json.get("api").is_some() && json.get("searchable").is_some() {
        return true;
    }
    false
}

fn is_legado(json: &Value) -> bool {
    // Legado book sources have "bookSourceUrl" + "bookSourceName"
    let check_single = |v: &Value| -> bool {
        v.get("bookSourceUrl").is_some() && v.get("bookSourceName").is_some()
    };

    if check_single(json) {
        return true;
    }
    // Legado can also be an array of book sources
    if let Some(arr) = json.as_array() {
        if let Some(first) = arr.first() {
            return check_single(first);
        }
    }
    false
}

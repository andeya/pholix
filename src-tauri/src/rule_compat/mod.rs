pub mod detector;
pub mod ext_decoder;
pub mod jsoup_parser;
pub mod lanzou;
pub mod legado;
pub mod tvbox;

use serde_json::Value;
use tracing::info;

use crate::error::AppError;
use crate::models::rule::Rule;
use detector::RuleFormat;

/// Result of an import operation.
#[derive(Debug)]
pub struct ImportResult {
    pub rules: Vec<Rule>,
    pub warnings: Vec<String>,
    pub skipped_count: usize,
    pub success_count: usize,
}

/// Import rules from a JSON value, auto-detecting the format or using a hint.
pub fn import_rules(json: &Value) -> Result<ImportResult, AppError> {
    import_rules_with_hint(json, None)
}

/// Import rules from a JSON value with an optional format hint.
pub fn import_rules_with_hint(json: &Value, format_hint: Option<&str>) -> Result<ImportResult, AppError> {
    let format = match format_hint {
        Some("tvbox") => RuleFormat::TvBox,
        Some("legado") => RuleFormat::Legado,
        Some("native") => RuleFormat::PholixNative,
        _ => detector::detect_format(json),
    };
    info!(?format, ?format_hint, "Rule format resolved");

    let entries = match format {
        RuleFormat::PholixNative => {
            // Direct parse as native rule(s)
            let rules = if let Some(arr) = json.as_array() {
                arr.iter()
                    .map(|v| serde_json::from_value::<Rule>(v.clone()))
                    .filter_map(|r| r.ok())
                    .collect::<Vec<_>>()
            } else {
                match serde_json::from_value::<Rule>(json.clone()) {
                    Ok(r) => vec![r],
                    Err(e) => return Err(AppError::Parse(format!("Invalid native rule: {}", e))),
                }
            };
            return Ok(ImportResult {
                success_count: rules.len(),
                warnings: vec![],
                skipped_count: 0,
                rules,
            });
        }
        RuleFormat::TvBox => tvbox::TvBoxAdapter::convert(json)?,
        RuleFormat::Legado => legado::LegadoAdapter::convert(json)?,
        RuleFormat::Unknown => {
            return Err(AppError::Rule(
                "无法识别的规则格式。支持 Pholix 原生、TVBox 配置、Legado 书源".into(),
            ));
        }
    };

    let mut rules = Vec::new();
    let mut warnings = Vec::new();
    let mut skipped = 0;

    for entry in entries {
        if entry.skipped {
            skipped += 1;
        }
        if let Some(w) = entry.warning {
            warnings.push(w);
        }
        if let Some(r) = entry.rule {
            rules.push(r);
        }
    }

    let success = rules.len();
    info!(
        success_count = success,
        skipped_count = skipped,
        warning_count = warnings.len(),
        "Rule import complete"
    );

    Ok(ImportResult {
        rules,
        warnings,
        skipped_count: skipped,
        success_count: success,
    })
}

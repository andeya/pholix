//! CatVod `htmlQuery`：用 CSS 选择器从 HTML 中抽取结构化字段。
//!
//! 语义对齐 TV `quickjs/src/main/java/com/fongmi/quickjs/utils/HtmlQuery.java`：
//! 严格的 plan 校验、`maxRows` 上限、`all` 字段数组、文本保真（含 `script`/`style`
//! 内容与原始空白）以及 1 MiB 输出上限。选择器由 `scraper` 解析，支持标准 CSS3；
//! Jsoup 扩展伪类（`:contains` 等）不在范围内。

use std::collections::BTreeSet;

use scraper::{ElementRef, Html, Selector};
use serde_json::{Map, Value};

const MAX_INPUT: usize = 2 * 1024 * 1024;
const MAX_PLAN: usize = 16 * 1024;
const MAX_QUERIES: usize = 16;
const MAX_ROWS: usize = 1024;
const MAX_FIELDS: usize = 32;
const MAX_OUTPUT: usize = 1024 * 1024;
const MAX_NAME: usize = 128;

struct Field {
    name: String,
    selector: Option<Selector>,
    attribute: Option<String>,
    all: bool,
}

struct Query {
    name: String,
    selector: Selector,
    max_rows: usize,
    fields: Vec<Field>,
}

/// 执行查询计划，返回 JSON 文本。
///
/// # Errors
/// HTML/plan 超限、plan 结构或选择器非法、命中行数超过 `maxRows`、输出超过 1 MiB。
pub fn query(source: &str, plan: &str) -> Result<String, String> {
    if utf16_len(source) > MAX_INPUT {
        return Err("HTML input must be a string of at most 2097152 UTF-16 characters".into());
    }
    let queries = parse_plan(plan)?;
    let document = Html::parse_document(source);
    let mut output = Map::new();
    for query in queries {
        output.insert(
            query.name.clone(),
            Value::Array(run_query(&document, &query)?),
        );
    }
    let text = Value::Object(output).to_string();
    if utf16_len(&text) > MAX_OUTPUT {
        return Err("HTML query output exceeds 1048576 characters".into());
    }
    Ok(text)
}

fn run_query(document: &Html, query: &Query) -> Result<Vec<Value>, String> {
    let mut rows = Vec::new();
    for row in document.select(&query.selector) {
        if rows.len() == query.max_rows {
            return Err(format!("HTML query exceeds maxRows: {}", query.name));
        }
        let mut object = Map::new();
        for field in &query.fields {
            object.insert(field.name.clone(), field_value(row, field));
        }
        rows.push(Value::Object(object));
    }
    Ok(rows)
}

fn field_value(row: ElementRef<'_>, field: &Field) -> Value {
    let selected = match &field.selector {
        None => vec![row],
        Some(selector) => row
            .select(selector)
            .filter(|child| child.id() != row.id())
            .collect(),
    };
    if field.all {
        Value::Array(
            selected
                .into_iter()
                .map(|node| node_value(node, field))
                .collect(),
        )
    } else {
        selected
            .into_iter()
            .next()
            .map_or(Value::Null, |node| node_value(node, field))
    }
}

fn node_value(node: ElementRef<'_>, field: &Field) -> Value {
    match &field.attribute {
        None => Value::String(node.text().collect()),
        Some(attribute) => node
            .value()
            .attr(attribute)
            .map_or(Value::Null, |value| Value::String(value.to_owned())),
    }
}

fn parse_plan(plan: &str) -> Result<Vec<Query>, String> {
    if plan.is_empty() || utf16_len(plan) > MAX_PLAN {
        return Err("HTML query plan exceeds 16384 characters".into());
    }
    let parsed: Value = serde_json::from_str(plan)
        .map_err(|error| format!("HTML query plan must be a JSON object: {error}"))?;
    let Value::Object(plan) = parsed else {
        return Err("HTML query plan must be a JSON object".into());
    };
    only_keys(&plan, &["queries"])?;
    let Some(Value::Object(queries)) = plan.get("queries") else {
        return Err("HTML query requires 1..16 queries".into());
    };
    if queries.is_empty() || queries.len() > MAX_QUERIES {
        return Err("HTML query requires 1..16 queries".into());
    }
    queries
        .iter()
        .map(|(name, value)| parse_query(name, value))
        .collect()
}

fn parse_query(name: &str, value: &Value) -> Result<Query, String> {
    check_name(name, "Invalid HTML query")?;
    let Value::Object(options) = value else {
        return Err("Invalid HTML query".into());
    };
    only_keys(options, &["selector", "fields", "maxRows"])?;
    let selector = parse_selector(string(options, "selector")?)?;
    let max_rows = parse_rows(options)?;
    let fields = parse_fields(options)?;
    Ok(Query {
        name: name.to_owned(),
        selector,
        max_rows,
        fields,
    })
}

fn parse_rows(options: &Map<String, Value>) -> Result<usize, String> {
    let Some(value) = options.get("maxRows") else {
        return Ok(MAX_ROWS);
    };
    let number = value
        .as_f64()
        .filter(|number| number.is_finite() && number.fract() == 0.0)
        .ok_or_else(|| "maxRows must be an integer from 1 to 1024".to_string())?;
    if !(1.0..=MAX_ROWS as f64).contains(&number) {
        return Err("maxRows must be an integer from 1 to 1024".into());
    }
    Ok(number as usize)
}

fn parse_fields(options: &Map<String, Value>) -> Result<Vec<Field>, String> {
    let Some(Value::Object(fields)) = options.get("fields") else {
        return Err("HTML query requires 1..32 fields".into());
    };
    if fields.is_empty() || fields.len() > MAX_FIELDS {
        return Err("HTML query requires 1..32 fields".into());
    }
    fields
        .iter()
        .map(|(name, value)| parse_field(name, value))
        .collect()
}

fn parse_field(name: &str, value: &Value) -> Result<Field, String> {
    check_name(name, "Invalid HTML query field")?;
    let Value::Object(options) = value else {
        return Err("Invalid HTML query field".into());
    };
    only_keys(options, &["selector", "attribute", "all"])?;
    let selector = options
        .get("selector")
        .map(|_| string(options, "selector").and_then(parse_selector))
        .transpose()?;
    let attribute = options
        .get("attribute")
        .map(|_| string(options, "attribute"))
        .transpose()?;
    let all = match options.get("all") {
        None => false,
        Some(Value::Bool(value)) => *value,
        Some(_) => return Err("HTML query all must be boolean".into()),
    };
    Ok(Field {
        name: name.to_owned(),
        selector,
        attribute,
        all,
    })
}

fn parse_selector(text: String) -> Result<Selector, String> {
    Selector::parse(&text).map_err(|error| format!("Invalid HTML query selector: {error:?}"))
}

fn check_name(name: &str, message: &str) -> Result<(), String> {
    if name.is_empty() || utf16_len(name) > MAX_NAME {
        return Err(message.into());
    }
    Ok(())
}

fn only_keys(options: &Map<String, Value>, allowed: &[&str]) -> Result<(), String> {
    let allowed: BTreeSet<&str> = allowed.iter().copied().collect();
    for key in options.keys() {
        if !allowed.contains(key.as_str()) {
            return Err(format!("Unknown HTML query option: {key}"));
        }
    }
    Ok(())
}

fn string(options: &Map<String, Value>, key: &str) -> Result<String, String> {
    match options.get(key) {
        Some(Value::String(value)) if !value.trim().is_empty() => Ok(value.clone()),
        _ => Err(format!("HTML query {key} must be a non-empty string")),
    }
}

fn utf16_len(text: &str) -> usize {
    text.encode_utf16().count()
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, reason = "测试断言用 unwrap 失败即失败")]

    use super::*;

    const HTML: &str = r#"<html><body>
        <ul>
          <li class="item"><a href="/a">A</a><span>x</span><span>y</span></li>
          <li class="item"><a>B</a></li>
          <li class="item"><script>var v = 1;</script><style>.a { color: red }</style></li>
        </ul>
      </body></html>"#;

    fn plan(queries: &str) -> String {
        format!(r#"{{"queries":{{{queries}}}}}"#)
    }

    #[test]
    fn extracts_text_attributes_and_arrays() {
        let plan = plan(
            r#""items":{"selector":".item","fields":{"href":{"selector":"a","attribute":"href"},"text":{"selector":"a"},"tags":{"selector":"span","all":true}}}"#,
        );
        let value: Value = serde_json::from_str(&query(HTML, &plan).unwrap()).unwrap();
        assert_eq!(value["items"].as_array().unwrap().len(), 3);
        assert_eq!(value["items"][0]["href"], "/a");
        assert_eq!(value["items"][0]["text"], "A");
        assert_eq!(value["items"][0]["tags"], serde_json::json!(["x", "y"]));
        assert_eq!(value["items"][1]["href"], Value::Null);
        assert_eq!(value["items"][1]["tags"], serde_json::json!([]));
    }

    #[test]
    fn keeps_script_style_text_verbatim() {
        let plan = plan(
            r#""raw":{"selector":".item:last-child","fields":{"body":{"selector":"script"}}}"#,
        );
        let value: Value = serde_json::from_str(&query(HTML, &plan).unwrap()).unwrap();
        assert_eq!(value["raw"][0]["body"], "var v = 1;");
    }

    #[test]
    fn rejects_invalid_plans() {
        assert!(query(HTML, "{}").is_err());
        assert!(query(HTML, &plan(r#""q":{"selector":".item","fields":{}}"#)).is_err());
        assert!(
            query(
                HTML,
                &plan(r#""q":{"selector":".item","fields":{"a":{"selector":"a"}},"extra":1}"#)
            )
            .is_err()
        );
        assert!(
            query(
                HTML,
                &plan(r#""q":{"selector":".item","maxRows":1.5,"fields":{"a":{}}}"#)
            )
            .is_err()
        );
        assert!(query(HTML, &plan(r#""q":{"selector":"a[","fields":{"a":{}}}"#)).is_err());
    }

    #[test]
    fn enforces_row_and_input_limits() {
        let plan = plan(r#""q":{"selector":"li","maxRows":1,"fields":{"a":{}}}"#);
        assert!(query("<li>1</li><li>2</li>", &plan).is_err());
        assert!(query(&"a".repeat(MAX_INPUT + 1), &plan).is_err());
    }
}

//! CatVod `htmlQuery`：用 CSS 选择器从 HTML 中抽取结构化字段。
//!
//! 语义对齐 TV `quickjs/src/main/java/com/fongmi/quickjs/utils/HtmlQuery.java`：
//! 严格的 plan 校验、`maxRows` 上限、`all` 字段数组、文本保真（含 `script`/`style`
//! 内容与原始空白）以及 1 MiB 输出上限。选择器主体由 `scraper` 解析（标准 CSS3）；
//! Jsoup 常用的后缀伪类 `:contains`/`:containsOwn`/`:matches`/`:eq`/`:lt`/`:gt`
//! 在这之后按 Jsoup 语义追加过滤；`:not(...)`/`:has(...)` 内嵌这些伪类时递归解析，
//! 例如 `.row:not(:contains(广告))`、`.row:has(a:contains(A))`。

use std::collections::BTreeSet;

use regex::Regex;
use scraper::node::Node as HtmlNode;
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
    selector: Option<Matcher>,
    attribute: Option<String>,
    all: bool,
}

struct Query {
    name: String,
    selector: Matcher,
    max_rows: usize,
    fields: Vec<Field>,
}

/// Jsoup 的集合/文本后缀伪类，按书写顺序记录、逆序应用。
enum Filter {
    /// `:contains(text)`；第二个字段表示只匹配自身文本。
    Contains(String, bool),
    Matches(Regex),
    Eq(i64),
    Lt(i64),
    Gt(i64),
    /// `:not(inner)`：内层选择器/伪类不命中时保留。
    Not(Box<Matcher>),
    /// `:has(inner)`：存在命中内层的后代时保留。
    Has(Box<Matcher>),
}

/// 基础 CSS 选择器加 Jsoup 后缀过滤；`selector` 为空表示字段作用于行自身。
struct Matcher {
    selector: Option<Selector>,
    filters: Vec<Filter>,
}

impl Matcher {
    fn select<'a>(&self, root: ElementRef<'a>, skip_self: bool) -> Vec<ElementRef<'a>> {
        let mut nodes: Vec<ElementRef<'a>> = match &self.selector {
            Some(selector) => root
                .select(selector)
                .filter(|node| !skip_self || node.id() != root.id())
                .collect(),
            None => vec![root],
        };
        self.apply(&mut nodes);
        nodes
    }

    fn select_document<'a>(&self, document: &'a Html) -> Vec<ElementRef<'a>> {
        let Some(selector) = &self.selector else {
            return Vec::new();
        };
        let mut nodes: Vec<ElementRef<'a>> = document.select(selector).collect();
        self.apply(&mut nodes);
        nodes
    }

    /// 单个元素是否命中本匹配器（`selector` 为空时只看后缀过滤）。
    fn matches(&self, node: ElementRef<'_>) -> bool {
        if let Some(selector) = &self.selector
            && !selector.matches(&node)
        {
            return false;
        }
        let mut nodes = vec![node];
        self.apply(&mut nodes);
        !nodes.is_empty()
    }

    fn apply<'a>(&self, nodes: &mut Vec<ElementRef<'a>>) {
        for filter in &self.filters {
            match filter {
                Filter::Contains(text, own) => nodes.retain(|node| {
                    let value = if *own {
                        own_text(*node)
                    } else {
                        normalize_text(&node.text().collect::<String>())
                    };
                    value.to_lowercase().contains(&text.to_lowercase())
                }),
                Filter::Matches(pattern) => nodes.retain(|node| {
                    pattern.is_match(&normalize_text(&node.text().collect::<String>()))
                }),
                Filter::Eq(index) => {
                    let index = resolve_index(*index, nodes.len());
                    let picked = usize::try_from(index)
                        .ok()
                        .and_then(|index| nodes.get(index).copied());
                    nodes.clear();
                    nodes.extend(picked);
                }
                Filter::Lt(index) => {
                    let index = resolve_index(*index, nodes.len());
                    let keep = usize::try_from(index).unwrap_or(0).min(nodes.len());
                    nodes.truncate(keep);
                }
                Filter::Gt(index) => {
                    let index = resolve_index(*index, nodes.len());
                    let skip = usize::try_from(index).ok().map_or(nodes.len(), |index| {
                        index.saturating_add(1).min(nodes.len())
                    });
                    nodes.drain(..skip);
                }
                Filter::Not(inner) => nodes.retain(|node| !inner.matches(*node)),
                Filter::Has(inner) => {
                    nodes.retain(|node| !inner.select(*node, true).is_empty());
                }
            }
        }
    }
}

/// 负下标从末尾数起，与 Jsoup 一致。
fn resolve_index(index: i64, len: usize) -> i64 {
    if index < 0 {
        i64::try_from(len).unwrap_or(i64::MAX).saturating_add(index)
    } else {
        index
    }
}

/// `Element.text()` 的空白归一化。
fn normalize_text(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// 只取元素自身的文本节点（`:containsOwn`）。
fn own_text(node: ElementRef<'_>) -> String {
    let text = node
        .children()
        .filter_map(|child| match child.value() {
            HtmlNode::Text(text) => Some(text.text.as_ref()),
            _ => None,
        })
        .collect::<String>();
    normalize_text(&text)
}

/// 执行查询计划，返回 JSON 文本。
///
/// # Errors
/// HTML/plan 超限、plan 结构或选择器非法、命中行数超过 `maxRows`、输出超过 1 MiB。
pub fn query(source: &str, plan: &str) -> Result<String, crate::JsError> {
    if utf16_len(source) > MAX_INPUT {
        return Err(crate::JsError::new(
            "HTML input must be a string of at most 2097152 UTF-16 characters",
        ));
    }
    let queries = parse_plan(plan).map_err(crate::JsError::new)?;
    let document = Html::parse_document(source);
    let mut output = Map::new();
    for query in queries {
        let rows = run_query(&document, &query).map_err(crate::JsError::new)?;
        output.insert(query.name.clone(), Value::Array(rows));
    }
    let text = Value::Object(output).to_string();
    if utf16_len(&text) > MAX_OUTPUT {
        return Err(crate::JsError::new(
            "HTML query output exceeds 1048576 characters",
        ));
    }
    Ok(text)
}

fn run_query(document: &Html, query: &Query) -> Result<Vec<Value>, String> {
    let mut rows = Vec::new();
    for row in query.selector.select_document(document) {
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
        Some(selector) => selector.select(row, true),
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
    let selector = parse_matcher(string(options, "selector")?, true)?;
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
        .map(|_| string(options, "selector").and_then(|text| parse_matcher(text, false)))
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

fn parse_matcher(text: String, required: bool) -> Result<Matcher, String> {
    let mut rest = text;
    let mut filters = Vec::new();
    while let Some((head, name, argument)) = jsoup_suffix(&rest) {
        filters.push(parse_filter(&name, &argument)?);
        rest = head;
    }
    // 后缀是从选择器末尾往前识别的，恢复成书写顺序后再应用。
    filters.reverse();
    let selector = if rest.trim().is_empty() {
        if filters.is_empty() && !required {
            None
        } else {
            Some(parse_selector("*")?)
        }
    } else {
        Some(parse_selector(&rest)?)
    };
    Ok(Matcher { selector, filters })
}

fn parse_selector(text: &str) -> Result<Selector, String> {
    Selector::parse(text).map_err(|error| format!("Invalid HTML query selector: {error:?}"))
}

fn parse_filter(name: &str, argument: &str) -> Result<Filter, String> {
    match name {
        "contains" | "containsOwn" => {
            let text = unquote(argument);
            if text.is_empty() {
                return Err(format!("Invalid HTML query selector: :{name} needs text"));
            }
            Ok(Filter::Contains(text.to_owned(), name == "containsOwn"))
        }
        "matches" => Regex::new(unquote(argument))
            .map(Filter::Matches)
            .map_err(|error| format!("Invalid HTML query selector regex: {error}")),
        "eq" | "lt" | "gt" => {
            let index = argument
                .trim()
                .parse::<i64>()
                .map_err(|_| format!("Invalid HTML query selector: :{name} needs an integer"))?;
            Ok(match name {
                "eq" => Filter::Eq(index),
                "lt" => Filter::Lt(index),
                _ => Filter::Gt(index),
            })
        }
        "not" | "has" => {
            let inner = argument.trim();
            if inner.is_empty() {
                return Err(format!(
                    "Invalid HTML query selector: :{name} needs a selector"
                ));
            }
            let matcher = parse_matcher(inner.to_owned(), true)?;
            Ok(if name == "not" {
                Filter::Not(Box::new(matcher))
            } else {
                Filter::Has(Box::new(matcher))
            })
        }
        _ => Err(format!("Invalid HTML query selector: :{name}")),
    }
}

fn unquote(text: &str) -> &str {
    let text = text.trim();
    let bytes = text.as_bytes();
    if bytes.len() >= 2
        && ((bytes[0] == b'"' && bytes[bytes.len() - 1] == b'"')
            || (bytes[0] == b'\'' && bytes[bytes.len() - 1] == b'\''))
    {
        &text[1..text.len() - 1]
    } else {
        text
    }
}

/// 识别选择器末尾的 Jsoup 伪类，返回（剩余选择器、伪类名、参数）。
fn jsoup_suffix(text: &str) -> Option<(String, String, String)> {
    if !text.ends_with(')') {
        return None;
    }
    let mut stack = Vec::new();
    let mut quote = None;
    let mut escaped = false;
    let mut group = None;
    for (index, character) in text.char_indices() {
        if escaped {
            escaped = false;
            continue;
        }
        match character {
            '\\' => escaped = true,
            '\'' | '"' => {
                if quote == Some(character) {
                    quote = None;
                } else if quote.is_none() {
                    quote = Some(character);
                }
            }
            '(' if quote.is_none() => stack.push(index),
            ')' if quote.is_none() => {
                if let Some(open) = stack.pop() {
                    group = Some((open, index));
                }
            }
            _ => {}
        }
    }
    let (open, close) = group?;
    if close + 1 != text.len() {
        return None;
    }
    let head = &text[..open];
    let colon = head.rfind(':')?;
    let name = &head[colon + 1..];
    if !matches!(
        name,
        "contains" | "containsOwn" | "matches" | "eq" | "lt" | "gt" | "not" | "has"
    ) {
        return None;
    }
    Some((
        head[..colon].to_owned(),
        name.to_owned(),
        text[open + 1..close].trim().to_owned(),
    ))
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
    fn supports_jsoup_text_and_index_pseudo_classes() {
        let html = r#"<ul><li class="row"><a>A</a></li><li class="row"><a>B</a></li><li class="row"><a>C</a></li></ul>"#;
        let filtered =
            plan(r#""q":{"selector":".row:contains(b)","fields":{"text":{"selector":"a"}}}"#);
        let value: Value = serde_json::from_str(&query(html, &filtered).unwrap()).unwrap();
        assert_eq!(value["q"].as_array().unwrap().len(), 1);
        assert_eq!(value["q"][0]["text"], "B");

        let indexed = plan(
            r#""q":{"selector":".row:gt(0):eq(0)","fields":{"text":{"selector":"a"},"last":{"selector":"a:eq(-1)"}}}"#,
        );
        let value: Value = serde_json::from_str(&query(html, &indexed).unwrap()).unwrap();
        assert_eq!(value["q"].as_array().unwrap().len(), 1);
        assert_eq!(value["q"][0]["text"], "B");
        assert_eq!(value["q"][0]["last"], "B");

        let matched =
            plan(r#""q":{"selector":".row:matches(^[AC]$)","fields":{"text":{"selector":"a"}}}"#);
        let value: Value = serde_json::from_str(&query(html, &matched).unwrap()).unwrap();
        assert_eq!(value["q"].as_array().unwrap().len(), 2);
    }

    #[test]
    fn supports_contains_own_only() {
        let html = r#"<div class="box">outer<span>inner</span></div><div class="box">outer</div>"#;
        let plan = plan(r#""q":{"selector":".box:containsOwn(outer)","fields":{"text":{}}}"#);
        let value: Value = serde_json::from_str(&query(html, &plan).unwrap()).unwrap();
        assert_eq!(value["q"].as_array().unwrap().len(), 2);
    }

    #[test]
    fn supports_jsoup_pseudo_classes_inside_not_and_has() {
        let html = r#"<ul>
          <li class="row"><a>A</a><span>x</span></li>
          <li class="row"><a>B</a></li>
          <li class="row"><span>广告</span></li>
        </ul>"#;
        let not = plan(
            r#""q":{"selector":".row:not(:contains(广告))","fields":{"text":{"selector":"a"}}}"#,
        );
        let value: Value = serde_json::from_str(&query(html, &not).unwrap()).unwrap();
        assert_eq!(value["q"].as_array().unwrap().len(), 2);

        let has = plan(
            r#""q":{"selector":".row:has(span:contains(x))","fields":{"text":{"selector":"a"}}}"#,
        );
        let value: Value = serde_json::from_str(&query(html, &has).unwrap()).unwrap();
        assert_eq!(value["q"].as_array().unwrap().len(), 1);
        assert_eq!(value["q"][0]["text"], "A");

        let not_has = plan(r#""q":{"selector":".row:not(:has(a))","fields":{"text":{}}}"#);
        let value: Value = serde_json::from_str(&query(html, &not_has).unwrap()).unwrap();
        assert_eq!(value["q"].as_array().unwrap().len(), 1);
        assert_eq!(value["q"][0]["text"], "广告");

        let chained = plan(
            r#""q":{"selector":".row:not(:contains(广告)):has(span)","fields":{"text":{"selector":"a"}}}"#,
        );
        let value: Value = serde_json::from_str(&query(html, &chained).unwrap()).unwrap();
        assert_eq!(value["q"].as_array().unwrap().len(), 1);
        assert_eq!(value["q"][0]["text"], "A");

        assert!(query(html, &plan(r#""q":{"selector":".row:not()","fields":{}}"#)).is_err());
        assert!(
            query(
                html,
                &plan(r#""q":{"selector":".row:has()","fields":{"a":{}}}"#)
            )
            .is_err()
        );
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

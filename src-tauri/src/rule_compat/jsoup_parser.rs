#![allow(dead_code)]

/// JSOUP Default selector parser for Legado compatibility.
/// Parses Legado's custom selector syntax: `class.name.index@tag.name.index@text`
///
/// Supports:
/// - Position index (positive/negative): `tag.2`, `tag.-1`
/// - Exclusion prefix: `!class.excluded`
/// - Array slice: `[start:end:step]`
/// - Result combinators: `&&` (merge all), `||` (first non-empty), `%%` (alternate)

/// Parse a JSOUP Default selector and convert to equivalent CSS selector.
pub fn parse_jsoup_selector(input: &str) -> ParsedSelector {
    let trimmed = input.trim();

    // Check for combinators
    if trimmed.contains("&&") {
        let parts: Vec<String> = trimmed
            .split("&&")
            .map(|p| parse_single(p.trim()).css)
            .collect();
        return ParsedSelector {
            css: parts.join(", "),
            combinator: Some(Combinator::MergeAll),
            extraction: None,
        };
    }
    if trimmed.contains("||") {
        let parts: Vec<String> = trimmed
            .split("||")
            .map(|p| parse_single(p.trim()).css)
            .collect();
        return ParsedSelector {
            css: parts.first().cloned().unwrap_or_default(),
            combinator: Some(Combinator::FirstNonEmpty),
            extraction: None,
        };
    }
    if trimmed.contains("%%") {
        let parts: Vec<String> = trimmed
            .split("%%")
            .map(|p| parse_single(p.trim()).css)
            .collect();
        return ParsedSelector {
            css: parts.join(", "),
            combinator: Some(Combinator::Alternate),
            extraction: None,
        };
    }

    parse_single(trimmed)
}

#[derive(Debug, Clone)]
pub struct ParsedSelector {
    pub css: String,
    pub combinator: Option<Combinator>,
    pub extraction: Option<ExtractionTarget>,
}

#[derive(Debug, Clone)]
pub enum Combinator {
    MergeAll,
    FirstNonEmpty,
    Alternate,
}

#[derive(Debug, Clone)]
pub enum ExtractionTarget {
    Text,
    OwnText,
    Html,
    Attr(String),
}

fn parse_single(input: &str) -> ParsedSelector {
    let parts: Vec<&str> = input.split('@').collect();

    let mut css_segments = Vec::new();
    let mut extraction = None;

    for (i, part) in parts.iter().enumerate() {
        let part = part.trim();
        if part.is_empty() {
            continue;
        }

        // Last part might be an extraction target
        if i == parts.len() - 1 {
            match part.to_lowercase().as_str() {
                "text" => {
                    extraction = Some(ExtractionTarget::Text);
                    continue;
                }
                "owntext" => {
                    extraction = Some(ExtractionTarget::OwnText);
                    continue;
                }
                "html" | "innerhtml" => {
                    extraction = Some(ExtractionTarget::Html);
                    continue;
                }
                "href" | "src" | "content" | "title" | "alt" | "data-src" | "data-original" => {
                    extraction = Some(ExtractionTarget::Attr(part.to_string()));
                    continue;
                }
                _ => {}
            }
        }

        // Check for exclusion prefix
        let (exclude, segment): (bool, &str) = if let Some(rest) = part.strip_prefix('!') {
            (true, rest)
        } else {
            (false, part)
        };

        let css = convert_segment_to_css(segment);

        if exclude {
            css_segments.push(format!(":not({})", css));
        } else {
            css_segments.push(css);
        }
    }

    let css = if css_segments.is_empty() {
        input.to_string()
    } else {
        css_segments.join(" ")
    };

    ParsedSelector {
        css,
        combinator: None,
        extraction,
    }
}

fn convert_segment_to_css(segment: &str) -> String {
    // Handle array slice notation [start:end:step]
    if segment.contains('[') && segment.contains(':') {
        let base = segment.split('[').next().unwrap_or(segment);
        return convert_segment_to_css(base);
    }

    let dot_parts: Vec<&str> = segment.split('.').collect();

    if dot_parts.len() == 1 {
        return dot_parts[0].to_string();
    }

    let tag_or_class = dot_parts[0];
    let rest = &dot_parts[1..];

    // Check if last part is a numeric index
    let (selectors, index) = if let Some(last) = rest.last() {
        if let Ok(idx) = last.parse::<i32>() {
            (&rest[..rest.len() - 1], Some(idx))
        } else {
            (rest, None)
        }
    } else {
        (rest, None)
    };

    let mut css = if tag_or_class.chars().next().map(|c| c.is_uppercase()).unwrap_or(false) {
        // Looks like a tag name
        tag_or_class.to_lowercase()
    } else {
        // Treat as class name
        format!(".{}", tag_or_class)
    };

    for sel in selectors {
        if !sel.is_empty() {
            css.push_str(&format!(".{}", sel));
        }
    }

    if let Some(idx) = index {
        if idx >= 0 {
            css.push_str(&format!(":nth-of-type({})", idx + 1));
        } else {
            css.push_str(&format!(":nth-last-of-type({})", -idx));
        }
    }

    css
}

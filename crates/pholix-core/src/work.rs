//! 作品身份与同名合并：列表聚合、首页货架共用同一套「同一部作品」判定。
//!
//! 判重是严格的：片名归一化后相同，且年份兼容（都明确且不同就不是同一部）；
//! 元信息缺失（没年份、没海报）不算不同作品，合并时选数据更全的条目当主条目。

use crate::model::{Site, Vod};

/// 作品的一个来源：站点 + 该站的影片 id。
#[derive(Debug, Clone)]
pub struct SourceRef {
    pub site: Site,
    pub vod_id: String,
}

/// 片名归一化：全角转半角、去空白与常见标点、小写。
///
/// 只消除排版差异，不做模糊相似度：「流浪地球」与「流浪地球2」仍是两部作品。
#[must_use]
pub fn title_key(name: &str) -> String {
    let mut key = String::with_capacity(name.len());
    for ch in name.chars() {
        // 全角 ASCII（！..～）折成半角，其余字符保持原样。
        let ch = if ('\u{FF01}'..='\u{FF5E}').contains(&ch) {
            char::from_u32(ch as u32 - 0xFEE0).unwrap_or(ch)
        } else {
            ch
        };
        if ch.is_whitespace() || is_ignored_punctuation(ch) {
            continue;
        }
        for lower in ch.to_lowercase() {
            key.push(lower);
        }
    }
    key
}

fn is_ignored_punctuation(ch: char) -> bool {
    matches!(
        ch,
        '·' | '•'
            | '-'
            | '—'
            | '–'
            | '_'
            | ':'
            | '：'
            | ','
            | '，'
            | '.'
            | '。'
            | '!'
            | '！'
            | '?'
            | '？'
            | '\''
            | '‘'
            | '’'
            | '"'
            | '“'
            | '”'
            | '('
            | ')'
            | '（'
            | '）'
            | '['
            | ']'
            | '【'
            | '】'
            | '《'
            | '》'
            | '<'
            | '>'
            | '/'
            | '\\'
            | '|'
            | '、'
            | '~'
            | '～'
            | '&'
            | '＆'
            | '+'
            | '＋'
    )
}

/// 从 `vod_year` 里取 4 位年份（1900–2100）；取不到返回 `None`。
#[must_use]
pub fn year(vod: &Vod) -> Option<i32> {
    let digits: String = vod.vod_year.chars().filter(char::is_ascii_digit).collect();
    for start in 0..digits.len().saturating_sub(3) {
        if let Ok(value) = digits[start..start + 4].parse::<i32>()
            && (1900..=2100).contains(&value)
        {
            return Some(value);
        }
    }
    None
}

/// 年份兼容：任一方缺失视为兼容；双方都明确时要求相等。
#[must_use]
pub fn years_compatible(a: Option<i32>, b: Option<i32>) -> bool {
    match (a, b) {
        (Some(a), Some(b)) => a == b,
        _ => true,
    }
}

/// 是否同一部作品：片名归一化后相同，且年份兼容。
#[must_use]
pub fn same_work(a: &Vod, b: &Vod) -> bool {
    let a_key = title_key(&a.vod_name);
    let b_key = title_key(&b.vod_name);
    !a_key.is_empty() && a_key == b_key && years_compatible(year(a), year(b))
}

/// 元数据完整度打分：同名合并时数据更全的条目当主条目。
#[must_use]
pub fn completeness(vod: &Vod) -> u32 {
    let mut score = 0;
    for (value, weight) in [
        (&vod.vod_pic, 3),
        (&vod.vod_remarks, 2),
        (&vod.vod_year, 2),
        (&vod.vod_actor, 2),
        (&vod.vod_director, 1),
        (&vod.vod_area, 1),
        (&vod.vod_content, 1),
        (&vod.type_name, 1),
        (&vod.vod_play_from, 1),
        (&vod.vod_play_url, 2),
    ] {
        if !value.trim().is_empty() {
            score += weight;
        }
    }
    score
}

/// 用 `other` 补齐 `primary` 缺失的展示字段，不覆盖已有值。
pub fn fill_missing(primary: &mut Vod, other: &Vod) {
    for (target, source) in [
        (&mut primary.vod_pic, &other.vod_pic),
        (&mut primary.vod_remarks, &other.vod_remarks),
        (&mut primary.vod_year, &other.vod_year),
        (&mut primary.vod_actor, &other.vod_actor),
        (&mut primary.vod_director, &other.vod_director),
        (&mut primary.vod_area, &other.vod_area),
        (&mut primary.vod_content, &other.vod_content),
        (&mut primary.type_name, &other.type_name),
    ] {
        if target.trim().is_empty() {
            target.clone_from(source);
        }
    }
}

/// 合并同名条目：数据更全的一方当主条目，另一方补齐缺失字段。
///
/// 返回 `true` 表示主条目被替换（调用方要把来源站点换成 `other` 的站点，
/// 保证主条目的 `vod_id` 与来源站点仍然对应）。
pub fn merge_vod(primary: &mut Vod, other: &Vod) -> bool {
    if completeness(other) > completeness(primary) {
        let mut merged = other.clone();
        fill_missing(&mut merged, primary);
        *primary = merged;
        true
    } else {
        fill_missing(primary, other);
        false
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn vod(name: &str, year: &str) -> Vod {
        Vod {
            vod_id: name.to_owned(),
            vod_name: name.to_owned(),
            vod_year: year.to_owned(),
            ..Vod::default()
        }
    }

    #[test]
    fn title_key_normalizes_width_space_and_punctuation_only() {
        assert_eq!(title_key("  流浪地球 2："), "流浪地球2");
        assert_eq!(title_key("ＡＢＣ　（２０２４）"), "abc2024");
        assert_ne!(title_key("流浪地球"), title_key("流浪地球2"));
        assert_eq!(title_key("·"), "");
    }

    #[test]
    fn same_work_is_strict_on_year_but_tolerates_missing_metadata() {
        assert!(same_work(&vod("同名", "2024"), &vod(" 同名 ", "2024")));
        assert!(!same_work(&vod("同名", "2024"), &vod("同名", "2025")));
        assert!(
            same_work(&vod("同名", ""), &vod("同名", "2024")),
            "缺年份视为兼容"
        );
        assert!(
            !same_work(&vod("流浪地球", "2019"), &vod("流浪地球2", "2023")),
            "片名不同不合并"
        );
        assert_eq!(year(&vod("x", "2024-05-01")), Some(2024));
        assert_eq!(year(&vod("x", "未知")), None);
    }

    #[test]
    fn merge_prefers_the_more_complete_record_and_fills_gaps() {
        let mut sparse = Vod {
            vod_id: "a".to_owned(),
            vod_name: "同名".to_owned(),
            ..Vod::default()
        };
        let rich = Vod {
            vod_id: "b".to_owned(),
            vod_name: "同名".to_owned(),
            vod_pic: "https://example.test/p.jpg".to_owned(),
            vod_remarks: "HD".to_owned(),
            vod_year: "2024".to_owned(),
            ..Vod::default()
        };
        assert!(merge_vod(&mut sparse, &rich), "数据全的条目当主条目");
        assert_eq!(sparse.vod_id, "b");
        assert_eq!(sparse.vod_pic, "https://example.test/p.jpg");
        assert_eq!(sparse.vod_remarks, "HD");

        let mut primary = Vod {
            vod_id: "a".to_owned(),
            vod_name: "同名".to_owned(),
            vod_pic: "https://example.test/a.jpg".to_owned(),
            vod_year: "2024".to_owned(),
            ..Vod::default()
        };
        let other = Vod {
            vod_id: "b".to_owned(),
            vod_name: "同名".to_owned(),
            vod_remarks: "更新至 10 集".to_owned(),
            ..Vod::default()
        };
        assert!(!merge_vod(&mut primary, &other), "原主条目更全时保留");
        assert_eq!(primary.vod_id, "a");
        assert_eq!(primary.vod_remarks, "更新至 10 集", "缺失字段从对方补齐");
        assert_eq!(
            primary.vod_pic, "https://example.test/a.jpg",
            "已有字段不覆盖"
        );
    }
}

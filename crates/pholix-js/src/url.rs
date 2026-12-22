//! `joinUrl`：与 TV `UriUtil.resolve` 一致的 RFC 3986 相对地址解析。
//!
//! 逐段对照 ExoPlayer/`UriUtil` 的实现，保留其对 `//host`、`?query`、`#fragment`
//! 与点段（`.`/`..`）的处理；不依赖 `url` crate，避免对非法 base 的额外拒绝。

const SCHEME_COLON: usize = 0;
const PATH: usize = 1;
const QUERY: usize = 2;
const FRAGMENT: usize = 3;

struct Indices {
    values: [isize; 4],
}

impl Indices {
    fn get(&self, index: usize) -> isize {
        self.values[index]
    }

    fn path(&self) -> usize {
        usize::try_from(self.get(PATH)).unwrap_or(0)
    }

    fn query(&self) -> usize {
        usize::try_from(self.get(QUERY)).unwrap_or(0)
    }

    fn fragment(&self) -> usize {
        usize::try_from(self.get(FRAGMENT)).unwrap_or(0)
    }
}

/// 解析相对地址；`base`/`reference` 为 `None` 时按空串处理。
#[must_use]
pub fn resolve(base: Option<&str>, reference: Option<&str>) -> String {
    let base = base.unwrap_or("");
    let reference = reference.unwrap_or("");
    let mut uri = Vec::new();
    let reference_indices = indices(reference);
    if reference_indices.get(SCHEME_COLON) != -1 {
        uri.extend_from_slice(reference.as_bytes());
        let start = reference_indices.path();
        let limit = reference_indices.query();
        return remove_dot_segments(&mut uri, start, limit);
    }
    let base_indices = indices(base);
    if reference_indices.get(FRAGMENT) == 0 {
        uri.extend_from_slice(&base.as_bytes()[..base_indices.fragment()]);
        uri.extend_from_slice(reference.as_bytes());
        return into_string(uri);
    }
    if reference_indices.get(QUERY) == 0 {
        uri.extend_from_slice(&base.as_bytes()[..base_indices.query()]);
        uri.extend_from_slice(reference.as_bytes());
        return into_string(uri);
    }
    if reference_indices.get(PATH) != 0 {
        let base_limit = base_indices.get(SCHEME_COLON) + 1;
        let base_limit = usize::try_from(base_limit).unwrap_or(0);
        uri.extend_from_slice(&base.as_bytes()[..base_limit]);
        uri.extend_from_slice(reference.as_bytes());
        let start = base_limit + reference_indices.path();
        let limit = base_limit + reference_indices.query();
        return remove_dot_segments(&mut uri, start, limit);
    }
    let reference_bytes = reference.as_bytes();
    let path_index = reference_indices.path();
    if reference_bytes.get(path_index) == Some(&b'/') {
        let base_path = base_indices.path();
        uri.extend_from_slice(&base.as_bytes()[..base_path]);
        uri.extend_from_slice(reference_bytes);
        return remove_dot_segments(&mut uri, base_path, base_path + reference_indices.query());
    }
    if base_indices.get(SCHEME_COLON) + 2 < base_indices.get(PATH)
        && base_indices.get(PATH) == base_indices.get(QUERY)
    {
        let base_path = base_indices.path();
        uri.extend_from_slice(&base.as_bytes()[..base_path]);
        uri.push(b'/');
        uri.extend_from_slice(reference_bytes);
        return remove_dot_segments(
            &mut uri,
            base_path,
            base_path + reference_indices.query() + 1,
        );
    }
    let query = base_indices.query();
    let last_slash = base.as_bytes()[..query]
        .iter()
        .rposition(|byte| *byte == b'/');
    let base_limit = last_slash.map_or(base_indices.path(), |index| index + 1);
    uri.extend_from_slice(&base.as_bytes()[..base_limit]);
    uri.extend_from_slice(reference_bytes);
    remove_dot_segments(
        &mut uri,
        base_indices.path(),
        base_limit + reference_indices.query(),
    )
}

fn into_string(uri: Vec<u8>) -> String {
    String::from_utf8(uri).unwrap_or_default()
}

fn remove_dot_segments(uri: &mut Vec<u8>, offset: usize, limit: usize) -> String {
    if offset >= limit {
        return into_string(std::mem::take(uri));
    }
    let mut offset = offset;
    if uri[offset] == b'/' {
        offset += 1;
    }
    let mut limit = limit;
    let mut segment_start = offset;
    let mut i = offset;
    while i <= limit {
        let next_segment_start = if i == limit {
            i
        } else if uri[i] == b'/' {
            i + 1
        } else {
            i += 1;
            continue;
        };
        if i == segment_start + 1 && uri[segment_start] == b'.' {
            uri.drain(segment_start..next_segment_start);
            limit -= next_segment_start - segment_start;
            i = segment_start;
        } else if i == segment_start + 2
            && uri[segment_start] == b'.'
            && uri[segment_start + 1] == b'.'
        {
            let previous = if segment_start >= 2 {
                uri[..segment_start - 1]
                    .iter()
                    .rposition(|byte| *byte == b'/')
                    .map_or(0, |index| index + 1)
            } else {
                0
            };
            let remove_from = previous.max(offset);
            uri.drain(remove_from..next_segment_start);
            limit -= next_segment_start - remove_from;
            segment_start = previous;
            i = previous;
        } else {
            i += 1;
            segment_start = i;
        }
    }
    into_string(std::mem::take(uri))
}

fn indices(uri: &str) -> Indices {
    let mut values = [0_isize; 4];
    if uri.is_empty() {
        values[SCHEME_COLON] = -1;
        return Indices { values };
    }
    let length = uri.len();
    let fragment = uri.find('#').unwrap_or(length);
    let query = uri
        .find('?')
        .filter(|query| *query <= fragment)
        .unwrap_or(fragment);
    let scheme_limit = uri
        .find('/')
        .filter(|slash| *slash <= query)
        .unwrap_or(query);
    let scheme = uri
        .find(':')
        .filter(|colon| *colon <= scheme_limit)
        .map_or(-1, |colon| colon as isize);
    let bytes = uri.as_bytes();
    let has_authority = scheme + 2 < query as isize
        && length as isize > scheme + 2
        && bytes[(scheme + 1) as usize] == b'/'
        && bytes[(scheme + 2) as usize] == b'/';
    let path = if has_authority {
        let start = usize::try_from(scheme + 3).unwrap_or(0);
        uri[start..]
            .find('/')
            .map_or(query, |slash| start + slash)
            .min(query)
    } else {
        usize::try_from(scheme + 1).unwrap_or(0)
    };
    values[SCHEME_COLON] = scheme;
    values[PATH] = path as isize;
    values[QUERY] = query as isize;
    values[FRAGMENT] = fragment as isize;
    Indices { values }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, reason = "测试断言用 unwrap 失败即失败")]

    use super::*;

    fn join(base: &str, reference: &str) -> String {
        resolve(Some(base), Some(reference))
    }

    #[test]
    fn resolves_rfc3986_references() {
        let base = "http://a/b/c/d;p?q";
        for (reference, expected) in [
            ("g:h", "g:h"),
            ("g", "http://a/b/c/g"),
            ("./g", "http://a/b/c/g"),
            ("g/", "http://a/b/c/g/"),
            ("/g", "http://a/g"),
            ("//g", "http://g"),
            ("?y", "http://a/b/c/d;p?y"),
            ("g?y", "http://a/b/c/g?y"),
            ("#s", "http://a/b/c/d;p?q#s"),
            ("g#s", "http://a/b/c/g#s"),
            ("g?y#s", "http://a/b/c/g?y#s"),
            (";x", "http://a/b/c/;x"),
            ("g;x", "http://a/b/c/g;x"),
            ("g;x?y#s", "http://a/b/c/g;x?y#s"),
            ("", "http://a/b/c/d;p?q"),
            (".", "http://a/b/c/"),
            ("./", "http://a/b/c/"),
            ("..", "http://a/b/"),
            ("../", "http://a/b/"),
            ("../g", "http://a/b/g"),
            ("../..", "http://a/"),
            ("../../", "http://a/"),
            ("../../g", "http://a/g"),
            ("../../../g", "http://a/g"),
            ("../../../../g", "http://a/g"),
            ("/./g", "http://a/g"),
            ("/../g", "http://a/g"),
            ("g.", "http://a/b/c/g."),
            (".g", "http://a/b/c/.g"),
            ("g..", "http://a/b/c/g.."),
            ("..g", "http://a/b/c/..g"),
            ("./../g", "http://a/b/g"),
            ("./g/.", "http://a/b/c/g/"),
            ("g/./h", "http://a/b/c/g/h"),
            ("g/../h", "http://a/b/c/h"),
            ("g;x=1/./y", "http://a/b/c/g;x=1/y"),
            ("g;x=1/../y", "http://a/b/c/y"),
            ("g?y/./x", "http://a/b/c/g?y/./x"),
            ("g#s/../x", "http://a/b/c/g#s/../x"),
        ] {
            assert_eq!(join(base, reference), expected, "reference {reference:?}");
        }
    }

    #[test]
    fn resolves_without_scheme_or_base() {
        assert_eq!(resolve(None, Some("a/b")), "a/b");
        assert_eq!(resolve(Some("a/b"), Some("c")), "a/c");
        assert_eq!(resolve(Some("http://host"), Some("x")), "http://host/x");
        assert_eq!(resolve(Some("http://host/"), Some("x")), "http://host/x");
    }
}

//! 外部入口：http(s) 解析、播放串嗅探、分享与打开链接。
//!
//! 从 `app.rs` 拆出；对 `app` 内其它子模块经 `app.rs` 再导出可见。

use super::*;

/// 深链 `pholix://play?url=<编码地址>&title=<编码标题>`；也接受直接打开的 http(s) 地址。
pub(crate) fn parse_open_url(url: &str) -> Result<(String, String), String> {
    let url = url.trim();
    if playable_media_url(url) {
        return Ok((
            url.to_owned(),
            pholix_ui::t!("app.external_title").to_owned(),
        ));
    }
    let Some(rest) = url
        .get(.."pholix://".len())
        .filter(|prefix| prefix.eq_ignore_ascii_case("pholix://"))
        .map(|_| &url["pholix://".len()..])
    else {
        return Err(pholix_ui::t!("app.link_unsupported").to_owned());
    };
    let (action, query) = rest.split_once('?').unwrap_or((rest, ""));
    if !action.trim_end_matches('/').eq_ignore_ascii_case("play") {
        return Err(pholix_ui::t!("app.link_action_unsupported").to_owned());
    }
    let params = pholix_core::query::parse_query(query);
    let target = params.get("url").map_or("", |value| value.trim());
    if !playable_media_url(target) {
        return Err(pholix_ui::t!("app.link_missing_url").to_owned());
    }
    let title = params
        .get("title")
        .map_or("", |value| value.trim())
        .chars()
        .filter(|ch| !ch.is_control())
        .take(100)
        .collect::<String>();
    let title = if title.is_empty() {
        pholix_ui::t!("app.share_title").to_owned()
    } else {
        title
    };
    Ok((target.to_owned(), title))
}

/// 从分享文本里取出第一个 http(s) 地址，去掉尾随标点与引号。
pub(crate) fn sniff_play_url(text: &str) -> Option<String> {
    let lower = text.to_ascii_lowercase();
    let start = [lower.find("https://"), lower.find("http://")]
        .into_iter()
        .flatten()
        .min()?;
    let rest = &text[start..];
    let end = rest
        .find(|ch: char| {
            ch.is_whitespace()
                || matches!(
                    ch,
                    '"' | '\''
                        | '<'
                        | '>'
                        | '，'
                        | '。'
                        | '、'
                        | '；'
                        | '：'
                        | '！'
                        | '？'
                        | '）'
                        | '】'
                        | '」'
                )
        })
        .unwrap_or(rest.len());
    let candidate = rest[..end].trim_end_matches(|ch: char| {
        matches!(
            ch,
            ',' | '.'
                | ';'
                | ':'
                | '!'
                | '?'
                | ')'
                | ']'
                | '}'
                | '，'
                | '。'
                | '；'
                | '：'
                | '！'
                | '？'
                | '）'
                | '】'
                | '」'
        )
    });
    (candidate.len() > "https://".len()
        && candidate
            .split_once("://")
            .is_some_and(|(_, rest)| !rest.is_empty())
        && playable_media_url(candidate))
    .then(|| candidate.to_owned())
}

/// 系统把链接交给应用（`App::on_open_url`）：解析 `pholix://` 深链或 http(s) 地址并起播。
pub(crate) fn on_open_url(state: &mut AppState, url: &str, _tx: &mut Tx) {
    match parse_open_url(url) {
        Ok((target, title)) => {
            state.push_log(pholix_ui::tf!("log.deeplink", ("target", &target)));
            state.play_external(&target, &title);
        }
        Err(error) => state.set_error(pholix_ui::tf!("app.open_link_failed", ("error", &error))),
    }
}

/// 其他应用分享进来的内容（`App::on_share`）：取文本里的 http(s) 地址并起播。
pub(crate) fn on_share(state: &mut AppState, content: rune::SharedContent, _tx: &mut Tx) {
    let text = content.text.unwrap_or_default();
    let Some(url) = sniff_play_url(&text) else {
        if !content.files.is_empty() {
            state.set_error(pholix_ui::t!("app.share_files_unsupported"));
        } else {
            state.set_error(pholix_ui::t!("app.share_no_url"));
        }
        return;
    };
    let title = content
        .subject
        .map(|subject| {
            subject
                .chars()
                .filter(|ch| !ch.is_control())
                .take(100)
                .collect::<String>()
        })
        .filter(|subject| !subject.trim().is_empty())
        .unwrap_or_else(|| pholix_ui::t!("app.share_title").to_owned());
    state.push_log(pholix_ui::tf!("log.share", ("url", &url)));
    state.play_external(&url, &title);
}

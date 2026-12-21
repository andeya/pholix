//! TV `Vod.getFlags()` / `Flag.setEpisodes()` 的线路与剧集解析。

use crate::model::{Episode, Flag, Vod};

/// 从 `vod_play_from` / `vod_play_url` 生成线路；空线路或空 URL 跳过。
#[must_use]
pub fn flags(vod: &Vod) -> Vec<Flag> {
    let from: Vec<&str> = vod.vod_play_from.split("$$$").collect();
    let urls: Vec<&str> = vod.vod_play_url.split("$$$").collect();
    let mut flags = Vec::new();
    for (index, flag) in from.iter().enumerate() {
        let Some(url) = urls.get(index) else {
            break;
        };
        if flag.trim().is_empty() || url.is_empty() {
            continue;
        }
        let mut item = Flag {
            flag: flag.trim().to_owned(),
            ..Flag::default()
        };
        item.show = item.flag.clone();
        item.episodes = episodes(url);
        flags.push(item);
    }
    flags
}

/// `#` 分集，`$` 前是名字；无名时从 1 开始两位编号。
#[must_use]
pub fn episodes(urls: &str) -> Vec<Episode> {
    let mut episodes: Vec<Episode> = Vec::new();
    for (index, entry) in urls.split('#').enumerate() {
        let (name, url) = match entry.split_once('$') {
            Some((name, url)) => (name.trim(), url),
            None => ("", entry),
        };
        let name = if name.is_empty() {
            format!("{:02}", index + 1)
        } else {
            name.to_owned()
        };
        if url.is_empty() {
            continue;
        }
        let episode = Episode {
            number: number(&name),
            name,
            url: url.to_owned(),
            ..Episode::default()
        };
        if !episodes
            .iter()
            .any(|item| item.name == episode.name && item.url == episode.url)
        {
            episodes.push(episode);
        }
    }
    episodes
}

/// 从剧集名提取集数，近似 TV `Util.getNumber`：先去掉年份/清晰度噪声，再取首个数字。
fn number(name: &str) -> i32 {
    let cleaned = name
        .replace(['[', ']', '(', ')'], " ")
        .replace("2160p", " ")
        .replace("1080p", " ")
        .replace("720p", " ")
        .replace("480p", " ")
        .replace("4k", " ")
        .replace("h264", " ")
        .replace("h265", " ")
        .replace("x264", " ")
        .replace("x265", " ")
        .replace("mp4", " ");
    let digits: String = cleaned
        .chars()
        .skip_while(|ch| !ch.is_ascii_digit())
        .take_while(char::is_ascii_digit)
        .collect();
    if digits.is_empty() {
        return -1;
    }
    digits.parse().unwrap_or(-1)
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, reason = "测试断言用 unwrap 失败即失败")]

    use super::*;

    fn vod(from: &str, urls: &str) -> Vod {
        Vod {
            vod_play_from: from.to_owned(),
            vod_play_url: urls.to_owned(),
            ..Vod::default()
        }
    }

    #[test]
    fn splits_flags_and_episodes() {
        let flags = flags(&vod(
            "wex$$$m3u8",
            "第1集$https://a/1.m3u8#第2集$https://a/2.m3u8$$$https://b/1.m3u8",
        ));
        assert_eq!(flags.len(), 2);
        assert_eq!(flags[0].episodes.len(), 2);
        assert_eq!(flags[1].episodes[0].name, "01");
        assert_eq!(flags[0].episodes[1].url, "https://a/2.m3u8");
    }

    #[test]
    fn skips_empty_flags_and_duplicate_episodes() {
        let flags = flags(&vod("$$$b", "$$$x$u#x$u"));
        assert_eq!(flags.len(), 1);
        assert_eq!(flags[0].episodes.len(), 1);
        assert_eq!(flags[0].episodes[0].number, -1);
    }
}

//! TV leanback 搜索工具：`utils/PartUtil` 与 `utils/ZhuToPin`。
//!
//! `PartUtil::split` 从片名拆出搜索候选；`zhuyin_to_pinyin` 把注音转成拼音，
//! 供搜索建议拼接关键词。两者均为纯文本逻辑，不依赖 Android。

use std::collections::{HashMap, HashSet};
use std::sync::LazyLock;

/// TV `PartUtil.split`：按全角冒号、`第…季`、括号、空格或结尾年份拆出候选。
///
/// 结果保持插入顺序并去重：原片名始终在首位，其余候选 trim 后去掉空格后的
/// 第一段，空串忽略。
#[must_use]
pub fn split_parts(text: &str) -> Vec<String> {
    let raw: Vec<String> = if text.contains('：') {
        text.split('：').map(str::to_owned).collect()
    } else if text.contains('第') && text.contains('季') {
        extract_season(text)
    } else if text.contains('(') {
        vec![text.split('(').next().unwrap_or_default().to_owned()]
    } else if text.contains(' ') {
        text.split(' ').map(str::to_owned).collect()
    } else {
        extract_year(text)
    };
    let mut seen = HashSet::new();
    let mut items = Vec::new();
    let mut push = |value: String| {
        if seen.insert(value.clone()) {
            items.push(value);
        }
    };
    push(text.to_owned());
    for part in raw {
        let trimmed = part.trim();
        let first = if trimmed.contains(' ') {
            trimmed.split(' ').next().unwrap_or_default().trim()
        } else {
            trimmed
        };
        if !first.is_empty() {
            push(first.to_owned());
        }
    }
    items
}

fn extract_season(text: &str) -> Vec<String> {
    if let Some(index) = text.find('第') {
        let prefix = text[..index].trim();
        if !prefix.is_empty() {
            return vec![prefix.to_owned()];
        }
    }
    text.split('第')
        .filter(|part| !part.is_empty() && !part.contains('季'))
        .map(str::to_owned)
        .collect()
}

fn extract_year(text: &str) -> Vec<String> {
    let bytes = text.as_bytes();
    if bytes.len() >= 4 {
        let tail = &bytes[bytes.len() - 4..];
        if tail.iter().all(u8::is_ascii_digit) && (&tail[..2] == b"19" || &tail[..2] == b"20") {
            let prefix = text[..text.len() - 4].trim();
            if !prefix.is_empty() {
                return vec![prefix.to_owned()];
            }
        }
    }
    Vec::new()
}

static ZHUYIN: LazyLock<HashMap<&'static str, &'static str>> = LazyLock::new(|| {
    HashMap::from([
        ("ㄅ", "b"),
        ("ㄆ", "p"),
        ("ㄇ", "m"),
        ("ㄈ", "f"),
        ("ㄉ", "d"),
        ("ㄊ", "t"),
        ("ㄋ", "n"),
        ("ㄌ", "l"),
        ("ㄍ", "g"),
        ("ㄎ", "k"),
        ("ㄏ", "h"),
        ("ㄐ", "j"),
        ("ㄑ", "q"),
        ("ㄒ", "x"),
        ("ㄓ", "z"),
        ("ㄔ", "c"),
        ("ㄕ", "s"),
        ("ㄖ", "r"),
        ("ㄗ", "z"),
        ("ㄘ", "c"),
        ("ㄙ", "s"),
        ("ㄧ", "y"),
        ("ㄨ", "w"),
        ("ㄩ", "y"),
        ("ㄚ", "a"),
        ("ㄛ", "o"),
        ("ㄜ", "e"),
        ("ㄝ", "e"),
        ("ㄞ", "a"),
        ("ㄟ", "e"),
        ("ㄠ", "a"),
        ("ㄡ", "o"),
        ("ㄢ", "a"),
        ("ㄣ", "e"),
        ("ㄤ", "a"),
        ("ㄥ", "e"),
        ("ㄦ", "e"),
        ("ㄅㄚ", "ba"),
        ("ㄅㄛ", "bo"),
        ("ㄅㄞ", "bai"),
        ("ㄅㄟ", "bei"),
        ("ㄅㄠ", "bao"),
        ("ㄅㄢ", "ban"),
        ("ㄅㄣ", "ben"),
        ("ㄅㄤ", "bang"),
        ("ㄅㄥ", "beng"),
        ("ㄅㄧ", "bi"),
        ("ㄅㄧㄝ", "bie"),
        ("ㄅㄧㄠ", "biao"),
        ("ㄅㄧㄢ", "bian"),
        ("ㄅㄧㄣ", "bin"),
        ("ㄅㄧㄥ", "bing"),
        ("ㄅㄨ", "bu"),
        ("ㄆㄚ", "pa"),
        ("ㄆㄛ", "po"),
        ("ㄆㄞ", "pai"),
        ("ㄆㄟ", "pei"),
        ("ㄆㄠ", "pao"),
        ("ㄆㄡ", "pou"),
        ("ㄆㄢ", "pan"),
        ("ㄆㄣ", "pen"),
        ("ㄆㄤ", "pang"),
        ("ㄆㄥ", "peng"),
        ("ㄆㄧ", "pi"),
        ("ㄆㄧㄝ", "pie"),
        ("ㄆㄧㄠ", "piao"),
        ("ㄆㄧㄢ", "pian"),
        ("ㄆㄧㄣ", "pin"),
        ("ㄆㄧㄥ", "ping"),
        ("ㄆㄨ", "pu"),
        ("ㄇㄚ", "ma"),
        ("ㄇㄛ", "mo"),
        ("ㄇㄜ", "me"),
        ("ㄇㄞ", "mai"),
        ("ㄇㄟ", "mei"),
        ("ㄇㄠ", "mao"),
        ("ㄇㄡ", "mou"),
        ("ㄇㄢ", "man"),
        ("ㄇㄣ", "men"),
        ("ㄇㄤ", "mang"),
        ("ㄇㄥ", "meng"),
        ("ㄇㄧ", "mi"),
        ("ㄇㄧㄝ", "mie"),
        ("ㄇㄧㄠ", "miao"),
        ("ㄇㄧㄡ", "miu"),
        ("ㄇㄧㄢ", "mian"),
        ("ㄇㄧㄣ", "min"),
        ("ㄇㄧㄥ", "ming"),
        ("ㄇㄨ", "mu"),
        ("ㄈㄚ", "fa"),
        ("ㄈㄛ", "fo"),
        ("ㄈㄟ", "fei"),
        ("ㄈㄡ", "fou"),
        ("ㄈㄢ", "fan"),
        ("ㄈㄣ", "fen"),
        ("ㄈㄤ", "fang"),
        ("ㄈㄥ", "feng"),
        ("ㄈㄨ", "fu"),
        ("ㄉㄚ", "da"),
        ("ㄉㄜ", "de"),
        ("ㄉㄞ", "dai"),
        ("ㄉㄟ", "dei"),
        ("ㄉㄠ", "dao"),
        ("ㄉㄡ", "dou"),
        ("ㄉㄢ", "dan"),
        ("ㄉㄤ", "dang"),
        ("ㄉㄥ", "deng"),
        ("ㄉㄧ", "di"),
        ("ㄉㄧㄝ", "die"),
        ("ㄉㄧㄠ", "diao"),
        ("ㄉㄧㄡ", "diu"),
        ("ㄉㄧㄢ", "dian"),
        ("ㄉㄧㄥ", "ding"),
        ("ㄉㄨ", "du"),
        ("ㄉㄨㄛ", "duo"),
        ("ㄉㄨㄟ", "dui"),
        ("ㄉㄨㄢ", "duan"),
        ("ㄉㄨㄣ", "dun"),
        ("ㄉㄨㄥ", "dong"),
        ("ㄊㄚ", "ta"),
        ("ㄊㄜ", "te"),
        ("ㄊㄞ", "tai"),
        ("ㄊㄠ", "tao"),
        ("ㄊㄡ", "tou"),
        ("ㄊㄢ", "tan"),
        ("ㄊㄤ", "tang"),
        ("ㄊㄥ", "teng"),
        ("ㄊㄧ", "ti"),
        ("ㄊㄧㄝ", "tie"),
        ("ㄊㄧㄠ", "tiao"),
        ("ㄊㄧㄢ", "tian"),
        ("ㄊㄧㄥ", "ting"),
        ("ㄊㄨ", "tu"),
        ("ㄊㄨㄛ", "tuo"),
        ("ㄊㄨㄟ", "tui"),
        ("ㄊㄨㄢ", "tuan"),
        ("ㄊㄨㄣ", "tun"),
        ("ㄊㄨㄥ", "tong"),
        ("ㄋㄚ", "na"),
        ("ㄋㄜ", "ne"),
        ("ㄋㄞ", "nai"),
        ("ㄋㄟ", "nei"),
        ("ㄋㄠ", "nao"),
        ("ㄋㄡ", "nou"),
        ("ㄋㄢ", "nan"),
        ("ㄋㄣ", "nen"),
        ("ㄋㄤ", "nang"),
        ("ㄋㄥ", "neng"),
        ("ㄋㄧ", "ni"),
        ("ㄋㄧㄝ", "nie"),
        ("ㄋㄧㄠ", "niao"),
        ("ㄋㄧㄡ", "niu"),
        ("ㄋㄧㄢ", "nian"),
        ("ㄋㄧㄣ", "nin"),
        ("ㄋㄧㄤ", "niang"),
        ("ㄋㄧㄥ", "ning"),
        ("ㄋㄨ", "nu"),
        ("ㄋㄨㄛ", "nuo"),
        ("ㄋㄨㄢ", "nuan"),
        ("ㄋㄨㄥ", "nong"),
        ("ㄋㄩ", "nv"),
        ("ㄋㄩㄝ", "nve"),
        ("ㄌㄚ", "la"),
        ("ㄌㄛ", "lo"),
        ("ㄌㄜ", "le"),
        ("ㄌㄞ", "lai"),
        ("ㄌㄟ", "lei"),
        ("ㄌㄠ", "lao"),
        ("ㄌㄡ", "lou"),
        ("ㄌㄢ", "lan"),
        ("ㄌㄤ", "lang"),
        ("ㄌㄥ", "leng"),
        ("ㄌㄧ", "li"),
        ("ㄌㄧㄚ", "lia"),
        ("ㄌㄧㄝ", "lie"),
        ("ㄌㄧㄠ", "liao"),
        ("ㄌㄧㄡ", "liu"),
        ("ㄌㄧㄢ", "lian"),
        ("ㄌㄧㄣ", "lin"),
        ("ㄌㄧㄤ", "liang"),
        ("ㄌㄧㄥ", "ling"),
        ("ㄌㄨ", "lu"),
        ("ㄌㄨㄛ", "luo"),
        ("ㄌㄨㄢ", "luan"),
        ("ㄌㄨㄣ", "lun"),
        ("ㄌㄨㄥ", "long"),
        ("ㄌㄩ", "lv"),
        ("ㄌㄩㄝ", "lve"),
        ("ㄍㄚ", "ga"),
        ("ㄍㄜ", "ge"),
        ("ㄍㄞ", "gai"),
        ("ㄍㄟ", "gei"),
        ("ㄍㄠ", "gao"),
        ("ㄍㄡ", "gou"),
        ("ㄍㄢ", "gan"),
        ("ㄍㄣ", "gen"),
        ("ㄍㄤ", "gang"),
        ("ㄍㄥ", "geng"),
        ("ㄍㄨ", "gu"),
        ("ㄍㄨㄚ", "gua"),
        ("ㄍㄨㄛ", "guo"),
        ("ㄍㄨㄞ", "guai"),
        ("ㄍㄨㄟ", "gui"),
        ("ㄍㄨㄢ", "guan"),
        ("ㄍㄨㄣ", "gun"),
        ("ㄍㄨㄤ", "guang"),
        ("ㄍㄨㄥ", "gong"),
        ("ㄎㄚ", "ka"),
        ("ㄎㄜ", "ke"),
        ("ㄎㄞ", "kai"),
        ("ㄎㄠ", "kao"),
        ("ㄎㄡ", "kou"),
        ("ㄎㄢ", "kan"),
        ("ㄎㄣ", "ken"),
        ("ㄎㄤ", "kang"),
        ("ㄎㄥ", "keng"),
        ("ㄎㄨ", "ku"),
        ("ㄎㄨㄚ", "kua"),
        ("ㄎㄨㄛ", "kuo"),
        ("ㄎㄨㄞ", "kuai"),
        ("ㄎㄨㄟ", "kui"),
        ("ㄎㄨㄢ", "kuan"),
        ("ㄎㄨㄣ", "kun"),
        ("ㄎㄨㄤ", "kuang"),
        ("ㄎㄨㄥ", "kong"),
        ("ㄏㄚ", "ha"),
        ("ㄏㄜ", "he"),
        ("ㄏㄞ", "hai"),
        ("ㄏㄟ", "hei"),
        ("ㄏㄠ", "hao"),
        ("ㄏㄡ", "hou"),
        ("ㄏㄢ", "han"),
        ("ㄏㄣ", "hen"),
        ("ㄏㄤ", "hang"),
        ("ㄏㄥ", "heng"),
        ("ㄏㄨ", "hu"),
        ("ㄏㄨㄚ", "hua"),
        ("ㄏㄨㄛ", "huo"),
        ("ㄏㄨㄞ", "huai"),
        ("ㄏㄨㄟ", "hui"),
        ("ㄏㄨㄢ", "huan"),
        ("ㄏㄨㄣ", "hun"),
        ("ㄏㄨㄤ", "huang"),
        ("ㄏㄨㄥ", "hong"),
        ("ㄐㄧ", "ji"),
        ("ㄐㄧㄚ", "jia"),
        ("ㄐㄧㄝ", "jie"),
        ("ㄐㄧㄠ", "jiao"),
        ("ㄐㄧㄡ", "jiu"),
        ("ㄐㄧㄢ", "jian"),
        ("ㄐㄧㄣ", "jin"),
        ("ㄐㄧㄤ", "jiang"),
        ("ㄐㄧㄥ", "jing"),
        ("ㄐㄩ", "ju"),
        ("ㄐㄩㄝ", "jue"),
        ("ㄐㄩㄢ", "juan"),
        ("ㄐㄩㄣ", "jun"),
        ("ㄐㄩㄥ", "jiong"),
        ("ㄑㄧ", "qi"),
        ("ㄑㄧㄚ", "qia"),
        ("ㄑㄧㄝ", "qie"),
        ("ㄑㄧㄠ", "qiao"),
        ("ㄑㄧㄡ", "qiu"),
        ("ㄑㄧㄢ", "qian"),
        ("ㄑㄧㄣ", "qin"),
        ("ㄑㄧㄤ", "qiang"),
        ("ㄑㄧㄥ", "qing"),
        ("ㄑㄩ", "qu"),
        ("ㄑㄩㄝ", "que"),
        ("ㄑㄩㄢ", "quan"),
        ("ㄑㄩㄣ", "qun"),
        ("ㄑㄩㄥ", "qiong"),
        ("ㄒㄧ", "xi"),
        ("ㄒㄧㄚ", "xia"),
        ("ㄒㄧㄝ", "xie"),
        ("ㄒㄧㄠ", "xiao"),
        ("ㄒㄧㄡ", "xiu"),
        ("ㄒㄧㄢ", "xian"),
        ("ㄒㄧㄣ", "xin"),
        ("ㄒㄧㄤ", "xiang"),
        ("ㄒㄧㄥ", "xing"),
        ("ㄒㄩ", "xu"),
        ("ㄒㄩㄝ", "xue"),
        ("ㄒㄩㄢ", "xuan"),
        ("ㄒㄩㄣ", "xun"),
        ("ㄒㄩㄥ", "xiong"),
        ("ㄓㄚ", "zha"),
        ("ㄓㄜ", "zhe"),
        ("ㄓㄞ", "zhai"),
        ("ㄓㄟ", "zhei"),
        ("ㄓㄠ", "zhao"),
        ("ㄓㄡ", "zhou"),
        ("ㄓㄢ", "zhan"),
        ("ㄓㄣ", "zhen"),
        ("ㄓㄤ", "zhang"),
        ("ㄓㄥ", "zheng"),
        ("ㄓㄨ", "zhu"),
        ("ㄓㄨㄚ", "zhua"),
        ("ㄓㄨㄛ", "zhuo"),
        ("ㄓㄨㄞ", "zhuai"),
        ("ㄓㄨㄟ", "zhui"),
        ("ㄓㄨㄢ", "zhuan"),
        ("ㄓㄨㄣ", "zhun"),
        ("ㄓㄨㄤ", "zhuang"),
        ("ㄓㄨㄥ", "zhong"),
        ("ㄔㄚ", "cha"),
        ("ㄔㄜ", "che"),
        ("ㄔㄞ", "chai"),
        ("ㄔㄠ", "chao"),
        ("ㄔㄡ", "chou"),
        ("ㄔㄢ", "chan"),
        ("ㄔㄣ", "chen"),
        ("ㄔㄤ", "chang"),
        ("ㄔㄥ", "cheng"),
        ("ㄔㄨ", "chu"),
        ("ㄔㄨㄚ", "chua"),
        ("ㄔㄨㄛ", "chuo"),
        ("ㄔㄨㄞ", "chuai"),
        ("ㄔㄨㄟ", "chui"),
        ("ㄔㄨㄢ", "chuan"),
        ("ㄔㄨㄣ", "chun"),
        ("ㄔㄨㄤ", "chuang"),
        ("ㄔㄨㄥ", "chong"),
        ("ㄕㄚ", "sha"),
        ("ㄕㄜ", "she"),
        ("ㄕㄞ", "shai"),
        ("ㄕㄟ", "shei"),
        ("ㄕㄠ", "shao"),
        ("ㄕㄡ", "shou"),
        ("ㄕㄢ", "shan"),
        ("ㄕㄣ", "shen"),
        ("ㄕㄤ", "shang"),
        ("ㄕㄥ", "sheng"),
        ("ㄕㄨ", "shu"),
        ("ㄕㄨㄚ", "shua"),
        ("ㄕㄨㄛ", "shuo"),
        ("ㄕㄨㄞ", "shuai"),
        ("ㄕㄨㄟ", "shui"),
        ("ㄕㄨㄢ", "shuan"),
        ("ㄕㄨㄣ", "shun"),
        ("ㄕㄨㄤ", "shuang"),
        ("ㄖㄜ", "re"),
        ("ㄖㄠ", "rao"),
        ("ㄖㄡ", "rou"),
        ("ㄖㄢ", "ran"),
        ("ㄖㄣ", "ren"),
        ("ㄖㄤ", "rang"),
        ("ㄖㄥ", "reng"),
        ("ㄖㄨ", "ru"),
        ("ㄖㄨㄛ", "ruo"),
        ("ㄖㄨㄟ", "rui"),
        ("ㄖㄨㄢ", "ruan"),
        ("ㄖㄨㄣ", "run"),
        ("ㄖㄨㄥ", "rong"),
        ("ㄗㄚ", "za"),
        ("ㄗㄜ", "ze"),
        ("ㄗㄞ", "zai"),
        ("ㄗㄟ", "zei"),
        ("ㄗㄠ", "zao"),
        ("ㄗㄡ", "zou"),
        ("ㄗㄢ", "zan"),
        ("ㄗㄣ", "zen"),
        ("ㄗㄤ", "zang"),
        ("ㄗㄥ", "zeng"),
        ("ㄗㄨ", "zu"),
        ("ㄗㄨㄛ", "zuo"),
        ("ㄗㄨㄟ", "zui"),
        ("ㄗㄨㄢ", "zuan"),
        ("ㄗㄨㄣ", "zun"),
        ("ㄗㄨㄥ", "zong"),
        ("ㄘㄚ", "ca"),
        ("ㄘㄜ", "ce"),
        ("ㄘㄞ", "cai"),
        ("ㄘㄟ", "cei"),
        ("ㄘㄠ", "cao"),
        ("ㄘㄡ", "cou"),
        ("ㄘㄢ", "can"),
        ("ㄘㄣ", "cen"),
        ("ㄘㄤ", "cang"),
        ("ㄘㄥ", "ceng"),
        ("ㄘㄨ", "cu"),
        ("ㄘㄨㄛ", "cuo"),
        ("ㄘㄨㄟ", "cui"),
        ("ㄘㄨㄢ", "cuan"),
        ("ㄘㄨㄣ", "cun"),
        ("ㄘㄨㄥ", "cong"),
        ("ㄙㄚ", "sa"),
        ("ㄙㄜ", "se"),
        ("ㄙㄞ", "sai"),
        ("ㄙㄠ", "sao"),
        ("ㄙㄡ", "sou"),
        ("ㄙㄢ", "san"),
        ("ㄙㄣ", "sen"),
        ("ㄙㄤ", "sang"),
        ("ㄙㄥ", "seng"),
        ("ㄙㄨ", "su"),
        ("ㄙㄨㄛ", "suo"),
        ("ㄙㄨㄟ", "sui"),
        ("ㄙㄨㄢ", "suan"),
        ("ㄙㄨㄣ", "sun"),
        ("ㄙㄨㄥ", "song"),
        ("ㄧㄚ", "ya"),
        ("ㄧㄛ", "yo"),
        ("ㄧㄝ", "ye"),
        ("ㄧㄠ", "yao"),
        ("ㄧㄡ", "you"),
        ("ㄧㄢ", "yan"),
        ("ㄧㄣ", "yin"),
        ("ㄧㄤ", "yang"),
        ("ㄧㄥ", "ying"),
        ("ㄨㄚ", "wa"),
        ("ㄨㄛ", "wo"),
        ("ㄨㄞ", "wai"),
        ("ㄨㄟ", "wei"),
        ("ㄨㄢ", "wan"),
        ("ㄨㄣ", "wen"),
        ("ㄨㄤ", "wang"),
        ("ㄨㄥ", "weng"),
        ("ㄩㄝ", "yue"),
        ("ㄩㄢ", "yuan"),
        ("ㄩㄣ", "yun"),
        ("ㄩㄥ", "yong"),
    ])
});

/// TV `ZhuToPin.get`：按最长 3 个注音符号匹配转成拼音；未知字符原样保留。
#[must_use]
pub fn zhuyin_to_pinyin(text: &str) -> String {
    if text.is_empty() {
        return String::new();
    }
    let chars: Vec<char> = text.chars().collect();
    let mut result = String::with_capacity(text.len());
    let mut index = 0;
    while index < chars.len() {
        let mut matched = false;
        for len in (1..=3).rev() {
            if index + len > chars.len() {
                continue;
            }
            let sub: String = chars[index..index + len].iter().collect();
            if let Some(pinyin) = ZHUYIN.get(sub.as_str()) {
                result.push_str(pinyin);
                index += len;
                matched = true;
                break;
            }
        }
        if !matched {
            result.push(chars[index]);
            index += 1;
        }
    }
    result
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, reason = "测试断言用 unwrap 失败即失败")]

    use super::*;

    #[test]
    fn split_parts_handles_each_branch_and_dedups() {
        assert_eq!(
            split_parts("电影：第一季"),
            ["电影：第一季", "电影", "第一季"]
        );
        assert_eq!(
            split_parts("权力的游戏 第一季"),
            ["权力的游戏 第一季", "权力的游戏"]
        );
        assert_eq!(split_parts("剧名(2024)"), ["剧名(2024)", "剧名"]);
        assert_eq!(
            split_parts("hello world foo"),
            ["hello world foo", "hello", "world", "foo"]
        );
        assert_eq!(split_parts("电影2024"), ["电影2024", "电影"]);
        assert_eq!(split_parts("2024"), ["2024"]);
        assert_eq!(split_parts("第3集"), ["第3集"]);
        assert_eq!(split_parts("a：a：a"), ["a：a：a", "a"]);
        assert_eq!(split_parts(""), [""]);
    }

    #[test]
    fn zhuyin_uses_the_longest_match_and_keeps_unknown_chars() {
        assert_eq!(zhuyin_to_pinyin("ㄋㄧㄏㄠ"), "nihao");
        assert_eq!(zhuyin_to_pinyin("ㄋㄩ"), "nv");
        assert_eq!(zhuyin_to_pinyin("ㄓㄨㄤ"), "zhuang");
        assert_eq!(zhuyin_to_pinyin("Hello ㄅㄚ!"), "Hello ba!");
        assert_eq!(zhuyin_to_pinyin("ㄅ"), "b");
        assert_eq!(zhuyin_to_pinyin(""), "");
        assert_eq!(zhuyin_to_pinyin("abc"), "abc");
    }
}

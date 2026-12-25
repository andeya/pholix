//! 字幕字体：槽位、文件命名与本地读取。
//!
//! 从 `app.rs` 拆出；对 `app` 内其它子模块经 `app.rs` 再导出可见。

use super::*;

/// 外部字体槽位：字幕与弹幕各自独立选择。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum FontSlot {
    Subtitle,
    Danmaku,
}

impl FontSlot {
    pub(crate) fn label(self) -> &'static str {
        match self {
            Self::Subtitle => pholix_ui::t!("font.slot_subtitle"),
            Self::Danmaku => pholix_ui::t!("font.slot_danmaku"),
        }
    }
}

/// 文件名清洗：去掉路径分隔符、Windows 保留字符与控制字符；空则用 `fallback`。
pub(crate) fn sanitize_file_stem(text: &str, fallback: &str) -> String {
    let cleaned: String = text
        .chars()
        .filter(|ch| {
            !matches!(ch, '/' | '\\' | ':' | '*' | '?' | '"' | '<' | '>' | '|') && !ch.is_control()
        })
        .collect();
    let cleaned = cleaned.trim().trim_matches('.').trim();
    if cleaned.is_empty() {
        fallback.to_owned()
    } else {
        cleaned.to_owned()
    }
}

/// 导出字幕的默认文件名（不含扩展名）。
pub(crate) fn subtitle_export_stem(title: &str) -> String {
    sanitize_file_stem(title, "subtitle")
}

/// 字体扩展名是否受支持（TTF/OTF/TTC/OTC）。
pub(crate) fn is_font_file(name: &str) -> bool {
    let lower = name.to_ascii_lowercase();
    [".ttf", ".otf", ".ttc", ".otc"]
        .iter()
        .any(|ext| lower.ends_with(ext))
}

/// 落盘字体文件名：清洗主名、限制 48 字符，保留受支持的扩展名（未知按 `.ttf`）。
pub(crate) fn subtitle_font_file_name(name: &str) -> String {
    let name = name.rsplit(['/', '\\']).next().unwrap_or(name);
    let lower = name.to_ascii_lowercase();
    let extension = [".ttf", ".otf", ".ttc", ".otc"]
        .iter()
        .find(|ext| lower.ends_with(*ext))
        .copied()
        .unwrap_or(".ttf");
    let stem: String = name[..name.len() - extension.len()]
        .chars()
        .take(48)
        .collect();
    format!("{}{extension}", sanitize_file_stem(&stem, "font"))
}

/// 字幕字体目录：数据目录下的 `fonts/`。
#[cfg(not(target_arch = "wasm32"))]
pub(crate) fn subtitle_font_dir() -> Option<std::path::PathBuf> {
    catalog::data_dir().map(|dir| dir.join("fonts"))
}

#[cfg(target_arch = "wasm32")]
pub(crate) fn subtitle_font_dir() -> Option<std::path::PathBuf> {
    None
}

/// 读取已保存的字幕字体字节；未设置、文件缺失或超限时返回 `None`。
#[cfg(not(target_arch = "wasm32"))]
pub(crate) fn load_subtitle_font(file: &str) -> Option<Vec<u8>> {
    read_subtitle_font(&subtitle_font_dir()?, file)
}

#[cfg(target_arch = "wasm32")]
pub(crate) fn load_subtitle_font(_file: &str) -> Option<Vec<u8>> {
    None
}

/// 从指定目录读取字体文件；文件名必须是受支持的字体扩展名。
#[cfg(not(target_arch = "wasm32"))]
pub(crate) fn read_subtitle_font(dir: &std::path::Path, file: &str) -> Option<Vec<u8>> {
    let file = file.trim();
    if file.is_empty() || !is_font_file(file) {
        return None;
    }
    let path = dir.join(file);
    let meta = std::fs::metadata(&path).ok()?;
    if !meta.is_file() || meta.len() == 0 || meta.len() > MAX_SUBTITLE_FONT_BYTES as u64 {
        return None;
    }
    std::fs::read(path).ok()
}

/// 把字体字节写入 `dir` 下的 `file`（覆盖同名）。
pub(crate) fn save_subtitle_font(
    dir: Option<&std::path::Path>,
    file: &str,
    bytes: &[u8],
) -> Result<(), String> {
    #[cfg(not(target_arch = "wasm32"))]
    {
        let dir = dir.ok_or_else(|| pholix_ui::t!("font.err_no_data_dir").to_owned())?;
        std::fs::create_dir_all(dir).map_err(|error| error.to_string())?;
        std::fs::write(dir.join(file), bytes).map_err(|error| error.to_string())
    }
    #[cfg(target_arch = "wasm32")]
    {
        let _ = (dir, file, bytes);
        Err(pholix_ui::t!("font.err_save_unsupported").to_owned())
    }
}

/// 解析本地字幕文件：按扩展名选格式，BOM/UTF-8/GBK 解码。
pub(crate) fn local_subtitle(
    name: &str,
    bytes: &[u8],
) -> Result<Vec<pholix_subtitle::Cue>, String> {
    let format = pholix_subtitle::Format::detect(name)
        .ok_or_else(|| pholix_ui::t!("subtitle.err_format").to_owned())?;
    if bytes.len() > MAX_LOCAL_SUBTITLE_BYTES {
        return Err(pholix_ui::t!("subtitle.err_too_large").to_owned());
    }
    let cues = pholix_subtitle::parse(&pholix_subtitle::decode(bytes), format)
        .map_err(|error| error.to_string())?;
    if cues.is_empty() {
        return Err(pholix_ui::t!("subtitle.err_empty").to_owned());
    }
    Ok(cues)
}

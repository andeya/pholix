//! TV `Ocr.java` 的纯 Rust 实现：`ocrs` + `rten` 模型。
//!
//! 模型按语种分目录存放（`<data>/ocr` 为拉丁语，`<data>/ocr/{chinese,japanese,korean}`、
//! 为 CJK/韩语）：每目录需要 `text-detection.rten` 与
//! `text-recognition.rten`。CJK 识别要求模型自带的字母表与语种匹配，本项目不内置模型，
//! 缺模型时服务端保持 503 `ocr_module_missing`。

use std::collections::BTreeMap;
use std::fmt;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use ocrs::{ImageSource, OcrEngine, OcrEngineParams};

/// 检测模型文件名（ocrs-models 的 `text-detection.rten`）。
pub const DETECTION_MODEL: &str = "text-detection.rten";
/// 识别模型文件名（ocrs-models 的 `text-recognition.rten`）。
pub const RECOGNITION_MODEL: &str = "text-recognition.rten";

/// `/ocr?model=` 的取值。
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Model {
    Latin,
    Chinese,
    Japanese,
    Korean,
    Auto,
}

impl Model {
    /// 解析查询参数；未知值返回 `None`。
    #[must_use]
    pub fn from_query(value: &str) -> Option<Self> {
        match value.trim().to_ascii_lowercase().as_str() {
            "latin" => Some(Self::Latin),
            "chinese" => Some(Self::Chinese),
            "japanese" => Some(Self::Japanese),
            "korean" => Some(Self::Korean),
            "auto" => Some(Self::Auto),
            _ => None,
        }
    }

    /// 查询参数名。
    #[must_use]
    pub fn name(self) -> &'static str {
        match self {
            Self::Latin => "latin",
            Self::Chinese => "chinese",
            Self::Japanese => "japanese",
            Self::Korean => "korean",
            Self::Auto => "auto",
        }
    }

    /// 除 `Auto` 之外的语种目录名；`Auto` 没有独立目录。
    fn language(self) -> Option<&'static str> {
        match self {
            Self::Latin => Some(""),
            Self::Chinese => Some("chinese"),
            Self::Japanese => Some("japanese"),
            Self::Korean => Some("korean"),
            Self::Auto => None,
        }
    }
}

/// 识别错误。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum OcrError {
    /// 模型文件缺失。
    MissingModels,
    /// 模型文件读不出来或无法载入。
    Model(String),
    /// 图片解码失败。
    Decode(String),
    /// 识别过程失败。
    Recognize(String),
}

impl fmt::Display for OcrError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::MissingModels => f.write_str("OCR 模型缺失"),
            Self::Model(message) => write!(f, "OCR 模型不可用：{message}"),
            Self::Decode(message) => write!(f, "图片解码失败：{message}"),
            Self::Recognize(message) => write!(f, "文字识别失败：{message}"),
        }
    }
}

impl std::error::Error for OcrError {}

/// 模型根目录：`<data>/ocr`。
#[must_use]
pub fn models_dir(data_dir: &Path) -> PathBuf {
    data_dir.join("ocr")
}

fn model_dir(root: &Path, model: Model) -> PathBuf {
    match model.language() {
        Some("") => root.to_owned(),
        Some(language) => root.join(language),
        None => root.to_owned(),
    }
}

/// 某个语种的模型是否齐全。
#[must_use]
pub fn installed(root: &Path, model: Model) -> bool {
    model != Model::Auto && {
        let dir = model_dir(root, model);
        dir.join(DETECTION_MODEL).is_file() && dir.join(RECOGNITION_MODEL).is_file()
    }
}

/// 已安装的语种（不含 `Auto`），按语种顺序。
#[must_use]
pub fn available(root: &Path) -> Vec<Model> {
    [Model::Latin, Model::Chinese, Model::Japanese, Model::Korean]
        .into_iter()
        .filter(|model| installed(root, *model))
        .collect()
}

/// 已载入模型的识别引擎；每个语种首次使用时才解析 `rten` 模型。
pub struct Engine {
    root: PathBuf,
    engines: Mutex<BTreeMap<Model, Arc<OcrEngine>>>,
}

impl fmt::Debug for Engine {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Engine").field("root", &self.root).finish()
    }
}

impl Engine {
    /// 绑定模型根目录；不解析模型（解析推迟到首次识别）。
    #[must_use]
    pub fn new(root: impl Into<PathBuf>) -> Self {
        Self {
            root: root.into(),
            engines: Mutex::new(BTreeMap::new()),
        }
    }

    /// 模型根目录。
    #[must_use]
    pub fn root(&self) -> &Path {
        &self.root
    }

    /// 已安装的语种。
    #[must_use]
    pub fn installed(&self) -> Vec<Model> {
        available(&self.root)
    }

    /// 识别 `bytes`（png/jpeg/bmp）里的文字，按行拼接。
    ///
    /// # Errors
    /// 模型缺失、模型载入失败、图片解码失败或识别失败。
    pub fn recognize(&self, bytes: &[u8], model: Model) -> Result<String, OcrError> {
        let engine = self.engine(self.resolve(model)?)?;
        let image = image::load_from_memory(bytes)
            .map_err(|error| OcrError::Decode(error.to_string()))?
            .into_rgb8();
        let source = ImageSource::from_bytes(image.as_raw(), image.dimensions())
            .map_err(|error| OcrError::Decode(error.to_string()))?;
        let input = engine
            .prepare_input(source)
            .map_err(|error| OcrError::Decode(error.to_string()))?;
        engine
            .get_text(&input)
            .map_err(|error| OcrError::Recognize(error.to_string()))
    }

    /// `Auto` 取第一个已安装语种；都没装时报缺失。
    fn resolve(&self, model: Model) -> Result<Model, OcrError> {
        if model != Model::Auto {
            return if installed(&self.root, model) {
                Ok(model)
            } else {
                Err(OcrError::MissingModels)
            };
        }
        available(&self.root)
            .first()
            .copied()
            .ok_or(OcrError::MissingModels)
    }

    fn engine(&self, model: Model) -> Result<Arc<OcrEngine>, OcrError> {
        if let Some(engine) = self
            .engines
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .get(&model)
        {
            return Ok(Arc::clone(engine));
        }
        let dir = model_dir(&self.root, model);
        let detection = std::fs::read(dir.join(DETECTION_MODEL))
            .map_err(|error| OcrError::Model(error.to_string()))?;
        let recognition = std::fs::read(dir.join(RECOGNITION_MODEL))
            .map_err(|error| OcrError::Model(error.to_string()))?;
        let detection_model =
            rten::Model::load(detection).map_err(|error| OcrError::Model(error.to_string()))?;
        let recognition_model =
            rten::Model::load(recognition).map_err(|error| OcrError::Model(error.to_string()))?;
        let engine = OcrEngine::new(OcrEngineParams {
            detection_model: Some(detection_model),
            recognition_model: Some(recognition_model),
            ..OcrEngineParams::default()
        })
        .map_err(|error| OcrError::Model(error.to_string()))?;
        let engine = Arc::new(engine);
        self.engines
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .insert(model, Arc::clone(&engine));
        Ok(engine)
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, reason = "测试断言用 unwrap 失败即失败")]

    use super::*;

    fn temp_root(tag: &str) -> PathBuf {
        let root = std::env::temp_dir().join(format!("pholix-ocr-{tag}-{}", std::process::id()));
        std::fs::create_dir_all(&root).unwrap();
        root
    }

    #[test]
    fn query_parses_known_models() {
        assert_eq!(Model::from_query("latin"), Some(Model::Latin));
        assert_eq!(Model::from_query(" CHINESE "), Some(Model::Chinese));
        assert_eq!(Model::from_query("auto"), Some(Model::Auto));
        assert_eq!(Model::from_query("korean"), Some(Model::Korean));
        assert_eq!(Model::from_query("klingon"), None);
        assert_eq!(Model::Latin.name(), "latin");
        assert_eq!(Model::Korean.name(), "korean");
    }

    #[test]
    fn availability_follows_model_files() {
        let root = temp_root("available");
        assert!(!installed(&root, Model::Latin));
        assert_eq!(available(&root), Vec::new());
        std::fs::write(root.join(DETECTION_MODEL), b"x").unwrap();
        std::fs::write(root.join(RECOGNITION_MODEL), b"x").unwrap();
        assert!(installed(&root, Model::Latin));
        assert!(!installed(&root, Model::Auto));
        assert_eq!(available(&root), vec![Model::Latin]);
        std::fs::create_dir_all(root.join("chinese")).unwrap();
        std::fs::write(root.join("chinese").join(DETECTION_MODEL), b"x").unwrap();
        std::fs::write(root.join("chinese").join(RECOGNITION_MODEL), b"x").unwrap();
        assert_eq!(available(&root), vec![Model::Latin, Model::Chinese]);
        std::fs::create_dir_all(root.join("korean")).unwrap();
        std::fs::write(root.join("korean").join(DETECTION_MODEL), b"x").unwrap();
        std::fs::write(root.join("korean").join(RECOGNITION_MODEL), b"x").unwrap();
        assert!(installed(&root, Model::Korean), "韩语模型走 korean 子目录");
        assert_eq!(
            available(&root),
            vec![Model::Latin, Model::Chinese, Model::Korean]
        );
        std::fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn recognize_reports_missing_models() {
        let root = temp_root("missing");
        let engine = Engine::new(&root);
        assert_eq!(
            engine.recognize(b"not an image", Model::Latin),
            Err(OcrError::MissingModels)
        );
        assert_eq!(
            engine.recognize(b"not an image", Model::Auto),
            Err(OcrError::MissingModels)
        );
        std::fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn recognize_reports_broken_models() {
        let root = temp_root("broken");
        std::fs::write(root.join(DETECTION_MODEL), b"broken").unwrap();
        std::fs::write(root.join(RECOGNITION_MODEL), b"broken").unwrap();
        let engine = Engine::new(&root);
        assert!(matches!(
            engine.recognize(b"not an image", Model::Latin),
            Err(OcrError::Model(_))
        ));
        std::fs::remove_dir_all(&root).unwrap();
    }
}

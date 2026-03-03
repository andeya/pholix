use serde::Serialize;

#[derive(Debug, thiserror::Error)]
pub enum AppError {
    #[error("Network error: {0}")]
    Network(String),

    #[error("Anti-crawl detected: {0}")]
    AntiCrawl(String),

    #[error("Parse error: {0}")]
    Parse(String),

    #[error("Storage error: {0}")]
    Storage(String),

    #[error("Script error: {0}")]
    Script(String),

    #[error("Rule error: {0}")]
    Rule(String),

    #[error("Authentication cancelled by user")]
    AuthCancelled,

    #[error("Timeout: {0}")]
    Timeout(String),

    #[error("WebView error: {0}")]
    WebView(String),

    #[error("IO error: {0}")]
    Io(String),

    #[error("Not found: {0}")]
    NotFound(String),

    #[error("Invalid input: {0}")]
    InvalidInput(String),

    #[error("WebDAV error: {0}")]
    WebDav(String),

    #[error("Internal error: {0}")]
    Internal(String),
}

#[derive(Debug, Serialize)]
struct ErrorPayload {
    kind: &'static str,
    message: String,
}

impl Serialize for AppError {
    fn serialize<S>(&self, serializer: S) -> Result<S::Ok, S::Error>
    where
        S: serde::Serializer,
    {
        let payload = ErrorPayload {
            kind: self.kind(),
            message: self.to_string(),
        };
        payload.serialize(serializer)
    }
}

impl AppError {
    pub fn kind(&self) -> &'static str {
        match self {
            Self::Network(_) => "network",
            Self::AntiCrawl(_) => "anti_crawl",
            Self::Parse(_) => "parse",
            Self::Storage(_) => "storage",
            Self::Script(_) => "script",
            Self::Rule(_) => "rule",
            Self::AuthCancelled => "auth_cancelled",
            Self::Timeout(_) => "timeout",
            Self::WebView(_) => "webview",
            Self::Io(_) => "io",
            Self::NotFound(_) => "not_found",
            Self::InvalidInput(_) => "invalid_input",
            Self::WebDav(_) => "webdav",
            Self::Internal(_) => "internal",
        }
    }
}

impl From<reqwest::Error> for AppError {
    fn from(e: reqwest::Error) -> Self {
        if e.is_timeout() {
            Self::Timeout(e.to_string())
        } else if e.is_connect() {
            Self::Network(format!("Connection failed: {e}"))
        } else {
            Self::Network(e.to_string())
        }
    }
}

impl From<sqlx::Error> for AppError {
    fn from(e: sqlx::Error) -> Self {
        Self::Storage(e.to_string())
    }
}

impl From<serde_json::Error> for AppError {
    fn from(e: serde_json::Error) -> Self {
        Self::Parse(e.to_string())
    }
}

impl From<std::io::Error> for AppError {
    fn from(e: std::io::Error) -> Self {
        Self::Io(e.to_string())
    }
}

impl From<anyhow::Error> for AppError {
    fn from(e: anyhow::Error) -> Self {
        Self::Internal(e.to_string())
    }
}

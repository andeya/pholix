use std::path::{Path, PathBuf};

use tokio::fs;
use tracing::{debug, warn};

use crate::error::AppError;

pub struct SpiderCache {
    cache_dir: PathBuf,
}

impl SpiderCache {
    pub fn new(app_data_dir: &Path) -> Self {
        Self {
            cache_dir: app_data_dir.join("spider_cache"),
        }
    }

    pub async fn ensure_dir(&self) -> Result<(), AppError> {
        fs::create_dir_all(&self.cache_dir)
            .await
            .map_err(|e| AppError::Io(format!("Failed to create spider cache dir: {}", e)))
    }

    fn url_to_filename(url: &str) -> String {
        use std::collections::hash_map::DefaultHasher;
        use std::hash::{Hash, Hasher};
        let mut hasher = DefaultHasher::new();
        url.hash(&mut hasher);
        format!("{:016x}.js", hasher.finish())
    }

    pub fn cache_path(&self, url: &str) -> PathBuf {
        self.cache_dir.join(Self::url_to_filename(url))
    }

    pub async fn get(&self, url: &str) -> Option<String> {
        let path = self.cache_path(url);
        match fs::read_to_string(&path).await {
            Ok(content) if !content.is_empty() => {
                debug!(url, "Spider JS loaded from cache");
                Some(content)
            }
            _ => None,
        }
    }

    pub async fn put(&self, url: &str, content: &str) -> Result<PathBuf, AppError> {
        self.ensure_dir().await?;
        let path = self.cache_path(url);
        fs::write(&path, content)
            .await
            .map_err(|e| AppError::Io(format!("Failed to cache spider JS: {}", e)))?;
        debug!(url, path = %path.display(), "Spider JS cached");
        Ok(path)
    }

    pub async fn download_and_cache(
        &self,
        url: &str,
        client: &reqwest::Client,
    ) -> Result<String, AppError> {
        if let Some(cached) = self.get(url).await {
            return Ok(cached);
        }

        debug!(url, "Downloading Spider JS file");
        let resp = client
            .get(url)
            .header(
                "User-Agent",
                "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36",
            )
            .timeout(std::time::Duration::from_secs(30))
            .send()
            .await
            .map_err(|e| AppError::Network(format!("Failed to download spider JS: {}", e)))?;

        if !resp.status().is_success() {
            return Err(AppError::Network(format!(
                "Spider JS download failed: HTTP {}",
                resp.status()
            )));
        }

        let bytes = resp
            .bytes()
            .await
            .map_err(|e| AppError::Network(format!("Failed to read spider JS body: {}", e)))?;

        if bytes.len() >= 4
            && bytes[0] == b'P'
            && bytes[1] == b'K'
            && bytes[2] == 3
            && bytes[3] == 4
        {
            return Err(AppError::Parse(format!(
                "URL points to a JAR/ZIP file, not JavaScript. \
                 This source should use a JAR spider runtime. URL: {}",
                url
            )));
        }

        let content = String::from_utf8(bytes.to_vec()).map_err(|_| {
            AppError::Parse(format!(
                "Spider JS file contains invalid UTF-8 (binary file?). URL: {}",
                url
            ))
        })?;

        if content.trim().is_empty() {
            return Err(AppError::Parse("Spider JS file is empty".into()));
        }

        self.put(url, &content).await?;
        Ok(content)
    }

    pub async fn remove(&self, url: &str) -> Result<(), AppError> {
        let path = self.cache_path(url);
        if path.exists() {
            fs::remove_file(&path)
                .await
                .map_err(|e| AppError::Io(format!("Failed to remove cached spider JS: {}", e)))?;
        }
        Ok(())
    }

    pub async fn clear(&self) -> Result<usize, AppError> {
        if !self.cache_dir.exists() {
            return Ok(0);
        }
        let mut count = 0;
        let mut entries = fs::read_dir(&self.cache_dir)
            .await
            .map_err(|e| AppError::Io(format!("Failed to read spider cache dir: {}", e)))?;
        while let Ok(Some(entry)) = entries.next_entry().await {
            let path = entry.path();
            if path.extension().and_then(|e| e.to_str()) == Some("js") {
                if fs::remove_file(&path).await.is_ok() {
                    count += 1;
                }
            }
        }
        warn!(count, "Spider cache cleared");
        Ok(count)
    }
}

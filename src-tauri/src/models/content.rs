use serde::{Deserialize, Serialize};

/// Unified content item returned by rule pipeline.
/// All content types share these common fields.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ContentItem {
    pub id: String,
    pub title: String,
    pub cover: Option<String>,
    pub url: String,
    pub source_id: String,
    pub author: Option<String>,
    pub description: Option<String>,
    pub category: Option<String>,
    pub updated_at: Option<String>,
    pub meta: ContentMeta,
}

/// Type-specific metadata variants.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "type")]
pub enum ContentMeta {
    Novel {
        word_count: Option<u64>,
        status: Option<String>,
        last_chapter: Option<String>,
    },
    Video {
        #[serde(default)]
        duration: Option<u32>,
        year: Option<String>,
        area: Option<String>,
        director: Option<String>,
        actor: Option<String>,
        episode_count: Option<u32>,
        rating: Option<f32>,
    },
    Comic {
        status: Option<String>,
        chapter_count: Option<u32>,
        #[serde(default)]
        is_color: Option<bool>,
        #[serde(default)]
        reading_direction: Option<String>,
        #[serde(default)]
        last_chapter: Option<String>,
    },
    Article {
        site_name: Option<String>,
        publish_date: Option<String>,
        word_count: Option<u64>,
    },
    Music {
        artist: Option<String>,
        album: Option<String>,
        duration: Option<u32>,
        track_count: Option<u32>,
    },
}

/// Extended detail with chapter/episode/image/track lists.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ContentDetail {
    #[serde(flatten)]
    pub item: ContentItem,
    pub chapters: Option<Vec<Chapter>>,
    pub episodes: Option<Vec<EpisodeGroup>>,
    pub images: Option<Vec<ImagePage>>,
    pub tracks: Option<Vec<Track>>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Chapter {
    pub title: String,
    pub url: String,
    pub index: u32,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct EpisodeGroup {
    pub source_name: String,
    pub episodes: Vec<Episode>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Episode {
    pub title: String,
    pub url: String,
    pub index: u32,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ImagePage {
    pub url: String,
    pub index: u32,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Track {
    pub title: String,
    pub url: String,
    pub artist: Option<String>,
    pub duration: Option<u32>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Category {
    pub id: String,
    pub name: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PlayInfo {
    pub url: String,
    pub headers: Option<std::collections::HashMap<String, String>>,
    pub parse_required: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ChapterContent {
    pub title: String,
    pub content: String,
    pub prev_url: Option<String>,
    pub next_url: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ArticleContent {
    pub title: String,
    pub content_html: String,
    pub text: String,
    pub site_name: Option<String>,
    pub publish_date: Option<String>,
    pub word_count: u64,
}

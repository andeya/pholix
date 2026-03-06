export interface ContentItem {
  id: string;
  title: string;
  cover?: string;
  url: string;
  source_id: string;
  author?: string;
  description?: string;
  category?: string;
  updated_at?: string;
  meta: ContentMeta;
}

export type ContentMeta =
  | NovelMeta
  | VideoMeta
  | ComicMeta
  | ArticleMeta
  | MusicMeta;

export interface NovelMeta {
  type: 'Novel';
  word_count?: number;
  status?: string;
  last_chapter?: string;
}

export interface VideoMeta {
  type: 'Video';
  duration?: number;
  year?: string;
  area?: string;
  director?: string;
  actor?: string;
  episode_count?: number;
  rating?: number;
}

export interface ComicMeta {
  type: 'Comic';
  status?: string;
  chapter_count?: number;
  is_color?: boolean;
  reading_direction?: string;
  last_chapter?: string;
}

export interface ArticleMeta {
  type: 'Article';
  site_name?: string;
  publish_date?: string;
  word_count?: number;
}

export interface MusicMeta {
  type: 'Music';
  artist?: string;
  album?: string;
  duration?: number;
  track_count?: number;
}

export interface ContentDetail extends ContentItem {
  chapters?: Chapter[];
  episodes?: EpisodeGroup[];
  images?: ImagePage[];
  tracks?: Track[];
}

export interface Chapter {
  title: string;
  url: string;
  index: number;
}

export interface EpisodeGroup {
  source_name: string;
  episodes: Episode[];
}

export interface Episode {
  title: string;
  url: string;
  index: number;
}

export interface ImagePage {
  url: string;
  index: number;
}

export interface Track {
  title: string;
  url: string;
  artist?: string;
  duration?: number;
}

export interface Category {
  id: string;
  name: string;
}

export interface Tab {
  id: string;
  name: string;
}

export interface PlayInfo {
  url: string;
  headers?: Record<string, string>;
  parse_required: boolean;
}

export interface ChapterContent {
  title: string;
  content: string;
  prev_url?: string;
  next_url?: string;
}

export interface ArticleContent {
  title: string;
  content_html: string;
  text: string;
  site_name?: string;
  publish_date?: string;
  word_count: number;
}

export interface HistoryItem extends ContentItem {
  history_id: number;
  viewed_at: string;
}

export type ContentType = 'Novel' | 'Video' | 'Comic' | 'Article' | 'Music';

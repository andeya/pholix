import { useRouter } from 'vue-router';
import type { ContentItem, ContentType } from '@/types/content';

const TYPE_ICON_MAP: Record<ContentType, string> = {
  Video: 'movie',
  Novel: 'menu_book',
  Comic: 'collections',
  Article: 'article',
  Music: 'music_note',
};

export function useCardShared() {
  const router = useRouter();

  function goToDetail(item: ContentItem) {
    router.push({
      name: 'detail',
      params: {
        sourceId: item.source_id,
        url: encodeURIComponent(item.url),
      },
    });
  }

  function getFallbackIcon(type: ContentType): string {
    return TYPE_ICON_MAP[type] || 'article';
  }

  function formatDuration(seconds?: number): string {
    if (!seconds) return '--:--';
    const m = Math.floor(seconds / 60);
    const s = Math.floor(seconds % 60);
    return `${m}:${s.toString().padStart(2, '0')}`;
  }

  function estimateReadTime(wordCount?: number): string | null {
    if (!wordCount || wordCount <= 0) return null;
    const minutes = Math.max(1, Math.round(wordCount / 400));
    return `约 ${minutes} 分钟`;
  }

  return {
    goToDetail,
    getFallbackIcon,
    formatDuration,
    estimateReadTime,
  };
}

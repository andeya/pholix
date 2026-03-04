<template>
  <component :is="cardComponent" :item="item" :layout="layout" />
</template>

<script setup lang="ts">
import { computed, type Component } from 'vue';
import type { ContentItem, ContentType } from '@/types/content';
import VideoCard from './VideoCard.vue';
import NovelCard from './NovelCard.vue';
import ComicCard from './ComicCard.vue';
import ArticleCard from './ArticleCard.vue';
import MusicCard from './MusicCard.vue';

const props = withDefaults(defineProps<{
  item: ContentItem;
  layout?: 'grid' | 'list';
}>(), { layout: 'grid' });

const CARD_MAP: Record<ContentType, Component> = {
  Video: VideoCard,
  Novel: NovelCard,
  Comic: ComicCard,
  Article: ArticleCard,
  Music: MusicCard,
};

const cardComponent = computed(() => {
  const type = props.item.meta?.type as ContentType;
  return CARD_MAP[type] || VideoCard;
});
</script>

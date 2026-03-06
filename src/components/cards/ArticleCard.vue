<template>
  <div class="article-card cursor-pointer" @click="goToDetail(item)">
    <div class="list-layout">
      <div v-if="item.cover" class="article-thumb">
        <ProxiedImage
          :src="item.cover"
          :source-id="item.source_id"
          :ratio="4/3"
          class="thumb-img"
          loading="lazy"
        >
          <template #error>
            <div class="absolute-full flex flex-center bg-grey-3">
              <q-icon :name="getFallbackIcon('Article')" size="20px" color="grey-6" />
            </div>
          </template>
        </ProxiedImage>
      </div>
      <div class="article-info">
        <div class="card-title line-clamp-2">{{ item.title }}</div>
        <div v-if="item.description" class="card-desc pholix-text-secondary line-clamp-2">
          {{ item.description }}
        </div>
        <div class="article-meta pholix-text-secondary">
          <span v-if="meta.site_name">{{ meta.site_name }}</span>
          <span v-if="meta.publish_date">{{ meta.publish_date }}</span>
          <span v-if="readTime">{{ readTime }}</span>
        </div>
      </div>
    </div>
  </div>
</template>

<script setup lang="ts">
import { computed } from 'vue';
import type { ContentItem, ArticleMeta } from '@/types/content';
import { useCardShared } from '@/composables/useCardShared';
import ProxiedImage from '@/components/ProxiedImage.vue';

const props = defineProps<{
  item: ContentItem;
  layout?: 'grid' | 'list';
}>();

const { goToDetail, getFallbackIcon, estimateReadTime } = useCardShared();
const meta = computed(() => props.item.meta as ArticleMeta);
const readTime = computed(() => estimateReadTime(meta.value.word_count));
</script>

<style scoped>
.article-card {
  transition: background-color 0.15s ease;
  padding: var(--pholix-space-sm);
  border-radius: var(--pholix-radius-md);
}

.article-card:hover {
  background: var(--pholix-bg-secondary);
}

.list-layout {
  display: flex;
  gap: var(--pholix-space-sm);
}

.article-thumb {
  flex-shrink: 0;
  width: 80px;
  border-radius: var(--pholix-radius-md);
  overflow: hidden;
}

.thumb-img {
  border-radius: var(--pholix-radius-md);
}

.article-info {
  flex: 1;
  min-width: 0;
}

.card-title {
  font-size: var(--pholix-text-base);
  font-weight: 500;
  color: var(--pholix-text-primary);
  line-height: 1.3;
}

.card-desc {
  font-size: var(--pholix-text-sm);
  margin-top: var(--pholix-space-xs);
  line-height: 1.4;
}

.article-meta {
  display: flex;
  gap: var(--pholix-space-sm);
  font-size: var(--pholix-text-sm);
  margin-top: var(--pholix-space-xs);
}
</style>

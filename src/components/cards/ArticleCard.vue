<template>
  <q-card class="article-card cursor-pointer" flat bordered @click="goToDetail(item)">
    <q-card-section class="q-pa-sm">
      <div class="row no-wrap">
        <div class="col" style="min-width: 0">
          <div class="text-subtitle2 text-weight-medium line-clamp-2">{{ item.title }}</div>
          <div v-if="item.description" class="text-caption text-grey-6 line-clamp-2 q-mt-xs">
            {{ item.description }}
          </div>
          <div class="row items-center q-mt-xs q-gutter-x-sm text-caption text-grey-5">
            <span v-if="meta.site_name">{{ meta.site_name }}</span>
            <span v-if="meta.publish_date">{{ meta.publish_date }}</span>
            <span v-if="readTime">{{ readTime }}</span>
          </div>
        </div>
        <div v-if="item.cover" class="article-thumb q-ml-sm">
          <q-img
            :src="item.cover"
            :ratio="16/9"
            class="thumb-img"
            loading="lazy"
          >
            <template #error>
              <div class="absolute-full flex flex-center bg-grey-3">
                <q-icon :name="getFallbackIcon('Article')" size="20px" color="grey-6" />
              </div>
            </template>
          </q-img>
        </div>
      </div>
    </q-card-section>
  </q-card>
</template>

<script setup lang="ts">
import { computed } from 'vue';
import type { ContentItem, ArticleMeta } from '@/types/content';
import { useCardShared } from '@/composables/useCardShared';

const props = defineProps<{
  item: ContentItem;
  layout?: 'grid' | 'list';
}>();

const { goToDetail, getFallbackIcon, estimateReadTime } = useCardShared();
const meta = computed(() => props.item.meta as ArticleMeta);
const readTime = computed(() => estimateReadTime(meta.value.word_count));
</script>

<style scoped>
.article-card { transition: box-shadow 0.2s ease; }
.article-card:hover { box-shadow: 0 2px 12px rgba(0, 0, 0, 0.12); }
.article-thumb { flex-shrink: 0; width: 100px; }
.thumb-img { border-radius: 4px; }
.line-clamp-2 { display: -webkit-box; -webkit-line-clamp: 2; -webkit-box-orient: vertical; overflow: hidden; }
</style>

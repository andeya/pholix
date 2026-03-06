<template>
  <div class="comic-card cursor-pointer" @click="goToDetail(item)">
    <template v-if="layout === 'grid'">
      <div class="cover-wrap">
        <ProxiedImage
          v-if="item.cover"
          :src="item.cover"
          :source-id="item.source_id"
          :ratio="3/4"
          class="cover-img"
          loading="lazy"
        >
          <template #error>
            <div class="absolute-full flex flex-center bg-grey-3">
              <q-icon :name="getFallbackIcon('Comic')" size="32px" color="grey-6" />
            </div>
          </template>
        </ProxiedImage>
        <div v-else class="cover-placeholder flex flex-center" style="aspect-ratio: 3/4">
          <q-icon :name="getFallbackIcon('Comic')" size="32px" color="grey-6" />
        </div>
        <div v-if="meta.chapter_count" class="chapter-badge">
          {{ meta.chapter_count }} 话
        </div>
      </div>
      <div class="card-info">
        <div class="card-title line-clamp-2">{{ item.title }}</div>
      </div>
    </template>

    <template v-else>
      <div class="list-layout">
        <div class="list-cover">
          <ProxiedImage
            v-if="item.cover"
            :src="item.cover"
            :source-id="item.source_id"
            :ratio="3/4"
            class="cover-img"
            loading="lazy"
          >
            <template #error>
              <div class="absolute-full flex flex-center bg-grey-3">
                <q-icon :name="getFallbackIcon('Comic')" size="24px" color="grey-6" />
              </div>
            </template>
          </ProxiedImage>
        </div>
        <div class="list-info">
          <div class="card-title line-clamp-2">{{ item.title }}</div>
          <div v-if="item.author" class="pholix-text-secondary card-sub">{{ item.author }}</div>
          <div v-if="meta.chapter_count" class="pholix-text-secondary card-sub">
            共 {{ meta.chapter_count }} 话
          </div>
        </div>
      </div>
    </template>
  </div>
</template>

<script setup lang="ts">
import { computed } from 'vue';
import type { ContentItem, ComicMeta } from '@/types/content';
import { useCardShared } from '@/composables/useCardShared';
import ProxiedImage from '@/components/ProxiedImage.vue';

const props = withDefaults(defineProps<{
  item: ContentItem;
  layout?: 'grid' | 'list';
}>(), { layout: 'grid' });

const { goToDetail, getFallbackIcon } = useCardShared();
const meta = computed(() => props.item.meta as ComicMeta);
</script>

<style scoped>
.comic-card {
  transition: transform 0.2s ease;
}

.comic-card:hover {
  transform: translateY(-2px);
}

.cover-wrap {
  position: relative;
  border-radius: var(--pholix-radius-md);
  overflow: hidden;
}

.cover-img {
  border-radius: var(--pholix-radius-md);
}

.cover-placeholder {
  border-radius: var(--pholix-radius-md);
  background: var(--pholix-bg-secondary);
}

.chapter-badge {
  position: absolute;
  bottom: 6px;
  right: 6px;
  background: rgba(0, 0, 0, 0.7);
  color: #fff;
  font-size: var(--pholix-text-xs);
  padding: 1px 6px;
  border-radius: var(--pholix-radius-sm);
}

.card-info {
  padding-top: var(--pholix-space-xs);
}

.card-title {
  font-size: var(--pholix-text-base);
  font-weight: 500;
  color: var(--pholix-text-primary);
  line-height: 1.3;
}

.card-sub {
  font-size: var(--pholix-text-sm);
  margin-top: 2px;
}

.list-layout {
  display: flex;
  gap: var(--pholix-space-sm);
  align-items: flex-start;
}

.list-cover {
  flex-shrink: 0;
  width: 60px;
  border-radius: var(--pholix-radius-md);
  overflow: hidden;
}

.list-info {
  flex: 1;
  min-width: 0;
}
</style>

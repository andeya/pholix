<template>
  <div class="video-card cursor-pointer" @click="goToDetail(item)">
    <template v-if="layout === 'grid'">
      <div class="cover-wrap">
        <ProxiedImage
          v-if="item.cover"
          :src="item.cover"
          :source-id="item.source_id"
          :ratio="16/9"
          class="cover-img"
          loading="lazy"
        >
          <template #error>
            <div class="absolute-full flex flex-center bg-grey-3">
              <q-icon :name="getFallbackIcon('Video')" size="40px" color="grey-6" />
            </div>
          </template>
        </ProxiedImage>
        <div v-else class="cover-placeholder flex flex-center" style="aspect-ratio: 16/9">
          <q-icon :name="getFallbackIcon('Video')" size="40px" color="grey-6" />
        </div>
        <div v-if="meta.duration" class="duration-label">
          {{ formatDuration(meta.duration) }}
        </div>
      </div>
      <div class="card-info">
        <div class="card-title line-clamp-2">{{ item.title }}</div>
        <div v-if="item.source_name" class="card-source pholix-text-secondary line-clamp-1">
          {{ item.source_name }}
        </div>
      </div>
    </template>

    <template v-else>
      <div class="list-layout">
        <div class="list-cover">
          <ProxiedImage
            v-if="item.cover"
            :src="item.cover"
            :source-id="item.source_id"
            :ratio="16/9"
            class="cover-img"
            loading="lazy"
          >
            <template #error>
              <div class="absolute-full flex flex-center bg-grey-3">
                <q-icon :name="getFallbackIcon('Video')" size="24px" color="grey-6" />
              </div>
            </template>
          </ProxiedImage>
        </div>
        <div class="list-info">
          <div class="card-title line-clamp-2">{{ item.title }}</div>
          <div v-if="item.description" class="card-desc pholix-text-secondary line-clamp-1">{{ item.description }}</div>
          <div class="list-meta">
            <q-badge v-if="meta.rating" color="amber-8" text-color="white" :label="meta.rating.toFixed(1)" />
            <span v-if="meta.year" class="pholix-text-secondary">{{ meta.year }}</span>
          </div>
        </div>
      </div>
    </template>
  </div>
</template>

<script setup lang="ts">
import { computed } from 'vue';
import type { ContentItem, VideoMeta } from '@/types/content';
import { useCardShared } from '@/composables/useCardShared';
import ProxiedImage from '@/components/ProxiedImage.vue';

const props = withDefaults(defineProps<{
  item: ContentItem;
  layout?: 'grid' | 'list';
}>(), { layout: 'grid' });

const { goToDetail, getFallbackIcon, formatDuration } = useCardShared();
const meta = computed(() => props.item.meta as VideoMeta);
</script>

<style scoped>
.video-card {
  transition: transform 0.2s ease, box-shadow 0.2s ease;
}

.video-card:hover {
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

.duration-label {
  position: absolute;
  bottom: 6px;
  right: 6px;
  background: rgba(0, 0, 0, 0.7);
  color: #fff;
  font-size: var(--pholix-text-xs);
  padding: 1px 6px;
  border-radius: var(--pholix-radius-sm);
  line-height: 1.4;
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

.card-source {
  font-size: var(--pholix-text-sm);
  margin-top: 2px;
}

.card-desc {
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
  width: 140px;
  border-radius: var(--pholix-radius-md);
  overflow: hidden;
}

.list-info {
  flex: 1;
  min-width: 0;
}

.list-meta {
  display: flex;
  align-items: center;
  gap: var(--pholix-space-sm);
  margin-top: var(--pholix-space-xs);
  font-size: var(--pholix-text-sm);
}
</style>

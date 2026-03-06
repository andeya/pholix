<template>
  <div class="music-card cursor-pointer" @click="goToDetail(item)">
    <template v-if="layout === 'grid'">
      <div class="cover-wrap">
        <ProxiedImage
          v-if="item.cover"
          :src="item.cover"
          :source-id="item.source_id"
          :ratio="1"
          class="cover-img"
          loading="lazy"
        >
          <template #error>
            <div class="absolute-full flex flex-center bg-grey-3">
              <q-icon :name="getFallbackIcon('Music')" size="32px" color="grey-6" />
            </div>
          </template>
        </ProxiedImage>
        <div v-else class="cover-placeholder flex flex-center" style="aspect-ratio: 1">
          <q-icon :name="getFallbackIcon('Music')" size="32px" color="grey-6" />
        </div>
        <div class="play-overlay flex flex-center">
          <q-icon name="play_arrow" size="32px" color="white" />
        </div>
      </div>
      <div class="card-info">
        <div class="card-title line-clamp-2">{{ item.title }}</div>
        <div v-if="meta.track_count" class="card-sub pholix-text-secondary">{{ meta.track_count }} 首</div>
      </div>
    </template>

    <template v-else>
      <div class="list-layout">
        <div class="list-cover">
          <ProxiedImage
            v-if="item.cover"
            :src="item.cover"
            :source-id="item.source_id"
            :ratio="1"
            class="cover-img"
            loading="lazy"
          >
            <template #error>
              <div class="absolute-full flex flex-center bg-grey-3">
                <q-icon :name="getFallbackIcon('Music')" size="20px" color="grey-6" />
              </div>
            </template>
          </ProxiedImage>
          <div class="play-overlay flex flex-center">
            <q-icon name="play_arrow" size="24px" color="white" />
          </div>
        </div>
        <div class="list-info">
          <div class="card-title line-clamp-1">{{ item.title }}</div>
          <div v-if="meta.artist" class="pholix-text-secondary card-sub">{{ meta.artist }}</div>
          <div v-if="meta.track_count" class="pholix-text-secondary card-sub">{{ meta.track_count }} 首</div>
        </div>
        <div class="list-duration pholix-text-secondary">
          {{ formatDuration(meta.duration) }}
        </div>
      </div>
    </template>
  </div>
</template>

<script setup lang="ts">
import { computed } from 'vue';
import type { ContentItem, MusicMeta } from '@/types/content';
import { useCardShared } from '@/composables/useCardShared';
import ProxiedImage from '@/components/ProxiedImage.vue';

const props = withDefaults(defineProps<{
  item: ContentItem;
  layout?: 'grid' | 'list';
}>(), { layout: 'grid' });

const { goToDetail, getFallbackIcon, formatDuration } = useCardShared();
const meta = computed(() => props.item.meta as MusicMeta);
</script>

<style scoped>
.music-card {
  transition: transform 0.2s ease;
}

.music-card:hover {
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

.play-overlay {
  position: absolute;
  inset: 0;
  border-radius: var(--pholix-radius-md);
  background: rgba(0, 0, 0, 0.3);
  opacity: 0;
  transition: opacity 0.2s ease;
}

.music-card:hover .play-overlay {
  opacity: 1;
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
  align-items: center;
}

.list-cover {
  position: relative;
  flex-shrink: 0;
  width: 48px;
  height: 48px;
  border-radius: var(--pholix-radius-md);
  overflow: hidden;
}

.list-info {
  flex: 1;
  min-width: 0;
}

.list-duration {
  flex-shrink: 0;
  font-size: var(--pholix-text-sm);
}
</style>

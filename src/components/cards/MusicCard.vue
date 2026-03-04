<template>
  <q-card class="music-card cursor-pointer" flat bordered @click="goToDetail(item)">
    <q-card-section class="q-pa-sm">
      <div class="row items-center no-wrap">
        <div class="music-cover">
          <q-img
            v-if="item.cover"
            :src="item.cover"
            :ratio="1"
            class="cover-img"
            loading="lazy"
          >
            <template #error>
              <div class="absolute-full flex flex-center bg-grey-3">
                <q-icon :name="getFallbackIcon('Music')" size="20px" color="grey-6" />
              </div>
            </template>
          </q-img>
          <div v-else class="cover-placeholder flex flex-center bg-grey-3">
            <q-icon :name="getFallbackIcon('Music')" size="20px" color="grey-6" />
          </div>
          <div class="play-overlay flex flex-center">
            <q-icon name="play_arrow" size="24px" color="white" />
          </div>
        </div>
        <div class="col q-pl-sm" style="min-width: 0">
          <div class="text-subtitle2 text-weight-medium ellipsis">{{ item.title }}</div>
          <div v-if="meta.artist" class="text-caption text-grey-7 ellipsis">{{ meta.artist }}</div>
          <div v-if="meta.track_count" class="text-caption text-grey-5">{{ meta.track_count }} 首</div>
        </div>
        <div class="q-pl-sm text-caption text-grey-5" style="flex-shrink: 0">
          {{ formatDuration(meta.duration) }}
        </div>
      </div>
    </q-card-section>
  </q-card>
</template>

<script setup lang="ts">
import { computed } from 'vue';
import type { ContentItem, MusicMeta } from '@/types/content';
import { useCardShared } from '@/composables/useCardShared';

const props = defineProps<{
  item: ContentItem;
  layout?: 'grid' | 'list';
}>();

const { goToDetail, getFallbackIcon, formatDuration } = useCardShared();
const meta = computed(() => props.item.meta as MusicMeta);
</script>

<style scoped>
.music-card { transition: box-shadow 0.2s ease; }
.music-card:hover { box-shadow: 0 2px 12px rgba(0, 0, 0, 0.12); }
.music-cover { position: relative; flex-shrink: 0; width: 48px; height: 48px; }
.cover-img { border-radius: 4px; }
.cover-placeholder { width: 48px; height: 48px; border-radius: 4px; }
.play-overlay {
  position: absolute;
  inset: 0;
  border-radius: 4px;
  background: rgba(0, 0, 0, 0.3);
  opacity: 0;
  transition: opacity 0.2s ease;
}
.music-card:hover .play-overlay { opacity: 1; }
</style>

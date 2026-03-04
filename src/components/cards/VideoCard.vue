<template>
  <q-card class="video-card cursor-pointer" flat bordered @click="goToDetail(item)">
    <q-card-section class="q-pa-none" v-if="layout === 'grid'">
      <div class="cover-wrap">
        <q-img
          v-if="item.cover"
          :src="item.cover"
          :ratio="2/3"
          class="cover-img"
          loading="lazy"
        >
          <template #error>
            <div class="absolute-full flex flex-center bg-grey-3">
              <q-icon :name="getFallbackIcon('Video')" size="40px" color="grey-6" />
            </div>
          </template>
        </q-img>
        <div v-else class="cover-placeholder flex flex-center bg-grey-3" style="aspect-ratio: 2/3">
          <q-icon :name="getFallbackIcon('Video')" size="40px" color="grey-6" />
        </div>
        <q-badge
          v-if="meta.rating"
          class="rating-badge"
          color="amber-8"
          text-color="white"
          :label="meta.rating.toFixed(1)"
        />
        <div v-if="meta.year || meta.area" class="cover-tags">
          <q-badge v-if="meta.year" color="black" text-color="white" class="tag-badge" :label="meta.year" />
          <q-badge v-if="meta.area" color="black" text-color="white" class="tag-badge" :label="meta.area" />
        </div>
      </div>
      <div class="q-pa-sm">
        <div class="text-subtitle2 text-weight-medium line-clamp-2">{{ item.title }}</div>
      </div>
    </q-card-section>

    <q-card-section class="q-pa-sm" v-else>
      <div class="row items-center no-wrap">
        <div class="list-cover">
          <q-img
            v-if="item.cover"
            :src="item.cover"
            :ratio="16/9"
            class="cover-img"
            loading="lazy"
          >
            <template #error>
              <div class="absolute-full flex flex-center bg-grey-3">
                <q-icon :name="getFallbackIcon('Video')" size="24px" color="grey-6" />
              </div>
            </template>
          </q-img>
          <div v-else class="cover-placeholder flex flex-center bg-grey-3" style="width: 120px; aspect-ratio: 16/9">
            <q-icon :name="getFallbackIcon('Video')" size="24px" color="grey-6" />
          </div>
        </div>
        <div class="col q-pl-sm" style="min-width: 0">
          <div class="text-subtitle2 text-weight-medium line-clamp-2">{{ item.title }}</div>
          <div v-if="item.description" class="text-caption text-grey-6 line-clamp-1 q-mt-xs">{{ item.description }}</div>
          <div class="row items-center q-mt-xs q-gutter-x-xs">
            <q-badge v-if="meta.rating" color="amber-8" text-color="white" :label="meta.rating.toFixed(1)" />
            <span v-if="meta.year" class="text-caption text-grey-6">{{ meta.year }}</span>
            <span v-if="meta.area" class="text-caption text-grey-6">{{ meta.area }}</span>
          </div>
        </div>
      </div>
    </q-card-section>
  </q-card>
</template>

<script setup lang="ts">
import { computed } from 'vue';
import type { ContentItem, VideoMeta } from '@/types/content';
import { useCardShared } from '@/composables/useCardShared';

const props = withDefaults(defineProps<{
  item: ContentItem;
  layout?: 'grid' | 'list';
}>(), { layout: 'grid' });

const { goToDetail, getFallbackIcon } = useCardShared();
const meta = computed(() => props.item.meta as VideoMeta);
</script>

<style scoped>
.video-card { transition: box-shadow 0.2s ease; }
.video-card:hover { box-shadow: 0 2px 12px rgba(0, 0, 0, 0.12); }
.cover-wrap { position: relative; }
.cover-img { border-radius: 4px 4px 0 0; }
.cover-placeholder { border-radius: 4px 4px 0 0; }
.rating-badge { position: absolute; top: 6px; right: 6px; font-size: 11px; }
.cover-tags { position: absolute; bottom: 6px; left: 6px; display: flex; gap: 4px; }
.tag-badge { font-size: 10px; opacity: 0.85; }
.list-cover { flex-shrink: 0; width: 120px; }
.list-cover .cover-img { border-radius: 4px; }
.line-clamp-1 { display: -webkit-box; -webkit-line-clamp: 1; -webkit-box-orient: vertical; overflow: hidden; }
.line-clamp-2 { display: -webkit-box; -webkit-line-clamp: 2; -webkit-box-orient: vertical; overflow: hidden; }
</style>

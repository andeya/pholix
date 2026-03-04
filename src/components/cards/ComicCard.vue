<template>
  <q-card class="comic-card cursor-pointer" flat bordered @click="goToDetail(item)">
    <q-card-section class="q-pa-none" v-if="layout === 'grid'">
      <div class="cover-wrap">
        <q-img
          v-if="item.cover"
          :src="item.cover"
          :ratio="3/4"
          class="cover-img"
          loading="lazy"
        >
          <template #error>
            <div class="absolute-full flex flex-center bg-grey-3">
              <q-icon :name="getFallbackIcon('Comic')" size="40px" color="grey-6" />
            </div>
          </template>
        </q-img>
        <div v-else class="cover-placeholder flex flex-center bg-grey-3" style="aspect-ratio: 3/4">
          <q-icon :name="getFallbackIcon('Comic')" size="40px" color="grey-6" />
        </div>
        <q-badge
          v-if="meta.chapter_count"
          class="chapter-badge"
          color="primary"
          text-color="white"
          :label="`共 ${meta.chapter_count} 话`"
        />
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
            :ratio="3/4"
            class="cover-img"
            loading="lazy"
          >
            <template #error>
              <div class="absolute-full flex flex-center bg-grey-3">
                <q-icon :name="getFallbackIcon('Comic')" size="24px" color="grey-6" />
              </div>
            </template>
          </q-img>
          <div v-else class="cover-placeholder flex flex-center bg-grey-3" style="width: 60px; aspect-ratio: 3/4">
            <q-icon :name="getFallbackIcon('Comic')" size="24px" color="grey-6" />
          </div>
        </div>
        <div class="col q-pl-sm" style="min-width: 0">
          <div class="text-subtitle2 text-weight-medium ellipsis">{{ item.title }}</div>
          <div v-if="item.author" class="text-caption text-grey-7 q-mt-xs">{{ item.author }}</div>
          <div v-if="meta.chapter_count" class="text-caption text-grey-6 q-mt-xs">
            共 {{ meta.chapter_count }} 话
          </div>
        </div>
      </div>
    </q-card-section>
  </q-card>
</template>

<script setup lang="ts">
import { computed } from 'vue';
import type { ContentItem, ComicMeta } from '@/types/content';
import { useCardShared } from '@/composables/useCardShared';

const props = withDefaults(defineProps<{
  item: ContentItem;
  layout?: 'grid' | 'list';
}>(), { layout: 'grid' });

const { goToDetail, getFallbackIcon } = useCardShared();
const meta = computed(() => props.item.meta as ComicMeta);
</script>

<style scoped>
.comic-card { transition: box-shadow 0.2s ease; }
.comic-card:hover { box-shadow: 0 2px 12px rgba(0, 0, 0, 0.12); }
.cover-wrap { position: relative; }
.cover-img { border-radius: 4px 4px 0 0; }
.cover-placeholder { border-radius: 4px 4px 0 0; }
.chapter-badge { position: absolute; bottom: 6px; right: 6px; font-size: 10px; }
.list-cover { flex-shrink: 0; width: 60px; }
.list-cover .cover-img { border-radius: 4px; }
.line-clamp-2 { display: -webkit-box; -webkit-line-clamp: 2; -webkit-box-orient: vertical; overflow: hidden; }
</style>

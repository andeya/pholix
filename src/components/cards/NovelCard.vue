<template>
  <q-card class="novel-card cursor-pointer" flat bordered @click="goToDetail(item)">
    <q-card-section class="q-pa-sm">
      <div class="row items-center no-wrap">
        <div class="novel-cover">
          <q-img
            v-if="item.cover"
            :src="item.cover"
            :ratio="3/4"
            class="cover-img"
            loading="lazy"
          >
            <template #error>
              <div class="absolute-full flex flex-center bg-grey-3">
                <q-icon :name="getFallbackIcon('Novel')" size="24px" color="grey-6" />
              </div>
            </template>
          </q-img>
          <div v-else class="cover-placeholder flex flex-center bg-grey-3" style="width: 60px; aspect-ratio: 3/4">
            <q-icon :name="getFallbackIcon('Novel')" size="24px" color="grey-6" />
          </div>
        </div>
        <div class="col q-pl-sm" style="min-width: 0">
          <div class="text-subtitle2 text-weight-medium ellipsis">{{ item.title }}</div>
          <div v-if="item.author" class="text-caption text-grey-7 q-mt-xs">{{ item.author }}</div>
          <div v-if="meta.last_chapter" class="text-caption text-grey-6 ellipsis q-mt-xs">
            最新：{{ meta.last_chapter }}
          </div>
          <div class="q-mt-xs">
            <q-badge
              v-if="meta.status"
              :color="statusColor"
              text-color="white"
              :label="meta.status"
              class="status-badge"
            />
          </div>
        </div>
      </div>
    </q-card-section>
  </q-card>
</template>

<script setup lang="ts">
import { computed } from 'vue';
import type { ContentItem, NovelMeta } from '@/types/content';
import { useCardShared } from '@/composables/useCardShared';

const props = defineProps<{
  item: ContentItem;
  layout?: 'grid' | 'list';
}>();

const { goToDetail, getFallbackIcon } = useCardShared();
const meta = computed(() => props.item.meta as NovelMeta);

const COMPLETED_KEYWORDS = ['完结', '完本', 'completed', 'finished', '已完结'];

const statusColor = computed(() => {
  const s = (meta.value.status || '').toLowerCase();
  if (COMPLETED_KEYWORDS.some(kw => s.includes(kw))) return 'blue';
  return 'green';
});
</script>

<style scoped>
.novel-card { transition: box-shadow 0.2s ease; }
.novel-card:hover { box-shadow: 0 2px 12px rgba(0, 0, 0, 0.12); }
.novel-cover { flex-shrink: 0; width: 60px; }
.cover-img { border-radius: 4px; }
.cover-placeholder { border-radius: 4px; }
.status-badge { font-size: 10px; }
</style>

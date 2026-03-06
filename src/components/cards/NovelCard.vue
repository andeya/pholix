<template>
  <div class="novel-card cursor-pointer" @click="goToDetail(item)">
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
              <q-icon :name="getFallbackIcon('Novel')" size="32px" color="grey-6" />
            </div>
          </template>
        </ProxiedImage>
        <div v-else class="cover-placeholder flex flex-center" style="aspect-ratio: 3/4">
          <q-icon :name="getFallbackIcon('Novel')" size="32px" color="grey-6" />
        </div>
      </div>
      <div class="card-info">
        <div class="card-title line-clamp-2">{{ item.title }}</div>
        <div v-if="meta.last_chapter" class="card-sub pholix-text-secondary line-clamp-1">
          {{ meta.last_chapter }}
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
            :ratio="3/4"
            class="cover-img"
            loading="lazy"
          >
            <template #error>
              <div class="absolute-full flex flex-center bg-grey-3">
                <q-icon :name="getFallbackIcon('Novel')" size="24px" color="grey-6" />
              </div>
            </template>
          </ProxiedImage>
        </div>
        <div class="list-info">
          <div class="card-title line-clamp-2">{{ item.title }}</div>
          <div v-if="item.author" class="pholix-text-secondary card-sub">{{ item.author }}</div>
          <div v-if="meta.last_chapter" class="pholix-text-secondary card-sub line-clamp-1">
            最新：{{ meta.last_chapter }}
          </div>
          <q-badge
            v-if="meta.status"
            :color="statusColor"
            text-color="white"
            :label="meta.status"
            class="q-mt-xs"
            style="font-size: 10px"
          />
        </div>
      </div>
    </template>
  </div>
</template>

<script setup lang="ts">
import { computed } from 'vue';
import type { ContentItem, NovelMeta } from '@/types/content';
import { useCardShared } from '@/composables/useCardShared';
import ProxiedImage from '@/components/ProxiedImage.vue';

const props = withDefaults(defineProps<{
  item: ContentItem;
  layout?: 'grid' | 'list';
}>(), { layout: 'grid' });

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
.novel-card {
  transition: transform 0.2s ease;
}

.novel-card:hover {
  transform: translateY(-2px);
}

.cover-wrap {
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

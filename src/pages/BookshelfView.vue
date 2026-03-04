<template>
  <q-page class="bookshelf-page">
    <!-- Format filter tabs -->
    <q-tabs
      v-if="formatFilterOptions.length > 1"
      v-model="formatFilter"
      dense
      align="left"
      active-color="primary"
      indicator-color="primary"
      class="format-tabs q-px-md q-pt-md"
      @update:model-value="() => loadBookshelf()"
    >
      <q-tab v-for="opt in formatFilterOptions" :key="opt.value" :name="opt.value" :label="`${opt.label} (${opt.count})`" />
    </q-tabs>

    <!-- Type filter tabs + clear button -->
    <div class="row items-center no-wrap q-px-md q-pt-md">
      <q-tabs
        v-model="typeFilter"
        dense
        align="left"
        active-color="primary"
        indicator-color="primary"
        class="type-tabs col"
        @update:model-value="() => loadBookshelf()"
      >
        <q-tab name="" label="全部" />
        <q-tab name="Novel" label="小说" />
        <q-tab name="Video" label="视频" />
        <q-tab name="Comic" label="漫画" />
        <q-tab name="Article" label="文章" />
        <q-tab name="Music" label="音乐" />
      </q-tabs>
      <q-btn
        v-if="items.length > 0"
        flat
        dense
        icon="delete_sweep"
        color="negative"
        label="全部删除"
        class="q-ml-sm"
        @click="showClearDialog = true"
      />
    </div>

    <!-- Context menu anchor (positioned at click) -->
    <div
      ref="contextAnchorRef"
      class="context-anchor"
      :style="{ left: contextMenuPos.x + 'px', top: contextMenuPos.y + 'px' }"
    />

    <!-- Content area -->
    <div class="content-area">
      <q-pull-to-refresh :disable="loading" @refresh="onRefresh">
      <div ref="scrollTarget" class="scroll-container">
        <LoadingState
          v-if="loading && items.length === 0"
          :skeleton="true"
          :skeleton-count="6"
          skeleton-height="180px"
        />

        <EmptyState
          v-else-if="items.length === 0"
          icon="bookmark_border"
          title="收藏为空"
          subtitle="将喜欢的内容加入收藏后，会显示在这里"
        />

        <div v-else class="content-grid q-pa-md">
          <q-card
            v-for="item in items"
            :key="item.id"
            class="content-card cursor-pointer"
            flat
            bordered
            @click="goToDetail(item)"
            @contextmenu.prevent="openContextMenu($event, item)"
          >
            <q-card-section class="q-pa-sm">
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
                      <q-icon name="image_not_supported" size="32px" color="grey-6" />
                    </div>
                  </template>
                </q-img>
                <div
                  v-else
                  class="cover-placeholder flex flex-center bg-grey-3"
                  style="aspect-ratio: 3/4"
                >
                  <q-icon name="article" size="32px" color="grey-6" />
                </div>
                <div
                  v-if="progressMap[item.id] !== undefined && progressMap[item.id] !== null"
                  class="progress-overlay"
                >
                  <q-linear-progress
                    :model-value="normalizeProgress(progressMap[item.id])"
                    color="primary"
                    size="4px"
                    class="progress-bar"
                  />
                </div>
              </div>
              <div class="text-subtitle2 text-weight-medium line-clamp-2 q-pt-sm">{{ item.title }}</div>
              <div v-if="item.author" class="text-caption text-grey-7 q-mt-xs">
                {{ item.author }}
              </div>
              <div
                v-else-if="item.description"
                class="text-caption text-grey-6 line-clamp-2 q-mt-xs"
              >
                {{ item.description }}
              </div>
            </q-card-section>
          </q-card>

          <q-infinite-scroll
            :offset="300"
            :disable="loading || !hasMore || loadingMore"
            :scroll-target="scrollTarget"
            @load="loadMore"
          >
            <template #loading>
              <div class="row justify-center q-my-md">
                <q-spinner-dots color="primary" size="32px" />
              </div>
            </template>
          </q-infinite-scroll>
        </div>
      </div>
      </q-pull-to-refresh>
    </div>

    <!-- Context menu -->
    <q-menu
      v-model="contextMenuOpen"
      :target="contextAnchorRef ?? undefined"
      no-parent-event
      touch-position
    >
      <q-list style="min-width: 160px">
        <q-item clickable v-close-popup @click="removeItem(contextItem)">
          <q-item-section avatar>
            <q-icon name="bookmark_remove" color="negative" />
          </q-item-section>
          <q-item-section>从收藏移除</q-item-section>
        </q-item>
      </q-list>
    </q-menu>

    <!-- Clear all confirm dialog -->
    <q-dialog v-model="showClearDialog" persistent>
      <q-card style="min-width: 320px">
        <q-card-section>
          <div class="text-h6">清空收藏</div>
          <div class="q-mt-sm text-body2">
            确定要删除全部收藏吗？此操作不可恢复。
          </div>
        </q-card-section>
        <q-card-actions align="right">
          <q-btn flat label="取消" color="grey" v-close-popup />
          <q-btn flat label="全部删除" color="negative" :loading="clearLoading" @click="confirmClearAll" />
        </q-card-actions>
      </q-card>
    </q-dialog>

    <!-- Remove confirm dialog -->
    <q-dialog v-model="showRemoveDialog" persistent>
      <q-card style="min-width: 320px">
        <q-card-section>
          <div class="text-h6">从收藏移除</div>
          <div class="q-mt-sm text-body2">
            确定要将「{{ removeTarget?.title }}」从收藏中移除吗？
          </div>
        </q-card-section>
        <q-card-actions align="right">
          <q-btn flat label="取消" color="grey" v-close-popup />
          <q-btn flat label="移除" color="negative" :loading="removeLoading" @click="confirmRemove" v-close-popup />
        </q-card-actions>
      </q-card>
    </q-dialog>
  </q-page>
</template>

<script setup lang="ts">
defineOptions({ name: 'BookshelfView' });

import { ref, onActivated, nextTick } from 'vue';
import { useRouter } from 'vue-router';
import { listBookshelf, removeFromBookshelf, clearBookshelf, getProgress } from '@/services/api';
import { useSettingsStore } from '@/stores/settingsStore';
import { registerPageRefresh } from '@/composables/usePageRefresh';
import { useFormatFilter } from '@/composables/useFormatFilter';
import type { ContentItem } from '@/types/content';
import EmptyState from '@/components/EmptyState.vue';
import LoadingState from '@/components/LoadingState.vue';
import { Notify } from 'quasar';

const router = useRouter();
const settingsStore = useSettingsStore();

const { formatFilter, formatFilterOptions, loadRulesForFilter } = useFormatFilter();

registerPageRefresh(() => loadBookshelf(true));

const typeFilter = ref<string>('');
const items = ref<ContentItem[]>([]);
const page = ref(0);
const loading = ref(false);
const loadingMore = ref(false);
const hasMore = ref(true);
const progressMap = ref<Record<string, unknown>>({});
const scrollTarget = ref<HTMLElement | null>(null);
const contextAnchorRef = ref<HTMLElement | null>(null);

const contextMenuOpen = ref(false);
const contextMenuPos = ref({ x: 0, y: 0 });
const contextItem = ref<ContentItem | null>(null);
const showRemoveDialog = ref(false);
const removeTarget = ref<ContentItem | null>(null);
const removeLoading = ref(false);
const showClearDialog = ref(false);
const clearLoading = ref(false);

function normalizeProgress(progress: unknown): number {
  if (typeof progress === 'number' && progress >= 0 && progress <= 1) return progress;
  if (typeof progress === 'number' && progress > 1 && progress <= 100) return progress / 100;
  if (typeof progress === 'object' && progress !== null && 'progress' in progress) {
    const p = (progress as { progress: unknown }).progress;
    return normalizeProgress(p);
  }
  if (typeof progress === 'object' && progress !== null && 'percent' in progress) {
    const p = (progress as { percent: unknown }).percent;
    return normalizeProgress(p);
  }
  return 0;
}

async function loadBookshelf(reset = true) {
  const limit = settingsStore.pageSize;
  if (reset) {
    page.value = 0;
    items.value = [];
    hasMore.value = true;
    loading.value = true;
  } else {
    loadingMore.value = true;
  }
  try {
    const filter = typeFilter.value || undefined;
    const originFmt = formatFilter.value || undefined;
    const newItems = await listBookshelf(filter, originFmt, page.value, limit);
    if (reset) {
      items.value = newItems;
    } else {
      items.value = [...items.value, ...newItems];
    }
    await loadProgressForItems(newItems);
    hasMore.value = newItems.length >= limit;
    if (newItems.length > 0) page.value += 1;
  } catch (e) {
    Notify.create({
      type: 'negative',
      message: e instanceof Error ? e.message : '加载收藏失败',
    });
    if (reset) items.value = [];
  } finally {
    loading.value = false;
    loadingMore.value = false;
  }
}

function loadMore(_index: number, done: () => void) {
  loadBookshelf(false).finally(done);
}

async function onRefresh(done: () => void) {
  await loadBookshelf(true);
  done();
}

async function loadProgressForItems(list: ContentItem[]) {
  const map: Record<string, unknown> = { ...progressMap.value };
  await Promise.all(
    list.map(async (item) => {
      try {
        const p = await getProgress(item.id);
        if (p !== null && p !== undefined) map[item.id] = p;
      } catch {
        // ignore
      }
    })
  );
  progressMap.value = map;
}

function goToDetail(item: ContentItem) {
  router.push({
    name: 'detail',
    params: {
      sourceId: item.source_id,
      url: encodeURIComponent(item.url),
    },
  });
}

async function openContextMenu(e: MouseEvent, item: ContentItem) {
  contextMenuPos.value = { x: e.clientX, y: e.clientY };
  contextItem.value = item;
  await nextTick();
  contextMenuOpen.value = true;
}

function removeItem(item: ContentItem | null) {
  if (!item) return;
  removeTarget.value = item;
  showRemoveDialog.value = true;
}

async function confirmClearAll() {
  clearLoading.value = true;
  try {
    await clearBookshelf();
    items.value = [];
    progressMap.value = {};
    hasMore.value = false;
    showClearDialog.value = false;
    Notify.create({ type: 'positive', message: '已清空全部收藏' });
  } catch (e) {
    Notify.create({
      type: 'negative',
      message: e instanceof Error ? e.message : '清空收藏失败',
    });
  } finally {
    clearLoading.value = false;
  }
}

async function confirmRemove() {
  const target = removeTarget.value;
  if (!target) return;
  removeLoading.value = true;
  try {
    await removeFromBookshelf([target.id]);
    items.value = items.value.filter((i) => i.id !== target.id);
    delete progressMap.value[target.id];
    Notify.create({ type: 'positive', message: '已从收藏移除' });
  } catch (e) {
    Notify.create({
      type: 'negative',
      message: e instanceof Error ? e.message : '移除失败',
    });
  } finally {
    removeLoading.value = false;
    removeTarget.value = null;
  }
}

onActivated(() => {
  loadRulesForFilter();
  loadBookshelf();
});
</script>

<style scoped>
.bookshelf-page {
  display: flex;
  flex-direction: column;
  min-height: 100%;
}

.format-tabs { overflow-x: auto; flex-shrink: 0; }
.format-tabs :deep(.q-tab) { min-width: auto; padding-left: 12px; padding-right: 12px; }

.context-anchor {
  position: fixed;
  width: 0;
  height: 0;
  z-index: -1;
}

.type-tabs {
  overflow-x: auto;
  flex-shrink: 0;
}

.type-tabs :deep(.q-tab) {
  min-width: auto;
  padding-left: 12px;
  padding-right: 12px;
}

.content-area {
  flex: 1;
  overflow: hidden;
  display: flex;
  flex-direction: column;
}

.scroll-container {
  flex: 1;
  overflow-y: auto;
  min-height: 200px;
}

.content-grid {
  display: grid;
  grid-template-columns: repeat(auto-fill, minmax(140px, 1fr));
  gap: 12px;
}

.content-grid .q-infinite-scroll {
  grid-column: 1 / -1;
}

.content-card {
  max-width: 160px;
  transition: box-shadow 0.2s ease;
}

.content-card:hover {
  box-shadow: 0 2px 12px rgba(0, 0, 0, 0.12);
}

.cover-wrap {
  position: relative;
  border-radius: 4px;
  overflow: hidden;
}

.cover-img {
  border-radius: 4px;
}

.cover-placeholder {
  border-radius: 4px;
}

.progress-overlay {
  position: absolute;
  bottom: 0;
  left: 0;
  right: 0;
  padding: 4px;
}

.progress-bar {
  border-radius: 2px;
}

.line-clamp-2 {
  display: -webkit-box;
  -webkit-line-clamp: 2;
  -webkit-box-orient: vertical;
  overflow: hidden;
}
</style>

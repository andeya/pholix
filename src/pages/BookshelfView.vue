<template>
  <q-page class="bookshelf-page">
    <!-- Toolbar -->
    <div class="toolbar-area">
      <!-- Type filter chips -->
      <div class="filter-chips">
        <q-chip
          :outline="typeFilter !== ''"
          :color="typeFilter === '' ? 'primary' : undefined"
          :text-color="typeFilter === '' ? 'white' : undefined"
          clickable dense
          @click="typeFilter = ''"
        >全部</q-chip>
        <q-chip
          v-for="t in typeOptions"
          :key="t.value"
          :outline="typeFilter !== t.value"
          :color="typeFilter === t.value ? 'primary' : undefined"
          :text-color="typeFilter === t.value ? 'white' : undefined"
          clickable dense
          @click="typeFilter = t.value"
        >{{ t.label }}</q-chip>
      </div>

      <!-- Sort + batch edit -->
      <div class="toolbar-actions">
        <q-select
          v-model="sortBy"
          :options="sortOptions"
          emit-value
          map-options
          dense
          borderless
          class="sort-select"
        />
        <q-btn
          v-if="items.length > 0 && !editMode"
          flat dense round
          icon="checklist"
          @click="editMode = true"
        />
        <q-btn
          v-if="editMode"
          flat dense round
          icon="close"
          @click="exitEditMode"
        />
      </div>
    </div>

    <!-- Content -->
    <div class="content-area">
      <q-pull-to-refresh :disable="loading" @refresh="onRefresh">
        <div ref="scrollTarget" class="scroll-container">
          <LoadingState
            v-if="loading && items.length === 0"
            :skeleton="true" :skeleton-count="6" skeleton-height="180px"
          />

          <EmptyState
            v-else-if="items.length === 0"
            icon="bookmark_border"
            title="书架空空如也"
            subtitle="将喜欢的内容加入收藏，就会出现在这里"
          >
            <q-btn color="primary" label="去发现" icon="explore" class="q-mt-md" @click="$router.push({ name: 'browse' })" />
          </EmptyState>

          <div v-else class="content-grid" :style="gridStyle">
            <div
              v-for="item in sortedItems"
              :key="item.id"
              class="shelf-card cursor-pointer"
              :class="{ 'shelf-card--selected': selectedIds.has(item.id) }"
              @click="editMode ? toggleSelect(item.id) : goToDetail(item)"
              @contextmenu.prevent="openContextMenu($event, item)"
            >
              <!-- Select checkbox -->
              <q-checkbox
                v-if="editMode"
                :model-value="selectedIds.has(item.id)"
                class="select-checkbox"
                @update:model-value="toggleSelect(item.id)"
              />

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
                      <q-icon name="image_not_supported" size="32px" color="grey-6" />
                    </div>
                  </template>
                </ProxiedImage>
                <div v-else class="cover-placeholder flex flex-center" style="aspect-ratio: 3/4">
                  <q-icon name="article" size="32px" color="grey-6" />
                </div>

                <!-- Progress bar -->
                <div v-if="progressMap[item.id] != null" class="progress-overlay">
                  <q-linear-progress
                    :model-value="normalizeProgress(progressMap[item.id])"
                    color="primary"
                    size="3px"
                    class="progress-bar"
                  />
                </div>

                <!-- Update badge -->
                <div v-if="item._hasUpdate" class="update-dot" />
              </div>

              <div class="card-info">
                <div class="card-title line-clamp-2">{{ item.title }}</div>
                <div v-if="item.updated_at" class="card-time pholix-text-secondary">
                  {{ formatRelativeTime(item.updated_at) }}
                </div>
              </div>
            </div>

            <q-infinite-scroll
              :offset="300"
              :disable="loading || !hasMore || loadingMore"
              :scroll-target="scrollTarget"
              @load="loadMore"
            >
              <template #loading>
                <div class="load-more-indicator">
                  <q-spinner-dots color="primary" size="32px" />
                </div>
              </template>
            </q-infinite-scroll>
          </div>
        </div>
      </q-pull-to-refresh>
    </div>

    <!-- Batch edit bar -->
    <transition name="slide-up">
      <div v-if="editMode" class="batch-bar">
        <q-btn flat dense no-caps @click="selectAll">
          {{ selectedIds.size === items.length ? '取消全选' : '全选' }}
        </q-btn>
        <q-space />
        <span class="pholix-text-secondary batch-count">
          已选 {{ selectedIds.size }} 项
        </span>
        <q-btn
          flat dense
          color="negative"
          icon="delete_outline"
          label="移除"
          :disable="selectedIds.size === 0"
          @click="batchRemove"
        />
        <q-btn flat dense label="取消" @click="exitEditMode" />
      </div>
    </transition>

    <!-- Context menu anchor -->
    <div
      ref="contextAnchorRef"
      class="context-anchor"
      :style="{ left: contextMenuPos.x + 'px', top: contextMenuPos.y + 'px' }"
    />

    <q-menu v-model="contextMenuOpen" :target="contextAnchorRef ?? undefined" no-parent-event touch-position>
      <q-list style="min-width: 160px">
        <q-item clickable v-close-popup @click="removeItem(contextItem)">
          <q-item-section avatar><q-icon name="bookmark_remove" color="negative" /></q-item-section>
          <q-item-section>从收藏移除</q-item-section>
        </q-item>
      </q-list>
    </q-menu>

    <!-- Remove confirm -->
    <q-dialog v-model="showRemoveDialog" persistent>
      <q-card style="min-width: 320px">
        <q-card-section>
          <div class="text-h6">从收藏移除</div>
          <div class="q-mt-sm text-body2">确定要将「{{ removeTarget?.title }}」从收藏中移除吗？</div>
        </q-card-section>
        <q-card-actions align="right">
          <q-btn flat label="取消" v-close-popup />
          <q-btn flat label="移除" color="negative" :loading="removeLoading" @click="confirmRemove" v-close-popup />
        </q-card-actions>
      </q-card>
    </q-dialog>
  </q-page>
</template>

<script setup lang="ts">
defineOptions({ name: 'BookshelfView' });

import { ref, computed, onActivated, nextTick } from 'vue';
import { useRouter } from 'vue-router';
import { listBookshelf, removeFromBookshelf, getProgress } from '@/services/api';
import { useSettingsStore } from '@/stores/settingsStore';
import { registerPageRefresh } from '@/composables/usePageRefresh';
import type { ContentItem } from '@/types/content';
import EmptyState from '@/components/EmptyState.vue';
import LoadingState from '@/components/LoadingState.vue';
import ProxiedImage from '@/components/ProxiedImage.vue';
import { Notify } from 'quasar';

const router = useRouter();
const settingsStore = useSettingsStore();

registerPageRefresh(() => loadBookshelf(true));

const typeFilter = ref('');
const typeOptions = [
  { value: 'Novel', label: '小说' },
  { value: 'Video', label: '视频' },
  { value: 'Comic', label: '漫画' },
  { value: 'Article', label: '文章' },
  { value: 'Music', label: '音乐' },
];

const sortBy = ref('updated');
const sortOptions = [
  { value: 'updated', label: '最近阅读' },
  { value: 'added', label: '最近加入' },
  { value: 'title', label: '按标题' },
];

const editMode = ref(false);
const selectedIds = ref(new Set<string>());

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

const gridStyle = computed(() => ({
  display: 'grid',
  gridTemplateColumns: 'repeat(auto-fill, minmax(120px, 1fr))',
  gap: 'var(--pholix-space-sm)',
}));

const sortedItems = computed(() => {
  const arr = [...items.value];
  if (sortBy.value === 'title') arr.sort((a, b) => a.title.localeCompare(b.title, 'zh-CN'));
  return arr;
});

function normalizeProgress(progress: unknown): number {
  if (typeof progress === 'number' && progress >= 0 && progress <= 1) return progress;
  if (typeof progress === 'number' && progress > 1 && progress <= 100) return progress / 100;
  if (typeof progress === 'object' && progress !== null && 'progress' in progress) {
    return normalizeProgress((progress as { progress: unknown }).progress);
  }
  if (typeof progress === 'object' && progress !== null && 'percent' in progress) {
    return normalizeProgress((progress as { percent: unknown }).percent);
  }
  return 0;
}

function formatRelativeTime(iso: string): string {
  const diff = Date.now() - new Date(iso).getTime();
  if (diff < 60000) return '刚刚';
  if (diff < 3600000) return `${Math.floor(diff / 60000)}分钟前`;
  if (diff < 86400000) return `${Math.floor(diff / 3600000)}小时前`;
  if (diff < 604800000) return `${Math.floor(diff / 86400000)}天前`;
  return new Date(iso).toLocaleDateString('zh-CN', { month: 'short', day: 'numeric' });
}

async function loadBookshelf(reset = true) {
  const limit = settingsStore.pageSize;
  if (reset) { page.value = 0; items.value = []; hasMore.value = true; loading.value = true; }
  else { loadingMore.value = true; }
  try {
    const filter = typeFilter.value || undefined;
    const newItems = await listBookshelf(filter, undefined, sortBy.value, page.value, limit);
    if (reset) items.value = newItems; else items.value = [...items.value, ...newItems];
    await loadProgressForItems(newItems);
    hasMore.value = newItems.length >= limit;
    if (newItems.length > 0) page.value += 1;
  } catch (e) {
    Notify.create({ type: 'negative', message: e instanceof Error ? e.message : '加载收藏失败' });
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
  await Promise.all(list.map(async (item) => {
    try { const p = await getProgress(item.id); if (p != null) map[item.id] = p; } catch {}
  }));
  progressMap.value = map;
}

function goToDetail(item: ContentItem) {
  router.push({ name: 'detail', params: { sourceId: item.source_id, url: encodeURIComponent(item.url) } });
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

async function confirmRemove() {
  const target = removeTarget.value;
  if (!target) return;
  removeLoading.value = true;
  try {
    await removeFromBookshelf([target.id]);
    items.value = items.value.filter(i => i.id !== target.id);
    delete progressMap.value[target.id];
    Notify.create({ type: 'positive', message: '已从收藏移除' });
  } catch (e) {
    Notify.create({ type: 'negative', message: e instanceof Error ? e.message : '移除失败' });
  } finally {
    removeLoading.value = false;
    removeTarget.value = null;
  }
}

function toggleSelect(id: string) {
  const set = new Set(selectedIds.value);
  if (set.has(id)) set.delete(id); else set.add(id);
  selectedIds.value = set;
}

function selectAll() {
  if (selectedIds.value.size === items.value.length) {
    selectedIds.value = new Set();
  } else {
    selectedIds.value = new Set(items.value.map(i => i.id));
  }
}

async function batchRemove() {
  const ids = [...selectedIds.value];
  if (ids.length === 0) return;
  try {
    await removeFromBookshelf(ids);
    items.value = items.value.filter(i => !selectedIds.value.has(i.id));
    for (const id of ids) delete progressMap.value[id];
    Notify.create({ type: 'positive', message: `已移除 ${ids.length} 项` });
    exitEditMode();
  } catch (e) {
    Notify.create({ type: 'negative', message: e instanceof Error ? e.message : '移除失败' });
  }
}

function exitEditMode() {
  editMode.value = false;
  selectedIds.value = new Set();
}

onActivated(() => {
  loadBookshelf();
});
</script>

<style scoped>
.bookshelf-page {
  display: flex;
  flex-direction: column;
  min-height: 100%;
}

.toolbar-area {
  display: flex;
  align-items: center;
  justify-content: space-between;
  padding: var(--pholix-space-base);
  flex-shrink: 0;
  gap: var(--pholix-space-sm);
}

.filter-chips {
  display: flex;
  gap: var(--pholix-space-xs);
  overflow-x: auto;
  scrollbar-width: none;
  flex: 1;
}
.filter-chips::-webkit-scrollbar { display: none; }

.toolbar-actions {
  display: flex;
  align-items: center;
  gap: var(--pholix-space-xs);
  flex-shrink: 0;
}

.sort-select { width: 110px; }

.content-area { flex: 1; overflow: hidden; display: flex; flex-direction: column; }
.scroll-container { flex: 1; overflow-y: auto; min-height: 200px; }

.content-grid {
  padding: var(--pholix-space-sm) var(--pholix-space-base) var(--pholix-space-2xl);
}

.content-grid .q-infinite-scroll { grid-column: 1 / -1; }
.load-more-indicator { grid-column: 1 / -1; display: flex; justify-content: center; padding: var(--pholix-space-base); }

/* Card */
.shelf-card {
  position: relative;
  transition: transform 0.2s ease;
}

.shelf-card:hover {
  transform: translateY(-2px);
}

.shelf-card--selected {
  opacity: 0.85;
}

.select-checkbox {
  position: absolute;
  top: 2px;
  left: 2px;
  z-index: 2;
}

.cover-wrap {
  position: relative;
  border-radius: var(--pholix-radius-md);
  overflow: hidden;
}

.cover-img, .cover-placeholder {
  border-radius: var(--pholix-radius-md);
}

.cover-placeholder {
  background: var(--pholix-bg-secondary);
}

.progress-overlay {
  position: absolute;
  bottom: 0;
  left: 0;
  right: 0;
  padding: 3px;
}

.progress-bar { border-radius: 2px; }

.update-dot {
  position: absolute;
  top: 6px;
  right: 6px;
  width: 8px;
  height: 8px;
  border-radius: 50%;
  background: var(--q-negative);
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

.card-time {
  font-size: var(--pholix-text-xs);
  margin-top: 2px;
}

/* Batch bar */
.batch-bar {
  display: flex;
  align-items: center;
  gap: var(--pholix-space-sm);
  padding: var(--pholix-space-sm) var(--pholix-space-base);
  background: var(--pholix-bg-surface);
  border-top: 1px solid var(--pholix-divider);
}

.batch-count {
  font-size: var(--pholix-text-sm);
}

.slide-up-enter-active, .slide-up-leave-active {
  transition: transform 0.2s ease, opacity 0.2s ease;
}
.slide-up-enter-from, .slide-up-leave-to {
  transform: translateY(100%);
  opacity: 0;
}

.context-anchor { position: fixed; width: 0; height: 0; z-index: -1; }
</style>

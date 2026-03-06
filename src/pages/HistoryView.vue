<template>
  <q-page class="history-page">
    <!-- Toolbar -->
    <div class="toolbar-area">
      <div class="filter-chips">
        <q-chip
          :outline="typeFilter !== ''"
          :color="typeFilter === '' ? 'primary' : undefined"
          :text-color="typeFilter === '' ? 'white' : undefined"
          clickable dense
          @click="typeFilter = ''; loadHistory(true)"
        >全部</q-chip>
        <q-chip
          v-for="t in typeOptions"
          :key="t.value"
          :outline="typeFilter !== t.value"
          :color="typeFilter === t.value ? 'primary' : undefined"
          :text-color="typeFilter === t.value ? 'white' : undefined"
          clickable dense
          @click="typeFilter = t.value; loadHistory(true)"
        >{{ t.label }}</q-chip>
      </div>

      <div class="toolbar-actions">
        <q-btn flat dense round :icon="showSearch ? 'close' : 'search'" @click="showSearch = !showSearch" />
        <q-btn
          v-if="items.length > 0"
          flat dense round
          icon="delete_sweep"
          @click="confirmClear"
        />
      </div>
    </div>

    <!-- Search bar (expandable) -->
    <transition name="expand">
      <div v-if="showSearch" class="search-area">
        <div class="search-input-wrap">
          <q-icon name="search" size="18px" class="pholix-text-secondary" />
          <input
            ref="searchInputRef"
            v-model="searchQuery"
            type="text"
            class="search-native-input"
            placeholder="搜索浏览历史..."
            @input="onSearchDebounced"
          />
          <q-btn v-if="searchQuery" flat round dense icon="close" size="sm" @click="searchQuery = ''; loadHistory(true)" />
        </div>
      </div>
    </transition>

    <!-- Content -->
    <div class="content-area">
      <q-pull-to-refresh :disable="loading" @refresh="onRefresh">
        <div ref="scrollTarget" class="scroll-container">
          <LoadingState
            v-if="loading && items.length === 0"
            :skeleton="true" :skeleton-count="8" skeleton-height="72px"
          />

          <EmptyState
            v-else-if="items.length === 0 && searchQuery"
            icon="search_off"
            title="未找到匹配结果"
            subtitle="换个关键词试试"
          />

          <EmptyState
            v-else-if="items.length === 0"
            icon="history"
            title="暂无浏览历史"
            subtitle="浏览过的内容会显示在这里"
          />

          <div v-else class="history-list">
            <template v-for="(group, dateKey) in groupedItems" :key="dateKey">
              <div class="date-group">
                <div class="date-label pholix-text-secondary">{{ dateKey }}</div>
                <div class="date-items">
                  <div
                    v-for="item in group"
                    :key="item.id"
                    class="history-item cursor-pointer"
                    @click="goToDetail(item)"
                  >
                    <div class="item-cover">
                      <ProxiedImage
                        v-if="item.cover"
                        :src="item.cover"
                        :source-id="item.source_id"
                        :ratio="1"
                        class="cover-thumb"
                        loading="lazy"
                      >
                        <template #error>
                          <div class="absolute-full flex flex-center bg-grey-3">
                            <q-icon name="image_not_supported" size="20px" color="grey-6" />
                          </div>
                        </template>
                      </ProxiedImage>
                      <div v-else class="cover-fallback flex flex-center">
                        <q-icon name="article" size="20px" color="grey-6" />
                      </div>
                    </div>

                    <div class="item-info">
                      <div class="item-title line-clamp-1">{{ item.title }}</div>
                      <div class="item-meta pholix-text-secondary">
                        {{ sourceName(item.source_id) }}
                        <span v-if="item.viewed_at"> · {{ formatTime(item.viewed_at) }}</span>
                      </div>
                    </div>

                    <q-btn flat round dense icon="more_vert" size="sm" class="item-menu" @click.stop>
                      <q-menu>
                        <q-list dense style="min-width: 140px">
                          <q-item clickable v-close-popup @click="deleteHistoryItem(item)">
                            <q-item-section avatar><q-icon name="delete_outline" size="18px" color="negative" /></q-item-section>
                            <q-item-section>删除</q-item-section>
                          </q-item>
                        </q-list>
                      </q-menu>
                    </q-btn>
                  </div>
                </div>
              </div>
            </template>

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

    <!-- Clear confirm dialog -->
    <q-dialog v-model="showClearDialog" persistent>
      <q-card style="min-width: 320px">
        <q-card-section>
          <div class="text-h6">清除全部历史</div>
          <div class="q-mt-sm text-body2">确定要清除所有浏览历史吗？此操作不可恢复。</div>
        </q-card-section>
        <q-card-actions align="right">
          <q-btn flat label="取消" v-close-popup />
          <q-btn flat label="清除" color="negative" :loading="clearing" @click="doClear" v-close-popup />
        </q-card-actions>
      </q-card>
    </q-dialog>
  </q-page>
</template>

<script setup lang="ts">
defineOptions({ name: 'HistoryView' });

import { ref, computed, onMounted, onActivated, watch, nextTick } from 'vue';
import { useRouter } from 'vue-router';
import { listHistory, clearHistory, deleteHistoryItems, listRules } from '@/services/api';
import { registerPageRefresh } from '@/composables/usePageRefresh';
import type { ContentItem, HistoryItem } from '@/types/content';
import type { RuleSummary } from '@/types/rule';
import EmptyState from '@/components/EmptyState.vue';
import LoadingState from '@/components/LoadingState.vue';
import ProxiedImage from '@/components/ProxiedImage.vue';
import { Notify } from 'quasar';

const router = useRouter();
registerPageRefresh(() => loadHistory(true));

const PAGE_SIZE = 20;
const items = ref<HistoryItem[]>([]);
const page = ref(0);
const loading = ref(false);
const loadingMore = ref(false);
const clearing = ref(false);
const hasMore = ref(true);
const scrollTarget = ref<Element | undefined>(undefined);
const showClearDialog = ref(false);
const showSearch = ref(false);
const searchInputRef = ref<HTMLInputElement | null>(null);
const searchQuery = ref('');
const typeFilter = ref('');

const rules = ref<RuleSummary[]>([]);

const typeOptions = [
  { value: 'Novel', label: '小说' },
  { value: 'Video', label: '视频' },
  { value: 'Comic', label: '漫画' },
  { value: 'Article', label: '文章' },
  { value: 'Music', label: '音乐' },
];

let searchTimer: ReturnType<typeof setTimeout> | null = null;
function onSearchDebounced() {
  if (searchTimer) clearTimeout(searchTimer);
  searchTimer = setTimeout(() => loadHistory(true), 400);
}

watch(showSearch, async (v) => {
  if (v) {
    await nextTick();
    searchInputRef.value?.focus();
  } else {
    searchQuery.value = '';
    loadHistory(true);
  }
});

const groupedItems = computed(() => {
  const groups: Record<string, HistoryItem[]> = {};
  const now = Date.now();
  const todayStart = new Date().setHours(0, 0, 0, 0);
  const yesterdayStart = todayStart - 86400000;
  const weekStart = todayStart - 6 * 86400000;

  for (const item of items.value) {
    const d = item.viewed_at ? new Date(item.viewed_at).getTime() : now;
    let label: string;
    if (d >= todayStart) label = '今天';
    else if (d >= yesterdayStart) label = '昨天';
    else if (d >= weekStart) label = '本周';
    else label = '更早';

    if (!groups[label]) groups[label] = [];
    groups[label].push(item);
  }
  return groups;
});

function sourceName(sourceId: string): string {
  return rules.value.find(x => x.id === sourceId)?.name ?? sourceId;
}

function formatTime(iso: string): string {
  const diff = Date.now() - new Date(iso).getTime();
  if (diff < 60000) return '刚刚';
  if (diff < 3600000) return `${Math.floor(diff / 60000)}分钟前`;
  if (diff < 86400000) return `${Math.floor(diff / 3600000)}小时前`;
  return new Date(iso).toLocaleDateString('zh-CN', { month: 'short', day: 'numeric', hour: '2-digit', minute: '2-digit' });
}

async function loadRulesData() {
  try { rules.value = await listRules(); } catch { rules.value = []; }
}

async function loadHistory(reset = true) {
  if (reset) { page.value = 0; items.value = []; hasMore.value = true; loading.value = true; }
  else { loadingMore.value = true; }
  try {
    const kw = searchQuery.value?.trim() || undefined;
    const ct = typeFilter.value || undefined;
    const newItems = await listHistory(page.value, PAGE_SIZE, kw, undefined, ct);
    if (reset) items.value = newItems; else items.value = [...items.value, ...newItems];
    hasMore.value = newItems.length >= PAGE_SIZE;
    if (newItems.length > 0) page.value += 1;
  } catch (e) {
    Notify.create({ type: 'negative', message: e instanceof Error ? e.message : '加载历史失败' });
    if (reset) items.value = [];
  } finally { loading.value = false; loadingMore.value = false; }
}

function loadMore(_index: number, done: () => void) { loadHistory(false).finally(done); }
async function onRefresh(done: () => void) { await loadHistory(true); done(); }

function goToDetail(item: ContentItem) {
  router.push({ name: 'detail', params: { sourceId: item.source_id, url: encodeURIComponent(item.url) } });
}

async function deleteHistoryItem(item: HistoryItem) {
  try {
    await deleteHistoryItems([item.history_id]);
    items.value = items.value.filter(i => i.history_id !== item.history_id);
    Notify.create({ type: 'positive', message: '已删除' });
  } catch (e) {
    Notify.create({ type: 'negative', message: e instanceof Error ? e.message : '删除失败' });
  }
}

function confirmClear() { showClearDialog.value = true; }

async function doClear() {
  clearing.value = true;
  try {
    await clearHistory();
    items.value = [];
    hasMore.value = false;
    page.value = 0;
    Notify.create({ type: 'positive', message: '历史已清除' });
  } catch (e) {
    Notify.create({ type: 'negative', message: e instanceof Error ? e.message : '清除失败' });
  } finally { clearing.value = false; }
}

onMounted(() => { loadRulesData(); loadHistory(true); });
onActivated(() => { loadRulesData(); loadHistory(true); });
</script>

<style scoped>
.history-page {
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

/* Search */
.search-area {
  padding: 0 var(--pholix-space-base) var(--pholix-space-sm);
}

.search-input-wrap {
  display: flex;
  align-items: center;
  gap: var(--pholix-space-sm);
  padding: 0 var(--pholix-space-md);
  height: 40px;
  background: var(--pholix-bg-secondary);
  border-radius: var(--pholix-radius-md);
}

.search-native-input {
  flex: 1;
  border: none;
  outline: none;
  background: transparent;
  font-size: var(--pholix-text-base);
  color: var(--pholix-text-primary);
  min-width: 0;
}
.search-native-input::placeholder {
  color: var(--pholix-text-disabled);
}

.expand-enter-active, .expand-leave-active {
  transition: max-height 0.2s ease, opacity 0.2s ease;
  overflow: hidden;
}
.expand-enter-from, .expand-leave-to {
  max-height: 0;
  opacity: 0;
}
.expand-enter-to, .expand-leave-from {
  max-height: 60px;
  opacity: 1;
}

/* Content */
.content-area { flex: 1; overflow: hidden; display: flex; flex-direction: column; }
.scroll-container { flex: 1; overflow-y: auto; min-height: 200px; }

.history-list { padding-bottom: var(--pholix-space-2xl); }

.date-group {
  padding: 0 var(--pholix-space-base);
}

.date-group + .date-group {
  margin-top: var(--pholix-space-base);
}

.date-label {
  font-size: var(--pholix-text-sm);
  font-weight: 500;
  padding: var(--pholix-space-xs) 0;
}

.history-item {
  display: flex;
  align-items: center;
  gap: var(--pholix-space-sm);
  padding: var(--pholix-space-sm) 0;
  border-bottom: 1px solid var(--pholix-divider);
  transition: background-color 0.15s ease;
}

.history-item:hover {
  background-color: var(--pholix-bg-secondary);
  margin: 0 calc(-1 * var(--pholix-space-base));
  padding-left: var(--pholix-space-base);
  padding-right: var(--pholix-space-base);
}

.item-cover {
  flex-shrink: 0;
  width: 60px;
  height: 60px;
  border-radius: var(--pholix-radius-md);
  overflow: hidden;
}

.cover-thumb {
  border-radius: var(--pholix-radius-md);
}

.cover-fallback {
  width: 60px;
  height: 60px;
  border-radius: var(--pholix-radius-md);
  background: var(--pholix-bg-secondary);
}

.item-info {
  flex: 1;
  min-width: 0;
}

.item-title {
  font-size: var(--pholix-text-base);
  font-weight: 500;
  color: var(--pholix-text-primary);
}

.item-meta {
  font-size: var(--pholix-text-sm);
  margin-top: 2px;
}

.item-menu {
  flex-shrink: 0;
}

.load-more-indicator {
  display: flex;
  justify-content: center;
  padding: var(--pholix-space-base);
}
</style>

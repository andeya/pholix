<template>
  <q-page class="browse-page">
    <!-- Fake search bar -->
    <div class="search-bar-area">
      <div class="fake-search-bar" @click="showSearch = true">
        <q-icon name="search" size="20px" class="pholix-text-secondary" />
        <span class="fake-search-text pholix-text-secondary">搜索内容...</span>
      </div>
    </div>

    <!-- Content type filter tabs -->
    <div v-if="contentTypeOptions.length > 1" class="content-type-filter-row">
      <q-chip
        v-for="opt in contentTypeOptions"
        :key="opt.value"
        :outline="contentTypeFilter !== opt.value"
        :color="contentTypeFilter === opt.value ? 'primary' : undefined"
        :text-color="contentTypeFilter === opt.value ? 'white' : undefined"
        clickable
        dense
        @click="onContentTypeClick(opt.value)"
      >
        {{ opt.label }} ({{ opt.count }})
      </q-chip>
    </div>

    <!-- Source selector -->
    <div v-if="sourceOptions.length > 0" class="source-selector-area">
      <div class="source-name" @click="showSourcePanel = true">
        <q-icon name="layers" size="18px" class="q-mr-xs" />
        <span>{{ currentSourceName }}</span>
        <q-icon name="expand_more" size="18px" class="q-ml-xs" />
      </div>
    </div>

    <!-- Category chips -->
    <div v-if="categories.length > 0" class="category-row">
      <div class="category-track">
        <q-chip
          :outline="selectedCategory !== ''"
          :color="selectedCategory === '' ? 'primary' : undefined"
          :text-color="selectedCategory === '' ? 'white' : undefined"
          clickable dense
          @click="selectedCategory = ''"
        >全部</q-chip>
        <q-chip
          v-for="cat in categories"
          :key="cat.id"
          :outline="selectedCategory !== cat.id"
          :color="selectedCategory === cat.id ? 'primary' : undefined"
          :text-color="selectedCategory === cat.id ? 'white' : undefined"
          clickable dense
          @click="selectedCategory = cat.id"
        >{{ cat.name }}</q-chip>
      </div>
    </div>

    <!-- Tab selector + layout toggle -->
    <div v-if="selectedSource" class="tab-bar">
      <q-select
        v-if="tabOptions.length > 0"
        v-model="selectedTab"
        :options="tabOptions"
        dense
        borderless
        emit-value
        map-options
        class="tab-select"
      />
      <q-space />
      <q-btn-toggle
        :model-value="effectiveMode"
        toggle-color="primary"
        :options="[
          { value: 'grid', icon: 'grid_view' },
          { value: 'list', icon: 'view_list' },
        ]"
        flat
        dense
        size="sm"
        @update:model-value="setManualMode"
      />
    </div>

    <!-- Content area -->
    <div v-if="selectedSource" class="content-area">
      <!-- Source switching overlay -->
      <transition name="fade-overlay">
        <div v-if="switchingSource && items.length > 0" class="switching-overlay">
          <LoadingState message="切换中..." />
        </div>
      </transition>

      <q-pull-to-refresh :disable="loading || !!error" @refresh="onRefresh">
        <div ref="scrollTarget" class="scroll-container">
          <!-- Loading skeleton (first load only) -->
          <LoadingState
            v-if="loading && items.length === 0 && !switchingSource"
            :skeleton="true"
            :skeleton-count="6"
            skeleton-height="180px"
          />

          <!-- Error state -->
          <ErrorState
            v-else-if="error && items.length === 0"
            :title="error"
            message="请检查网络连接或稍后重试"
            :retryable="true"
            @retry="loadInitial"
          >
            <template #actions>
              <q-btn
                v-if="selectedSource"
                outline
                color="negative"
                icon="delete_outline"
                label="删除该源"
                @click="confirmDeleteSource"
              />
            </template>
          </ErrorState>

          <!-- Empty content -->
          <EmptyState
            v-else-if="items.length === 0"
            icon="inbox"
            title="暂无内容"
            subtitle="该分类下暂无内容，试试切换其他分类"
          />

          <!-- Content grid -->
          <div
            v-else
            class="content-grid"
            :style="gridStyle"
          >
            <ContentCard
              v-for="item in items"
              :key="item.id"
              :item="item"
              :layout="effectiveMode"
            />

            <div ref="sentinelRef" class="load-more-sentinel" />
            <div v-if="hasMore && loadingMore" class="load-more-indicator">
              <q-spinner-dots color="primary" size="32px" />
            </div>
            <div v-else-if="!hasMore && items.length > 0" class="no-more-text pholix-text-secondary">
              — 我是有底线的 —
            </div>
          </div>
        </div>
      </q-pull-to-refresh>
    </div>

    <!-- No source states -->
    <EmptyState
      v-else-if="!loadingRules && sourceOptions.length === 0"
      icon="extension_off"
      title="还没有内容源"
      subtitle="导入规则源开始探索内容"
    >
      <q-btn
        color="primary"
        label="导入规则"
        icon="add"
        class="q-mt-md"
        @click="$router.push({ name: 'rules' })"
      />
    </EmptyState>
    <EmptyState
      v-else-if="!loadingRules && !selectedSource"
      icon="touch_app"
      title="选择来源"
      subtitle="从上方选择要浏览的内容来源"
    />

    <!-- Source selection bottom sheet -->
    <q-dialog v-model="showSourcePanel" position="bottom" @hide="sourceSearch = ''">
      <q-card class="source-panel">
        <q-card-section class="source-panel-header">
          <div class="source-panel-title">选择内容源</div>
          <q-btn flat round dense icon="close" @click="showSourcePanel = false" />
        </q-card-section>
        <q-card-section v-if="sourceOptions.length > 5" class="source-search-section">
          <q-input
            v-model="sourceSearch"
            dense
            outlined
            placeholder="搜索内容源..."
            clearable
            autofocus
          >
            <template #prepend>
              <q-icon name="search" size="20px" />
            </template>
          </q-input>
        </q-card-section>
        <q-card-section class="source-panel-body">
          <q-list separator>
            <q-item
              v-for="src in filteredSourceOptions"
              :key="src.id"
              clickable
              v-ripple
              :active="selectedSource === src.id"
              active-class="text-primary"
              @click="selectSource(src.id)"
            >
              <q-item-section avatar>
                <q-icon name="language" />
              </q-item-section>
              <q-item-section>
                <q-item-label>{{ src.name }}</q-item-label>
              </q-item-section>
              <q-item-section side v-if="selectedSource === src.id">
                <q-icon name="check" color="primary" />
              </q-item-section>
            </q-item>
          </q-list>
          <div v-if="sourceSearch && filteredSourceOptions.length === 0" class="no-match-text pholix-text-secondary">
            没有匹配的内容源
          </div>
        </q-card-section>
      </q-card>
    </q-dialog>

    <!-- Search Overlay -->
    <SearchOverlay v-model="showSearch" />
  </q-page>
</template>

<script setup lang="ts">
defineOptions({ name: 'BrowseView' });

import { ref, computed, watch, onMounted, onActivated, onBeforeUnmount, nextTick } from 'vue';
import { Notify, Dialog } from 'quasar';
import { listContent, getCategories, getTabs, listRules, deleteRules } from '@/services/api';
import type { ContentItem, Tab, ContentType } from '@/types/content';
import type { RuleSummary } from '@/types/rule';
import EmptyState from '@/components/EmptyState.vue';
import ErrorState from '@/components/ErrorState.vue';
import LoadingState from '@/components/LoadingState.vue';
import ContentCard from '@/components/cards/ContentCard.vue';
import SearchOverlay from '@/components/SearchOverlay.vue';
import { useSettingsStore } from '@/stores/settingsStore';
import { registerPageRefresh } from '@/composables/usePageRefresh';
import { useContentTypeFilter } from '@/composables/useContentTypeFilter';
import { useContentLayout } from '@/composables/useContentLayout';
import { useGlobalSearch } from '@/composables/useGlobalSearch';

const settingsStore = useSettingsStore();

registerPageRefresh(() => loadContent(true));

const { showSearchOverlay: showSearch } = useGlobalSearch();

const rules = ref<RuleSummary[]>([]);
const loadingRules = ref(true);
const selectedSource = ref<string | null>(null);
const showSourcePanel = ref(false);
const sourceSearch = ref('');

const { contentTypeFilter, contentTypeOptions, ruleMatchesContentType } = useContentTypeFilter(rules);

const sourceOptions = computed(() =>
  rules.value.filter((r) => r.enabled && ruleMatchesContentType(r)).map((r) => ({ id: r.id, name: r.name }))
);

const filteredSourceOptions = computed(() => {
  const q = sourceSearch.value.trim().toLowerCase();
  if (!q) return sourceOptions.value;
  return sourceOptions.value.filter(s => s.name.toLowerCase().includes(q));
});

const currentSourceName = computed(() => {
  if (!selectedSource.value) return '选择来源';
  return sourceOptions.value.find(s => s.id === selectedSource.value)?.name ?? '未知来源';
});

const currentContentType = computed<ContentType | null>(() => {
  if (!selectedSource.value) return null;
  const rule = rules.value.find(r => r.id === selectedSource.value);
  return (rule?.content_type as ContentType) ?? null;
});

const { effectiveMode, gridStyle, setManualMode, resetToAuto } = useContentLayout(currentContentType);

const categories = ref<{ id: string; name: string }[]>([]);
const selectedCategory = ref<string>('');

const tabs = ref<Tab[]>([]);
const selectedTab = ref<string>('');
const tabOptions = computed(() =>
  tabs.value.map((t) => ({ label: t.name, value: t.id }))
);

const items = ref<ContentItem[]>([]);
const page = ref(1);
const loading = ref(false);
const loadingMore = ref(false);
const switchingSource = ref(false);
const error = ref<string | null>(null);
const hasMore = ref(true);
const scrollTarget = ref<HTMLElement | null>(null);
const sentinelRef = ref<HTMLElement | null>(null);
let sentinelObserver: IntersectionObserver | null = null;
let lastLoadMoreTime = 0;

function selectSource(id: string) {
  selectedSource.value = id;
  showSourcePanel.value = false;
}

function onContentTypeClick(value: string) {
  contentTypeFilter.value = value;
  const opts = sourceOptions.value;
  if (!opts.find(o => o.id === selectedSource.value)) {
    selectedSource.value = opts.length > 0 ? opts[0].id : null;
  }
}

async function loadRulesData() {
  loadingRules.value = true;
  error.value = null;
  try {
    rules.value = await listRules();
    if (rules.value.length > 0 && !selectedSource.value) {
      const opts = sourceOptions.value;
      selectedSource.value = opts.length > 0 ? opts[0].id : null;
    }
  } catch (e) {
    error.value = e instanceof Error ? e.message : '加载规则失败';
  } finally {
    loadingRules.value = false;
  }
}

async function loadCategories() {
  if (!selectedSource.value) return;
  try {
    categories.value = await getCategories(selectedSource.value);
    selectedCategory.value = '';
  } catch {
    categories.value = [];
    selectedCategory.value = '';
  }
}

async function loadTabs() {
  if (!selectedSource.value) return;
  try {
    tabs.value = await getTabs(selectedSource.value);
    selectedTab.value = tabs.value.length > 0 ? tabs.value[0].id : '';
  } catch {
    tabs.value = [];
    selectedTab.value = '';
  }
}

async function loadContent(reset = true) {
  if (!selectedSource.value) return;
  const isSwitching = switchingSource.value;
  if (reset) {
    page.value = 1;
    hasMore.value = true;
    loading.value = true;
    if (!isSwitching) items.value = [];
  } else {
    if (loadingMore.value) return;
    loadingMore.value = true;
  }
  error.value = null;
  try {
    const category = selectedCategory.value || undefined;
    const tab = selectedTab.value || undefined;
    const newItems = await listContent(selectedSource.value, category, tab, page.value);
    if (reset) {
      items.value = newItems;
    } else {
      const existingIds = new Set(items.value.map(it => it.id));
      const uniqueNew = newItems.filter(it => !existingIds.has(it.id));
      if (uniqueNew.length === 0) {
        hasMore.value = false;
        return;
      }
      items.value = [...items.value, ...uniqueNew];
    }
    hasMore.value = newItems.length > 0;
    if (newItems.length > 0) page.value += 1;
  } catch (e) {
    error.value = e instanceof Error ? e.message : '加载内容失败';
    if (reset) items.value = [];
  } finally {
    loading.value = false;
    loadingMore.value = false;
    switchingSource.value = false;
  }
}

function loadInitial() {
  loadContent(true);
}

function onSentinelVisible() {
  if (!hasMore.value || loadingMore.value || loading.value) return;
  const now = Date.now();
  if (now - lastLoadMoreTime < 500) return;
  lastLoadMoreTime = now;
  loadContent(false);
}

async function onRefresh(done: () => void) {
  page.value = 1;
  await loadContent(true);
  done();
}

function confirmDeleteSource() {
  if (!selectedSource.value) return;
  const sourceName = sourceOptions.value.find(s => s.id === selectedSource.value)?.name ?? '该来源';
  Dialog.create({
    title: '删除来源',
    message: `确定要删除「${sourceName}」吗？删除后不可恢复。`,
    cancel: { flat: true, label: '取消' },
    ok: { color: 'negative', label: '删除' },
    persistent: true,
  }).onOk(async () => {
    try {
      await deleteRules([selectedSource.value!]);
      selectedSource.value = null;
      await loadRulesData();
      Notify.create({ type: 'positive', message: '来源已删除' });
    } catch (e) {
      Notify.create({ type: 'negative', message: e instanceof Error ? e.message : '删除失败' });
    }
  });
}

const skipFilterWatch = ref(false);
watch(selectedSource, async () => {
  if (!selectedSource.value) return;
  skipFilterWatch.value = true;
  if (items.value.length > 0) switchingSource.value = true;
  resetToAuto();
  await Promise.all([loadCategories(), loadTabs()]);
  loadContent(true);
  await nextTick();
  skipFilterWatch.value = false;
});

watch(selectedCategory, () => {
  if (skipFilterWatch.value || !selectedSource.value) return;
  loadContent(true);
});

watch(selectedTab, () => {
  if (skipFilterWatch.value || !selectedSource.value) return;
  loadContent(true);
});

onMounted(() => {
  loadRulesData();
});

onActivated(() => {
  loadRulesData();
});

function setupSentinelObserver() {
  if (sentinelObserver) { sentinelObserver.disconnect(); sentinelObserver = null; }
  const sentinel = sentinelRef.value;
  if (!sentinel) return;
  sentinelObserver = new IntersectionObserver(
    (entries) => { if (entries[0]?.isIntersecting) onSentinelVisible(); },
    { root: null, rootMargin: '0px 0px 200px 0px' },
  );
  sentinelObserver.observe(sentinel);
}

watch([sentinelRef, items], () => {
  nextTick(setupSentinelObserver);
}, { immediate: true });

onBeforeUnmount(() => {
  if (sentinelObserver) { sentinelObserver.disconnect(); sentinelObserver = null; }
});
</script>

<style scoped>
.browse-page {
  display: flex;
  flex-direction: column;
  min-height: 100%;
}

/* Search bar */
.search-bar-area {
  padding: var(--pholix-space-base) var(--pholix-space-base) var(--pholix-space-sm);
  flex-shrink: 0;
}

.fake-search-bar {
  display: flex;
  align-items: center;
  gap: var(--pholix-space-sm);
  padding: var(--pholix-space-sm) var(--pholix-space-md);
  border-radius: var(--pholix-radius-md);
  background: var(--pholix-bg-secondary);
  cursor: pointer;
  transition: background 0.2s ease;
  max-width: 480px;
}

.fake-search-bar:hover {
  background: var(--pholix-border);
}

.fake-search-text {
  font-size: var(--pholix-text-base);
}

/* Content type filter */
.content-type-filter-row {
  display: flex;
  gap: var(--pholix-space-xs);
  padding: 0 var(--pholix-space-base);
  flex-shrink: 0;
  overflow-x: auto;
  scrollbar-width: none;
}

.content-type-filter-row::-webkit-scrollbar {
  display: none;
}

/* Source selector */
.source-selector-area {
  padding: var(--pholix-space-sm) var(--pholix-space-base);
  flex-shrink: 0;
}

.source-name {
  display: inline-flex;
  align-items: center;
  padding: var(--pholix-space-xs) var(--pholix-space-sm);
  border-radius: var(--pholix-radius-sm);
  cursor: pointer;
  font-size: var(--pholix-text-base);
  font-weight: 500;
  color: var(--pholix-text-primary);
  transition: background 0.15s ease;
}

.source-name:hover {
  background: var(--pholix-bg-secondary);
}

/* Category chips */
.category-row {
  padding: var(--pholix-space-xs) var(--pholix-space-base);
  flex-shrink: 0;
  overflow: hidden;
}

.category-track {
  display: flex;
  gap: 6px;
  overflow-x: auto;
  scroll-snap-type: x proximity;
  -webkit-overflow-scrolling: touch;
  scrollbar-width: none;
  padding-bottom: 2px;
}

.category-track::-webkit-scrollbar {
  display: none;
}

.category-track .q-chip {
  flex-shrink: 0;
  scroll-snap-align: start;
}

/* Tab bar */
.tab-bar {
  display: flex;
  align-items: center;
  padding: var(--pholix-space-xs) var(--pholix-space-base);
  border-bottom: 1px solid var(--pholix-divider);
  flex-shrink: 0;
}

.tab-select {
  width: 120px;
}

/* Content area */
.content-area {
  flex: 1;
  overflow: hidden;
  display: flex;
  flex-direction: column;
  position: relative;
}

/* Source switching overlay */
.switching-overlay {
  position: absolute;
  inset: 0;
  z-index: 10;
  display: flex;
  align-items: center;
  justify-content: center;
  background: color-mix(in srgb, var(--pholix-bg-primary) 75%, transparent);
  backdrop-filter: blur(2px);
}

.fade-overlay-enter-active,
.fade-overlay-leave-active {
  transition: opacity 0.2s ease;
}

.fade-overlay-enter-from,
.fade-overlay-leave-to {
  opacity: 0;
}

.scroll-container {
  flex: 1;
  overflow-y: auto;
  min-height: 200px;
}

.content-grid {
  padding: var(--pholix-space-base);
  min-height: 0;
}

.load-more-sentinel {
  grid-column: 1 / -1;
  width: 100%;
  height: 1px;
}

.load-more-indicator,
.no-more-text {
  grid-column: 1 / -1;
  width: 100%;
  display: flex;
  justify-content: center;
  padding: var(--pholix-space-base) 0;
  font-size: var(--pholix-text-sm);
}

/* Source panel */
.source-panel {
  width: 100%;
  max-height: 60vh;
  border-radius: var(--pholix-radius-lg) var(--pholix-radius-lg) 0 0;
}

.source-panel-header {
  display: flex;
  align-items: center;
  justify-content: space-between;
}

.source-panel-title {
  font-size: var(--pholix-text-lg);
  font-weight: 600;
}

.source-search-section {
  padding-bottom: 0;
}

.source-panel-body {
  max-height: 40vh;
  overflow-y: auto;
  padding-top: 0;
}

.no-match-text {
  text-align: center;
  padding: var(--pholix-space-lg) 0;
  font-size: var(--pholix-text-sm);
}
</style>

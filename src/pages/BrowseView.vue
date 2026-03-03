<template>
  <q-page class="browse-page">
    <!-- Format filter tabs -->
    <q-tabs
      v-if="formatFilterOptions.length > 1"
      v-model="formatFilter"
      dense
      align="left"
      active-color="primary"
      indicator-color="primary"
      class="format-tabs q-px-md"
      @update:model-value="onFormatChange"
    >
      <q-tab v-for="opt in formatFilterOptions" :key="opt.value" :name="opt.value" :label="`${opt.label} (${opt.count})`" />
    </q-tabs>

    <!-- Source selector (sub-level under format tab) -->
    <div class="q-pa-md q-pb-none">
      <q-select
        v-model="selectedSource"
        :options="sourceOptions"
        option-value="id"
        option-label="name"
        emit-value
        map-options
        dense
        outlined
        label="选择来源"
        class="source-select"
        :loading="loadingRules"
      >
        <template #prepend>
          <q-icon name="source" />
        </template>
        <template #no-option>
          <q-item>
            <q-item-section class="text-grey">暂无可用来源</q-item-section>
          </q-item>
        </template>
      </q-select>
    </div>

    <!-- Category chips (horizontal scroll) -->
    <div v-if="categories.length > 0" class="category-scroll q-px-md q-py-xs">
      <div class="category-track">
        <q-chip
          :outline="selectedCategory !== ''"
          :color="selectedCategory === '' ? 'primary' : 'grey-5'"
          :text-color="selectedCategory === '' ? 'white' : 'dark'"
          clickable dense
          @click="selectedCategory = ''"
        >全部</q-chip>
        <q-chip
          v-for="cat in categories"
          :key="cat.id"
          :outline="selectedCategory !== cat.id"
          :color="selectedCategory === cat.id ? 'primary' : 'grey-5'"
          :text-color="selectedCategory === cat.id ? 'white' : 'dark'"
          clickable dense
          @click="selectedCategory = cat.id"
        >{{ cat.name }}</q-chip>
      </div>
    </div>

    <!-- Tab & view bar -->
    <div v-if="selectedSource" class="sort-bar q-px-md q-py-sm row items-center justify-between">
      <q-select
        v-if="tabOptions.length > 0"
        v-model="selectedTab"
        :options="tabOptions"
        dense
        outlined
        emit-value
        map-options
        class="sort-select"
      />
      <q-space v-else />
      <q-btn-toggle
        v-model="viewMode"
        toggle-color="primary"
        :options="[
          { label: '网格', value: 'grid', icon: 'grid_view' },
          { label: '列表', value: 'list', icon: 'view_list' },
        ]"
        unelevated
        size="sm"
      />
    </div>

    <!-- Content area -->
    <div v-if="selectedSource" class="content-area">
      <q-pull-to-refresh
        :disable="loading || !!error"
        @refresh="onRefresh"
      >
        <div
          ref="scrollTarget"
          class="scroll-container"
        >
          <!-- Loading state -->
          <LoadingState
            v-if="loading && items.length === 0"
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

          <!-- Empty state -->
          <EmptyState
            v-else-if="items.length === 0"
            icon="inbox"
            title="暂无内容"
            subtitle="该分类下暂无内容，试试切换其他分类"
          />

          <!-- Content grid/list -->
          <div
            v-else
            :class="['content-' + viewMode, 'q-pa-md']"
          >
            <q-card
              v-for="item in items"
              :key="item.id"
              class="content-card cursor-pointer"
              flat
              bordered
              @click="goToDetail(item)"
            >
              <q-card-section class="q-pa-sm">
                <div class="row" :class="viewMode === 'list' ? 'items-center no-wrap' : ''">
                  <div
                    class="cover-wrap"
                    :class="viewMode === 'list' ? 'list-cover' : 'col-12'"
                  >
                    <q-img
                      v-if="item.cover"
                      :src="item.cover"
                      :ratio="viewMode === 'grid' ? 3/4 : 3/4"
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
                      :style="viewMode === 'grid' ? 'aspect-ratio: 3/4' : 'width: 80px; aspect-ratio: 3/4'"
                    >
                      <q-icon name="article" size="32px" color="grey-6" />
                    </div>
                  </div>
                  <div
                    class="col q-pl-sm"
                    :class="viewMode === 'list' ? 'q-pt-none' : 'q-pt-sm'"
                    style="min-width: 0"
                  >
                    <div class="text-subtitle2 text-weight-medium line-clamp-2">{{ item.title }}</div>
                    <div v-if="item.author" class="text-caption text-grey-7 q-mt-xs">
                      {{ item.author }}
                    </div>
                    <div
                      v-else-if="item.description"
                      class="text-caption text-grey-6 line-clamp-2 q-mt-xs"
                    >
                      {{ item.description }}
                    </div>
                  </div>
                </div>
              </q-card-section>
            </q-card>

            <div ref="sentinelRef" class="load-more-sentinel" />
            <div v-if="hasMore && loadingMore" class="load-more-indicator">
              <q-spinner-dots color="primary" size="32px" />
            </div>
            <div v-else-if="!hasMore && items.length > 0" class="no-more-indicator text-caption text-grey-5">
              没有更多了
            </div>
          </div>
        </div>
      </q-pull-to-refresh>
    </div>

    <!-- No source selected -->
    <EmptyState
      v-else-if="!loadingRules && sourceOptions.length === 0"
      icon="extension_off"
      title="暂无可用来源"
      subtitle="请先在规则管理中添加并启用规则"
    />
    <EmptyState
      v-else-if="!loadingRules && !selectedSource"
      icon="touch_app"
      title="选择来源"
      subtitle="从上方选择要浏览的内容来源"
    />
  </q-page>
</template>

<script setup lang="ts">
defineOptions({ name: 'BrowseView' });

import { ref, computed, watch, onMounted, onBeforeUnmount, nextTick } from 'vue';
import { useRouter } from 'vue-router';
import { Notify, Dialog } from 'quasar';
import { listContent, getCategories, getTabs, listRules, deleteRules } from '@/services/api';
import type { ContentItem, Tab } from '@/types/content';
import type { RuleSummary } from '@/types/rule';
import EmptyState from '@/components/EmptyState.vue';
import ErrorState from '@/components/ErrorState.vue';
import LoadingState from '@/components/LoadingState.vue';
import { useSettingsStore } from '@/stores/settingsStore';
import { registerPageRefresh } from '@/composables/usePageRefresh';
import { useFormatFilter } from '@/composables/useFormatFilter';

const router = useRouter();
const settingsStore = useSettingsStore();

registerPageRefresh(() => loadContent(true));

// Source
const rules = ref<RuleSummary[]>([]);
const loadingRules = ref(true);
const selectedSource = ref<string | null>(null);

const { formatFilter, formatFilterOptions, ruleMatchesFormat } = useFormatFilter(rules);

const sourceOptions = computed(() =>
  rules.value.filter((r) => r.enabled && ruleMatchesFormat(r)).map((r) => ({ id: r.id, name: r.name }))
);

// Categories
const categories = ref<{ id: string; name: string }[]>([]);
const selectedCategory = ref<string>('');

// Tabs & view
const tabs = ref<Tab[]>([]);
const selectedTab = ref<string>('');
const tabOptions = computed(() =>
  tabs.value.map((t) => ({ label: t.name, value: t.id }))
);
const viewMode = ref<'grid' | 'list'>('grid');

// Content
const items = ref<ContentItem[]>([]);
const page = ref(1);
const loading = ref(false);
const loadingMore = ref(false);
const error = ref<string | null>(null);
const hasMore = ref(true);
const scrollTarget = ref<HTMLElement | null>(null);
const sentinelRef = ref<HTMLElement | null>(null);
let sentinelObserver: IntersectionObserver | null = null;

function onFormatChange() {
  const opts = sourceOptions.value;
  if (!opts.find(o => o.id === selectedSource.value)) {
    selectedSource.value = opts.length > 0 ? opts[0].id : null;
  }
}

async function loadRules() {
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
  if (reset) {
    page.value = 1;
    items.value = [];
    hasMore.value = true;
    loading.value = true;
  } else {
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
      items.value = [...items.value, ...newItems];
    }
    hasMore.value = newItems.length > 0;
    if (newItems.length > 0) page.value += 1;
  } catch (e) {
    error.value = e instanceof Error ? e.message : '加载内容失败';
    if (reset) items.value = [];
  } finally {
    loading.value = false;
    loadingMore.value = false;
  }
}

function loadInitial() {
  loadContent(true);
}

function onSentinelVisible() {
  if (!hasMore.value || loadingMore.value || loading.value) return;
  loadContent(false);
}

async function onRefresh(done: () => void) {
  page.value = 1;
  await loadContent(true);
  done();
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
      await loadRules();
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
  loadRules();
});

function setupSentinelObserver() {
  if (sentinelObserver) { sentinelObserver.disconnect(); sentinelObserver = null; }
  const sentinel = sentinelRef.value;
  const root = scrollTarget.value;
  if (!sentinel) return;
  const count = items.value.length;
  const pageSize = settingsStore.pageSize;
  let rootMarginBottom = 600;
  if (count > 0 && root) {
    rootMarginBottom = Math.round((root.scrollHeight / count) * pageSize);
  }
  sentinelObserver = new IntersectionObserver(
    (entries) => { if (entries[0]?.isIntersecting) onSentinelVisible(); },
    { root: root ?? undefined, rootMargin: `0px 0px ${rootMarginBottom}px 0px` },
  );
  sentinelObserver.observe(sentinel);
}

watch([sentinelRef, scrollTarget, items], () => {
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

.format-tabs {
  overflow-x: auto;
  flex-shrink: 0;
}
.format-tabs :deep(.q-tab) {
  min-width: auto;
  padding-left: 12px;
  padding-right: 12px;
}

.source-select {
  max-width: 320px;
}

.category-scroll {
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

.sort-bar {
  border-bottom: 1px solid rgba(0, 0, 0, 0.08);
}

.sort-select {
  width: 120px;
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

.load-more-sentinel {
  grid-column: 1 / -1;
  height: 1px;
}

.load-more-indicator,
.no-more-indicator {
  grid-column: 1 / -1;
  display: flex;
  justify-content: center;
  padding: 16px 0;
}

.content-list .content-card {
  margin-bottom: 8px;
}

.content-list .content-card:last-of-type {
  margin-bottom: 24px;
}

.content-grid .content-card {
  max-width: 160px;
}

.content-card {
  transition: box-shadow 0.2s ease;
}

.content-card:hover {
  box-shadow: 0 2px 12px rgba(0, 0, 0, 0.12);
}

.list-cover {
  flex-shrink: 0;
  width: 80px;
}

.cover-img {
  border-radius: 4px;
}

.cover-placeholder {
  border-radius: 4px;
}

.line-clamp-2 {
  display: -webkit-box;
  -webkit-line-clamp: 2;
  -webkit-box-orient: vertical;
  overflow: hidden;
}
</style>

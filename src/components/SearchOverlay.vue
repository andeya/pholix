<template>
  <q-dialog
    :model-value="modelValue"
    maximized
    transition-show="slide-up"
    transition-hide="slide-down"
    transition-duration="300"
    @update:model-value="$emit('update:modelValue', $event)"
  >
    <q-card class="search-overlay-card column no-wrap">
      <!-- Header: search input -->
      <div class="search-header">
        <div class="search-input-row">
          <q-btn flat round dense icon="arrow_back" @click="close" />
          <div class="search-input-wrap">
            <q-icon name="search" size="20px" class="search-icon" />
            <input
              ref="searchInputRef"
              v-model="keyword"
              type="text"
              class="search-native-input"
              placeholder="搜索小说、视频、漫画..."
              @keyup.enter="doSearch"
            />
            <q-btn
              v-if="keyword"
              flat round dense
              icon="close"
              size="sm"
              class="clear-btn"
              @click="clearSearch"
            />
          </div>
          <q-btn
            flat round dense
            icon="search"
            color="primary"
            :loading="loading"
            @click="handleSearch"
          />
        </div>

        <!-- Loading bar -->
        <q-linear-progress
          v-if="loading"
          indeterminate
          color="primary"
          size="2px"
          class="search-progress"
        />
      </div>

      <!-- Content type filter -->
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
          {{ opt.label }}
        </q-chip>
      </div>

      <!-- Source filter -->
      <div v-if="searchableSourceOptions.length > 1" class="source-filter-row">
        <q-chip
          :outline="!isAllSources"
          :color="isAllSources ? 'primary' : undefined"
          :text-color="isAllSources ? 'white' : undefined"
          clickable
          dense
          size="sm"
          @click="selectAllSources"
        >
          全部来源
        </q-chip>
        <q-chip
          v-for="src in searchableSourceOptions"
          :key="src.id"
          :outline="!selectedSourceIds.has(src.id)"
          :color="selectedSourceIds.has(src.id) ? 'primary' : undefined"
          :text-color="selectedSourceIds.has(src.id) ? 'white' : undefined"
          clickable
          dense
          size="sm"
          @click="toggleSource(src.id)"
        >
          {{ src.name }}
        </q-chip>
      </div>

      <!-- Content area -->
      <div class="col search-content">
        <!-- Search history -->
        <div v-if="!hasSearched && searchHistory.length > 0" class="history-section">
          <div class="history-header">
            <span class="history-label">搜索历史</span>
            <q-btn flat dense size="sm" label="清除" class="clear-history-btn" @click="clearSearchHistory" />
          </div>
          <div class="history-chips">
            <q-chip
              v-for="kw in searchHistory"
              :key="kw"
              clickable
              outline
              size="sm"
              class="history-chip"
              @click="keyword = kw; doSearch()"
            >
              {{ kw }}
            </q-chip>
          </div>
        </div>

        <!-- Empty: initial -->
        <EmptyState
          v-if="!loading && !hasSearched && searchHistory.length === 0"
          icon="search"
          title="输入关键词搜索"
          subtitle="在搜索框中输入关键词，按回车或点击搜索按钮"
        />

        <!-- Loading (no results yet) -->
        <LoadingState v-if="loading && results.length === 0" message="正在搜索..." />

        <!-- No results -->
        <EmptyState
          v-if="!loading && hasSearched && results.length === 0"
          icon="search_off"
          title="未找到相关内容"
          subtitle="尝试更换关键词或切换内容类型"
        />

        <!-- Result status bar -->
        <div v-if="hasSearched && (results.length > 0 || loading)" class="result-status-bar">
          <span class="result-count">
            <template v-if="loading">
              正在搜索 {{ completedCount }}/{{ totalSourceCount }} 个来源，已找到 {{ results.length }} 条结果
            </template>
            <template v-else>
              找到 {{ results.length }} 条结果
            </template>
          </span>
          <q-btn-toggle
            v-model="displayMode"
            toggle-color="primary"
            :options="[
              { value: 'mixed', icon: 'view_list' },
              { value: 'grouped', icon: 'view_agenda' },
            ]"
            flat
            dense
            size="xs"
          />
        </div>

        <!-- Mixed mode results -->
        <q-virtual-scroll
          v-if="results.length > 0 && displayMode === 'mixed'"
          :items="results"
          v-slot="{ item }"
          class="results-scroll"
        >
          <div class="result-item">
            <div class="result-row">
              <div class="result-card">
                <ContentCard :item="item" layout="list" />
              </div>
              <q-badge
                :color="getSourceBadgeColor(item.source_id)"
                text-color="white"
                class="source-badge"
                :label="getSourceName(item.source_id)"
              />
            </div>
          </div>
        </q-virtual-scroll>

        <!-- Grouped mode results -->
        <div v-if="results.length > 0 && displayMode === 'grouped'" class="results-scroll grouped-results">
          <div v-for="group in groupedResults" :key="group.sourceId" class="result-group">
            <div class="group-header">
              <span class="group-name">{{ group.sourceName }}</span>
              <span class="group-count">{{ group.items.length }} 条</span>
            </div>
            <div v-for="item in group.items" :key="item.id" class="result-item">
              <div class="result-card">
                <ContentCard :item="item" layout="list" />
              </div>
            </div>
          </div>
        </div>
      </div>
    </q-card>
  </q-dialog>
</template>

<script setup lang="ts">
import { ref, watch, nextTick, onBeforeUnmount } from 'vue';
import { useRouter } from 'vue-router';
import { useSearchOverlay } from '@/composables/useSearchOverlay';
import ContentCard from '@/components/cards/ContentCard.vue';
import EmptyState from '@/components/EmptyState.vue';
import LoadingState from '@/components/LoadingState.vue';

const props = defineProps<{
  modelValue: boolean;
}>();

const emit = defineEmits<{
  'update:modelValue': [value: boolean];
}>();

const router = useRouter();
const searchInputRef = ref<HTMLInputElement | null>(null);
const shakeInput = ref(false);

const {
  keyword,
  results,
  loading,
  hasSearched,
  searchHistory,
  contentTypeFilter,
  contentTypeOptions,
  searchableSourceOptions,
  selectedSourceIds,
  isAllSources,
  toggleSource,
  selectAllSources,
  searchingCount,
  completedCount,
  totalSourceCount,
  displayMode,
  groupedResults,
  getSourceName,
  doSearch,
  doSearchIfHasKeyword,
  clearSearch,
  clearSearchHistory,
  init,
} = useSearchOverlay();

function getSourceBadgeColor(sourceId: string): string {
  const name = getSourceName(sourceId).toLowerCase();
  if (name.includes('tvbox')) return 'secondary';
  if (name.includes('legado')) return 'accent';
  return 'primary';
}

function onContentTypeClick(value: string) {
  contentTypeFilter.value = value;
  doSearchIfHasKeyword();
}

function handleSearch() {
  if (!keyword.value?.trim()) {
    shakeInput.value = true;
    setTimeout(() => { shakeInput.value = false; }, 500);
    return;
  }
  doSearch();
}

watch(() => props.modelValue, async (open) => {
  if (open) {
    await init();
    await nextTick();
    searchInputRef.value?.focus();
  }
});

function close() {
  emit('update:modelValue', false);
}

const removeAfterEach = router.afterEach(() => {
  emit('update:modelValue', false);
});

onBeforeUnmount(() => {
  removeAfterEach();
});
</script>

<style scoped>
.search-overlay-card {
  height: 100%;
  background-color: var(--pholix-bg-primary);
}

.search-header {
  flex-shrink: 0;
  padding: var(--pholix-space-md) var(--pholix-space-base);
  border-bottom: 1px solid var(--pholix-divider);
}

.search-input-row {
  display: flex;
  align-items: center;
  gap: var(--pholix-space-sm);
}

.search-input-wrap {
  flex: 1;
  display: flex;
  align-items: center;
  gap: var(--pholix-space-sm);
  padding: 0 var(--pholix-space-md);
  height: 44px;
  background: var(--pholix-bg-surface);
  border-radius: var(--pholix-radius-md);
  border: 1px solid var(--pholix-border);
  max-width: 600px;
  transition: border-color 0.2s ease;
}

.search-input-wrap:focus-within {
  border-color: var(--q-primary);
}

.search-icon {
  color: var(--pholix-text-secondary);
  flex-shrink: 0;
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

.clear-btn {
  flex-shrink: 0;
}

.search-progress {
  position: absolute;
  bottom: 0;
  left: 0;
  right: 0;
}

/* Content type filter */
.content-type-filter-row {
  display: flex;
  gap: var(--pholix-space-xs);
  padding: var(--pholix-space-sm) var(--pholix-space-base);
  flex-shrink: 0;
  overflow-x: auto;
  scrollbar-width: none;
  border-bottom: 1px solid var(--pholix-divider);
}

.content-type-filter-row::-webkit-scrollbar {
  display: none;
}

/* Source filter */
.source-filter-row {
  display: flex;
  gap: var(--pholix-space-xs);
  padding: var(--pholix-space-xs) var(--pholix-space-base);
  flex-shrink: 0;
  overflow-x: auto;
  scrollbar-width: none;
  border-bottom: 1px solid var(--pholix-divider);
}

.source-filter-row::-webkit-scrollbar {
  display: none;
}

/* Result status bar */
.result-status-bar {
  display: flex;
  align-items: center;
  justify-content: space-between;
  padding: var(--pholix-space-xs) var(--pholix-space-base);
  flex-shrink: 0;
  border-bottom: 1px solid var(--pholix-divider);
}

.result-count {
  font-size: var(--pholix-text-sm);
  color: var(--pholix-text-secondary);
}

/* Content */
.search-content {
  overflow-y: auto;
}

/* History */
.history-section {
  padding: var(--pholix-space-base);
}

.history-header {
  display: flex;
  align-items: center;
  justify-content: space-between;
  margin-bottom: var(--pholix-space-sm);
}

.history-label {
  font-size: var(--pholix-text-sm);
  color: var(--pholix-text-secondary);
}

.clear-history-btn {
  color: var(--pholix-text-secondary);
  font-size: var(--pholix-text-sm);
}

.history-chips {
  display: flex;
  flex-wrap: wrap;
  gap: var(--pholix-space-xs);
}

.history-chip {
  border-radius: var(--pholix-radius-full);
}

/* Results */
.results-scroll {
  height: 100%;
}

.result-item {
  padding: var(--pholix-space-sm) var(--pholix-space-base);
  border-bottom: 1px solid var(--pholix-divider);
}

.result-row {
  display: flex;
  align-items: center;
}

.result-card {
  flex: 1;
  min-width: 0;
}

.source-badge {
  flex-shrink: 0;
  margin-left: var(--pholix-space-sm);
  font-size: 10px;
}

/* Grouped mode */
.grouped-results {
  overflow-y: auto;
}

.result-group {
  margin-bottom: var(--pholix-space-sm);
}

.group-header {
  display: flex;
  align-items: center;
  justify-content: space-between;
  padding: var(--pholix-space-sm) var(--pholix-space-base);
  background: var(--pholix-bg-secondary);
  position: sticky;
  top: 0;
  z-index: 1;
}

.group-name {
  font-size: var(--pholix-text-sm);
  font-weight: 600;
  color: var(--pholix-text-primary);
}

.group-count {
  font-size: var(--pholix-text-xs);
  color: var(--pholix-text-secondary);
}

/* Shake animation */
@keyframes shake {
  0%, 100% { transform: translateX(0); }
  20%, 60% { transform: translateX(-6px); }
  40%, 80% { transform: translateX(6px); }
}

.shake {
  animation: shake 0.4s ease;
}
</style>

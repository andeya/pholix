<template>
  <q-dialog
    :model-value="modelValue"
    maximized
    transition-show="slide-up"
    transition-hide="slide-down"
    @update:model-value="$emit('update:modelValue', $event)"
  >
    <q-card class="search-overlay-card column no-wrap">
      <!-- Header: search input -->
      <div class="search-header q-pa-md">
        <div class="row items-center no-wrap q-gutter-x-sm">
          <q-btn flat round dense icon="arrow_back" @click="close" />
          <q-input
            ref="searchInputRef"
            v-model="keyword"
            dense
            outlined
            placeholder="搜索内容..."
            class="col search-input"
            clearable
            @keyup.enter="doSearch"
            @clear="clearSearch"
          >
            <template #append>
              <q-btn
                flat round dense
                icon="search"
                color="primary"
                :loading="loading"
                @click="doSearch"
              />
            </template>
          </q-input>
        </div>
      </div>

      <!-- Format filter tabs -->
      <q-tabs
        v-if="formatFilterOptions.length > 1"
        v-model="formatFilter"
        dense
        align="left"
        active-color="primary"
        indicator-color="primary"
        class="format-tabs q-px-md"
        @update:model-value="doSearchIfHasKeyword"
      >
        <q-tab
          v-for="opt in formatFilterOptions"
          :key="opt.value"
          :name="opt.value"
          :label="`${opt.label} (${opt.count})`"
        />
      </q-tabs>

      <!-- Content area -->
      <div class="col search-content">
        <!-- Search history (when no results) -->
        <div v-if="!hasSearched && searchHistory.length > 0" class="q-pa-md">
          <div class="row items-center justify-between q-mb-sm">
            <span class="text-caption text-grey-7">最近搜索</span>
            <q-btn flat dense size="sm" label="清除" color="grey-6" @click="clearSearchHistory" />
          </div>
          <div class="row q-gutter-xs">
            <q-chip
              v-for="kw in searchHistory"
              :key="kw"
              clickable
              size="sm"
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

        <!-- Loading -->
        <LoadingState v-if="loading && results.length === 0" message="正在搜索..." />

        <!-- Empty: no results -->
        <EmptyState
          v-if="!loading && hasSearched && results.length === 0"
          icon="search_off"
          title="暂无结果"
          subtitle="试试其他关键词"
        />

        <!-- Results -->
        <q-virtual-scroll
          v-if="results.length > 0"
          :items="results"
          v-slot="{ item }"
          class="results-scroll"
        >
          <div class="result-item q-px-md q-py-xs">
            <div class="row items-center no-wrap">
              <div class="col" style="min-width: 0">
                <ContentCard :item="item" layout="list" />
              </div>
              <q-chip
                dense size="sm" color="grey-4" text-color="grey-8"
                class="q-ml-sm source-chip"
                :label="getSourceName(item.source_id)"
              />
            </div>
          </div>
        </q-virtual-scroll>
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
const searchInputRef = ref<{ focus: () => void } | null>(null);

const {
  keyword,
  results,
  loading,
  hasSearched,
  searchHistory,
  formatFilter,
  formatFilterOptions,
  getSourceName,
  doSearch,
  doSearchIfHasKeyword,
  clearSearch,
  clearSearchHistory,
  init,
} = useSearchOverlay();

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
}

.search-header {
  flex-shrink: 0;
  border-bottom: 1px solid rgba(0, 0, 0, 0.08);
}

.search-input {
  max-width: 600px;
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

.search-content {
  overflow-y: auto;
}

.results-scroll {
  height: 100%;
}

.result-item + .result-item {
  border-top: 1px solid rgba(0, 0, 0, 0.04);
}

.source-chip {
  flex-shrink: 0;
  font-size: 11px;
}
</style>

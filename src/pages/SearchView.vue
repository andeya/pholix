<template>
  <q-page class="search-page">
    <!-- Search bar -->
    <div class="search-bar q-pa-md">
      <q-input
        v-model="keyword"
        dense
        outlined
        placeholder="搜索内容..."
        class="search-input"
        clearable
        @keyup.enter="doSearch"
      >
        <template #prepend>
          <q-icon name="search" />
        </template>
        <template #append>
          <q-btn
            flat
            round
            dense
            icon="search"
            color="primary"
            :loading="loading"
            @click="doSearch"
          />
        </template>
      </q-input>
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
      <q-tab v-for="opt in formatFilterOptions" :key="opt.value" :name="opt.value" :label="`${opt.label} (${opt.count})`" />
    </q-tabs>

    <!-- Search history chips -->
    <div v-if="searchHistory.length > 0" class="history-section q-px-md q-pb-sm">
      <div class="text-caption text-grey-7 q-mb-xs">最近搜索</div>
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

    <!-- Results -->
    <q-pull-to-refresh :disable="loading || !hasSearched" @refresh="onRefresh">
    <div class="results-area">
      <!-- Loading -->
      <div v-if="loading && results.length === 0" class="flex flex-center q-pa-xl">
        <q-spinner-dots color="primary" size="40px" />
      </div>

      <!-- Empty state -->
      <EmptyState
        v-else-if="!loading && !hasSearched"
        icon="search"
        title="输入关键词搜索"
        subtitle="在搜索框中输入关键词，按回车或点击搜索按钮"
      />

      <EmptyState
        v-else-if="!loading && hasSearched && results.length === 0"
        icon="search_off"
        title="暂无结果"
        subtitle="试试其他关键词"
      />

      <!-- Results list -->
      <div v-else-if="results.length > 0" ref="scrollTarget" class="result-scroll">
        <q-list class="result-list">
          <q-item
            v-for="item in visibleResults"
            :key="item.id"
            clickable
            v-ripple
            @click="goToDetail(item)"
          >
            <q-item-section avatar>
              <q-img
                v-if="item.cover"
                :src="item.cover"
                ratio="1"
                class="cover-thumb"
              >
                <template #error>
                  <div class="absolute-full flex flex-center bg-grey-3">
                    <q-icon name="image_not_supported" size="24px" color="grey-6" />
                  </div>
                </template>
              </q-img>
              <div
                v-else
                class="cover-placeholder flex flex-center bg-grey-3"
              >
                <q-icon name="article" size="24px" color="grey-6" />
              </div>
            </q-item-section>
            <q-item-section>
              <q-item-label>{{ item.title }}</q-item-label>
              <q-item-label v-if="item.author" caption>
                {{ item.author }}
              </q-item-label>
            </q-item-section>
            <q-item-section side>
              <q-chip dense size="sm" color="grey-4">
                {{ getSourceName(item.source_id) }}
              </q-chip>
            </q-item-section>
          </q-item>
        </q-list>
        <q-infinite-scroll
          :offset="300"
          :disable="visibleCount >= results.length"
          :scroll-target="scrollTarget"
          @load="showMore"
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
  </q-page>
</template>

<script setup lang="ts">
defineOptions({ name: 'SearchView' });

import { ref, computed, onMounted } from 'vue';
import { useRouter } from 'vue-router';
import { Notify } from 'quasar';
import { search, listRules } from '@/services/api';
import { useSettingsStore } from '@/stores/settingsStore';
import { registerPageRefresh } from '@/composables/usePageRefresh';
import { useFormatFilter } from '@/composables/useFormatFilter';
import type { ContentItem } from '@/types/content';
import type { RuleSummary } from '@/types/rule';
import EmptyState from '@/components/EmptyState.vue';

const router = useRouter();
const settingsStore = useSettingsStore();

registerPageRefresh(async () => {
  if (keyword.value.trim()) await doSearch();
});

const keyword = ref('');
const results = ref<ContentItem[]>([]);
const visibleCount = ref(0);
const loading = ref(false);
const hasSearched = ref(false);
const rules = ref<RuleSummary[]>([]);
const { formatFilter, formatFilterOptions, ruleMatchesFormat } = useFormatFilter(rules);
const scrollTarget = ref<Element | undefined>(undefined);

const visibleResults = computed(() => results.value.slice(0, visibleCount.value));

const SEARCH_HISTORY_KEY = 'pholix_search_history';
const MAX_HISTORY = 20;

const searchHistory = ref<string[]>([]);

function loadSearchHistory() {
  try {
    const raw = localStorage.getItem(SEARCH_HISTORY_KEY);
    if (raw) {
      const arr = JSON.parse(raw) as string[];
      searchHistory.value = Array.isArray(arr) ? arr.slice(0, MAX_HISTORY) : [];
    } else {
      searchHistory.value = [];
    }
  } catch {
    searchHistory.value = [];
  }
}

function saveSearchHistory(kw: string) {
  if (!kw.trim()) return;
  const trimmed = kw.trim();
  const prev = searchHistory.value.filter((h) => h !== trimmed);
  searchHistory.value = [trimmed, ...prev].slice(0, MAX_HISTORY);
  try {
    localStorage.setItem(SEARCH_HISTORY_KEY, JSON.stringify(searchHistory.value));
  } catch {
    // ignore
  }
}

const sourceNameMap = computed(() => {
  const m = new Map<string, string>();
  rules.value.forEach((r) => m.set(r.id, r.name));
  return m;
});

function getSourceName(sourceId: string): string {
  return sourceNameMap.value.get(sourceId) ?? sourceId;
}

function doSearchIfHasKeyword() {
  if (keyword.value.trim()) doSearch();
}

async function doSearch() {
  const kw = keyword.value.trim();
  if (!kw) return;

  loading.value = true;
  hasSearched.value = true;
  results.value = [];
  visibleCount.value = 0;
  try {
    const filteredSourceIds = formatFilter.value
      ? rules.value.filter(r => ruleMatchesFormat(r)).map(r => r.id)
      : undefined;
    results.value = await search(kw, filteredSourceIds);
    visibleCount.value = Math.min(settingsStore.pageSize, results.value.length);
    saveSearchHistory(kw);
  } catch (e) {
    results.value = [];
    Notify.create({
      type: 'negative',
      message: e instanceof Error ? e.message : '搜索失败',
    });
  } finally {
    loading.value = false;
  }
}

async function onRefresh(done: () => void) {
  if (keyword.value.trim()) await doSearch();
  done();
}

function showMore(_index: number, done: () => void) {
  visibleCount.value = Math.min(visibleCount.value + settingsStore.pageSize, results.value.length);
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

async function loadRules() {
  try {
    rules.value = await listRules();
  } catch {
    rules.value = [];
  }
}

onMounted(() => {
  loadSearchHistory();
  loadRules();
});
</script>

<style scoped>
.search-page {
  display: flex;
  flex-direction: column;
  min-height: 100%;
}

.format-tabs { overflow-x: auto; flex-shrink: 0; }
.format-tabs :deep(.q-tab) { min-width: auto; padding-left: 12px; padding-right: 12px; }

.search-bar {
  flex-shrink: 0;
  border-bottom: 1px solid rgba(0, 0, 0, 0.08);
}

.search-input {
  max-width: 480px;
}

.history-section {
  flex-shrink: 0;
}

.results-area {
  flex: 1;
  overflow-y: auto;
}

.result-scroll {
  flex: 1;
  overflow-y: auto;
  min-height: 200px;
}

.result-list {
  padding: 0 16px 24px;
}

.cover-thumb {
  width: 56px;
  height: 56px;
  border-radius: 6px;
}

.cover-placeholder {
  width: 56px;
  height: 56px;
  border-radius: 6px;
}
</style>

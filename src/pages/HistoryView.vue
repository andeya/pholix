<template>
  <q-page class="history-page">
    <!-- Format filter tabs -->
    <q-tabs
      v-if="formatFilterOptions.length > 1"
      v-model="formatFilter"
      dense
      align="left"
      active-color="primary"
      indicator-color="primary"
      class="format-tabs q-px-md"
      @update:model-value="() => loadHistory(true)"
    >
      <q-tab v-for="opt in formatFilterOptions" :key="opt.value" :name="opt.value" :label="`${opt.label} (${opt.count})`" />
    </q-tabs>

    <div class="q-pa-md">
      <div class="row items-center justify-between q-mb-md">
        <div class="text-h5">浏览历史</div>
        <q-btn
          v-if="items.length > 0 && !searchQuery"
          flat
          label="清除全部"
          icon="delete_sweep"
          color="grey-7"
          :loading="clearing"
          @click="confirmClear"
        />
      </div>

      <q-input
        v-model="searchQuery"
        dense
        outlined
        rounded
        placeholder="搜索浏览历史"
        class="q-mb-md"
        clearable
        debounce="400"
        @update:model-value="onSearch"
      >
        <template #prepend>
          <q-icon name="search" />
        </template>
      </q-input>

      <q-pull-to-refresh :disable="loading" @refresh="onRefresh">
      <div ref="scrollTarget" class="scroll-container">
        <LoadingState
          v-if="loading && items.length === 0"
          :skeleton="true"
          :skeleton-count="8"
          skeleton-height="72px"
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
            <div class="date-group q-mb-md">
              <div class="text-caption text-grey-6 q-mb-sm">{{ dateKey }}</div>
              <q-list separator>
                <q-item
                  v-for="item in group"
                  :key="item.id"
                  clickable
                  v-ripple
                  @click="goToDetail(item)"
                >
                  <q-item-section avatar>
                    <q-img
                      v-if="item.cover"
                      :src="item.cover"
                      :ratio="1"
                      class="cover-thumb"
                      style="width: 48px; height: 48px; border-radius: 4px"
                      loading="lazy"
                    >
                      <template #error>
                        <div class="absolute-full flex flex-center bg-grey-3">
                          <q-icon name="image_not_supported" size="24px" color="grey-6" />
                        </div>
                      </template>
                    </q-img>
                    <div
                      v-else
                      class="flex flex-center bg-grey-3"
                      style="width: 48px; height: 48px; border-radius: 4px"
                    >
                      <q-icon name="article" size="24px" color="grey-6" />
                    </div>
                  </q-item-section>
                  <q-item-section>
                    <q-item-label>{{ item.title }}</q-item-label>
                    <q-item-label caption>
                      {{ sourceName(item.source_id) || item.source_id }}
                      <span v-if="item.updated_at"> · {{ formatTime(item.updated_at) }}</span>
                    </q-item-label>
                  </q-item-section>
                  <q-item-section side>
                    <q-icon name="chevron_right" color="grey-5" />
                  </q-item-section>
                </q-item>
              </q-list>
            </div>
          </template>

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

    <!-- Clear all confirm -->
    <q-dialog v-model="showClearDialog" persistent>
      <q-card style="min-width: 320px">
        <q-card-section>
          <div class="text-h6">清除全部历史</div>
          <div class="q-mt-sm text-body2">确定要清除所有浏览历史吗？此操作不可恢复。</div>
        </q-card-section>
        <q-card-actions align="right">
          <q-btn flat label="取消" color="grey" v-close-popup />
          <q-btn flat label="清除" color="negative" :loading="clearing" @click="doClear" v-close-popup />
        </q-card-actions>
      </q-card>
    </q-dialog>
  </q-page>
</template>

<script setup lang="ts">
defineOptions({ name: 'HistoryView' });

import { ref, computed, onMounted, onActivated } from 'vue';
import { useRouter } from 'vue-router';
import { listHistory, clearHistory, listRules } from '@/services/api';
import { registerPageRefresh } from '@/composables/usePageRefresh';
import { useFormatFilter } from '@/composables/useFormatFilter';
import type { ContentItem } from '@/types/content';
import type { RuleSummary } from '@/types/rule';
import EmptyState from '@/components/EmptyState.vue';
import LoadingState from '@/components/LoadingState.vue';
import { Notify } from 'quasar';

const router = useRouter();

registerPageRefresh(() => loadHistory(true));

const PAGE_SIZE = 20;

const items = ref<ContentItem[]>([]);
const page = ref(0);
const loading = ref(false);
const loadingMore = ref(false);
const clearing = ref(false);
const hasMore = ref(true);
const scrollTarget = ref<Element | undefined>(undefined);
const showClearDialog = ref(false);

const rules = ref<RuleSummary[]>([]);
const { formatFilter, formatFilterOptions } = useFormatFilter(rules);
const searchQuery = ref('');

const groupedItems = computed(() => {
  const groups: Record<string, ContentItem[]> = {};
  const today = new Date().toDateString();
  const yesterday = new Date(Date.now() - 86400000).toDateString();

  for (const item of items.value) {
    const d = item.updated_at ? new Date(item.updated_at) : new Date();
    const dateStr = d.toDateString();
    let label: string;
    if (dateStr === today) label = '今天';
    else if (dateStr === yesterday) label = '昨天';
    else label = d.toLocaleDateString('zh-CN', { year: 'numeric', month: 'long', day: 'numeric' });

    if (!groups[label]) groups[label] = [];
    groups[label].push(item);
  }
  return groups;
});

function sourceName(sourceId: string): string {
  const r = rules.value.find((x) => x.id === sourceId);
  return r?.name ?? '';
}

function formatTime(iso: string): string {
  const d = new Date(iso);
  const now = new Date();
  const diff = now.getTime() - d.getTime();
  if (diff < 60000) return '刚刚';
  if (diff < 3600000) return `${Math.floor(diff / 60000)} 分钟前`;
  if (diff < 86400000) return `${Math.floor(diff / 3600000)} 小时前`;
  return d.toLocaleDateString('zh-CN', { month: 'short', day: 'numeric', hour: '2-digit', minute: '2-digit' });
}

async function loadRules() {
  try {
    rules.value = await listRules();
  } catch {
    rules.value = [];
  }
}

async function loadHistory(reset = true) {
  if (reset) {
    page.value = 0;
    items.value = [];
    hasMore.value = true;
    loading.value = true;
  } else {
    loadingMore.value = true;
  }
  try {
    const kw = searchQuery.value?.trim() || undefined;
    const originFmt = formatFilter.value || undefined;
    const newItems = await listHistory(page.value, PAGE_SIZE, kw, originFmt);
    if (reset) {
      items.value = newItems;
    } else {
      items.value = [...items.value, ...newItems];
    }
    hasMore.value = newItems.length >= PAGE_SIZE;
    if (newItems.length > 0) page.value += 1;
  } catch (e) {
    Notify.create({
      type: 'negative',
      message: e instanceof Error ? e.message : '加载历史失败',
    });
    if (reset) items.value = [];
  } finally {
    loading.value = false;
    loadingMore.value = false;
  }
}

function loadMore(_index: number, done: () => void) {
  loadHistory(false).finally(done);
}

async function onRefresh(done: () => void) {
  await loadHistory(true);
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

function onSearch() {
  loadHistory(true);
}

function confirmClear() {
  showClearDialog.value = true;
}

async function doClear() {
  clearing.value = true;
  try {
    await clearHistory();
    items.value = [];
    hasMore.value = false;
    page.value = 0;
    Notify.create({ type: 'positive', message: '历史已清除' });
  } catch (e) {
    Notify.create({
      type: 'negative',
      message: e instanceof Error ? e.message : '清除失败',
    });
  } finally {
    clearing.value = false;
  }
}

onMounted(() => {
  loadRules();
  loadHistory(true);
});

onActivated(() => {
  loadRules();
  loadHistory(true);
});
</script>

<style scoped>
.history-page {
  display: flex;
  flex-direction: column;
  min-height: 100%;
}

.format-tabs { overflow-x: auto; flex-shrink: 0; }
.format-tabs :deep(.q-tab) { min-width: auto; padding-left: 12px; padding-right: 12px; }

.scroll-container {
  flex: 1;
  overflow-y: auto;
  min-height: 200px;
}

.history-list {
  padding-bottom: 24px;
}

.cover-thumb {
  border-radius: 4px;
}
</style>

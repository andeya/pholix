import { ref, computed, watch } from 'vue';
import { search as apiSearch, listRules } from '@/services/api';
import { useContentTypeFilter } from '@/composables/useContentTypeFilter';
import type { ContentItem } from '@/types/content';
import type { RuleSummary } from '@/types/rule';

const SEARCH_HISTORY_KEY = 'pholix_search_history';
const MAX_HISTORY = 20;
const MAX_CONCURRENCY = 5;

const keyword = ref('');
const results = ref<ContentItem[]>([]);
const hasSearched = ref(false);
const rules = ref<RuleSummary[]>([]);
const searchHistory = ref<string[]>([]);
let rulesLoaded = false;

const searchingCount = ref(0);
const completedCount = ref(0);
const totalSourceCount = ref(0);
const loading = computed(() => searchingCount.value > 0);

const selectedSourceIds = ref<Set<string>>(new Set());
const isAllSources = computed(() => selectedSourceIds.value.size === 0);

type DisplayMode = 'mixed' | 'grouped';
const displayMode = ref<DisplayMode>('mixed');

let searchAbortController: AbortController | null = null;

const { contentTypeFilter, contentTypeOptions, ruleMatchesContentType } = useContentTypeFilter(rules);

const searchableSourceOptions = computed(() =>
  rules.value
    .filter(r => r.enabled && r.has_search && ruleMatchesContentType(r))
    .map(r => ({ id: r.id, name: r.name }))
);

watch(contentTypeFilter, () => {
  selectedSourceIds.value = new Set();
});

const sourceNameMap = computed(() => {
  const m = new Map<string, string>();
  rules.value.forEach((r) => m.set(r.id, r.name));
  return m;
});

function getSourceName(sourceId: string): string {
  return sourceNameMap.value.get(sourceId) ?? sourceId;
}

const groupedResults = computed(() => {
  const groups = new Map<string, ContentItem[]>();
  for (const item of results.value) {
    const list = groups.get(item.source_id);
    if (list) list.push(item);
    else groups.set(item.source_id, [item]);
  }
  return Array.from(groups.entries()).map(([sourceId, items]) => ({
    sourceId,
    sourceName: getSourceName(sourceId),
    items,
  }));
});

function toggleSource(id: string) {
  const next = new Set(selectedSourceIds.value);
  if (next.has(id)) {
    next.delete(id);
    if (next.size === 0) {
      selectedSourceIds.value = new Set();
      return;
    }
  } else {
    next.add(id);
  }
  selectedSourceIds.value = next;
}

function selectAllSources() {
  selectedSourceIds.value = new Set();
}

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
  } catch { /* ignore */ }
}

function clearSearchHistory() {
  searchHistory.value = [];
  try {
    localStorage.removeItem(SEARCH_HISTORY_KEY);
  } catch { /* ignore */ }
}

async function loadRules() {
  if (rulesLoaded) return;
  try {
    rules.value = await listRules();
    rulesLoaded = true;
  } catch {
    rules.value = [];
  }
}

async function doSearch() {
  const kw = keyword.value.trim();
  if (!kw) return;

  if (searchAbortController) searchAbortController.abort();
  searchAbortController = new AbortController();
  const signal = searchAbortController.signal;

  hasSearched.value = true;
  results.value = [];

  const sourceIds = isAllSources.value
    ? searchableSourceOptions.value.map(s => s.id)
    : Array.from(selectedSourceIds.value);

  if (sourceIds.length === 0) {
    searchingCount.value = 0;
    completedCount.value = 0;
    totalSourceCount.value = 0;
    return;
  }

  totalSourceCount.value = sourceIds.length;
  completedCount.value = 0;
  searchingCount.value = sourceIds.length;

  saveSearchHistory(kw);

  const queue = [...sourceIds];
  let active = 0;
  let queueIdx = 0;

  await new Promise<void>((resolve) => {
    function next() {
      if (signal.aborted) { resolve(); return; }
      while (active < MAX_CONCURRENCY && queueIdx < queue.length) {
        const sid = queue[queueIdx++];
        active++;
        apiSearch(kw, [sid])
          .then((items) => {
            if (!signal.aborted && items.length > 0) {
              results.value = [...results.value, ...items];
            }
          })
          .catch(() => { /* ignore per-source errors */ })
          .finally(() => {
            active--;
            if (!signal.aborted) {
              completedCount.value++;
              searchingCount.value = Math.max(0, searchingCount.value - 1);
            }
            if (queueIdx >= queue.length && active === 0) resolve();
            else next();
          });
      }
      if (queue.length === 0) resolve();
    }
    next();
  });
}

function doSearchIfHasKeyword() {
  if (keyword.value.trim()) doSearch();
}

function clearSearch() {
  if (searchAbortController) { searchAbortController.abort(); searchAbortController = null; }
  keyword.value = '';
  results.value = [];
  hasSearched.value = false;
  searchingCount.value = 0;
  completedCount.value = 0;
  totalSourceCount.value = 0;
}

async function init() {
  loadSearchHistory();
  await loadRules();
}

export function useSearchOverlay() {
  return {
    keyword,
    results,
    loading,
    hasSearched,
    rules,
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
  };
}

import { ref, computed } from 'vue';
import { search as apiSearch, listRules } from '@/services/api';
import { useFormatFilter } from '@/composables/useFormatFilter';
import type { ContentItem } from '@/types/content';
import type { RuleSummary } from '@/types/rule';

const SEARCH_HISTORY_KEY = 'pholix_search_history';
const MAX_HISTORY = 20;

const keyword = ref('');
const results = ref<ContentItem[]>([]);
const loading = ref(false);
const hasSearched = ref(false);
const rules = ref<RuleSummary[]>([]);
const searchHistory = ref<string[]>([]);
let rulesLoaded = false;

const { formatFilter, formatFilterOptions, ruleMatchesFormat } = useFormatFilter(rules);

const sourceNameMap = computed(() => {
  const m = new Map<string, string>();
  rules.value.forEach((r) => m.set(r.id, r.name));
  return m;
});

function getSourceName(sourceId: string): string {
  return sourceNameMap.value.get(sourceId) ?? sourceId;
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

  loading.value = true;
  hasSearched.value = true;
  results.value = [];
  try {
    const filteredSourceIds = formatFilter.value
      ? rules.value.filter(r => r.enabled && ruleMatchesFormat(r)).map(r => r.id)
      : undefined;
    results.value = await apiSearch(kw, filteredSourceIds);
    saveSearchHistory(kw);
  } catch {
    results.value = [];
  } finally {
    loading.value = false;
  }
}

function doSearchIfHasKeyword() {
  if (keyword.value.trim()) doSearch();
}

function clearSearch() {
  keyword.value = '';
  results.value = [];
  hasSearched.value = false;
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
    formatFilter,
    formatFilterOptions,
    getSourceName,
    doSearch,
    doSearchIfHasKeyword,
    clearSearch,
    clearSearchHistory,
    init,
  };
}

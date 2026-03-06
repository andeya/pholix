import { ref, computed, type Ref } from 'vue';
import { listRules } from '@/services/api';
import type { RuleSummary } from '@/types/rule';

export interface ContentTypeOption {
  value: string;
  label: string;
  count: number;
}

const CONTENT_TYPE_MAP: Record<string, string> = {
  Video: '视频',
  Novel: '小说',
  Comic: '漫画',
  Article: '文章',
  Music: '音乐',
};

const CONTENT_TYPE_ORDER = Object.keys(CONTENT_TYPE_MAP);

export function useContentTypeFilter(externalRules?: Ref<RuleSummary[]>) {
  const contentTypeFilter = ref('');
  const internalRules = ref<RuleSummary[]>([]);
  const rules = externalRules ?? internalRules;

  const contentTypeOptions = computed<ContentTypeOption[]>(() => {
    const counts: Record<string, number> = {};
    for (const r of rules.value) {
      const ct = r.content_type || '';
      if (ct) counts[ct] = (counts[ct] || 0) + 1;
    }
    const opts: ContentTypeOption[] = [{ value: '', label: '全部', count: rules.value.length }];
    for (const key of CONTENT_TYPE_ORDER) {
      if (counts[key]) {
        opts.push({ value: key, label: CONTENT_TYPE_MAP[key], count: counts[key] });
      }
    }
    for (const [key, count] of Object.entries(counts)) {
      if (!CONTENT_TYPE_ORDER.includes(key)) {
        opts.push({ value: key, label: key, count });
      }
    }
    return opts;
  });

  async function loadRulesForFilter() {
    if (externalRules) return;
    try {
      internalRules.value = await listRules();
    } catch {
      internalRules.value = [];
    }
  }

  function ruleMatchesContentType(rule: RuleSummary): boolean {
    if (!contentTypeFilter.value) return true;
    return rule.content_type === contentTypeFilter.value;
  }

  return {
    contentTypeFilter,
    contentTypeOptions,
    rules,
    loadRulesForFilter,
    ruleMatchesContentType,
  };
}

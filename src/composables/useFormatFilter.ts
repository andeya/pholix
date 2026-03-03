import { ref, computed, type Ref } from 'vue';
import { listRules } from '@/services/api';
import type { RuleSummary } from '@/types/rule';

export interface FormatOption {
  value: string;
  label: string;
  count: number;
}

const KNOWN_FORMATS = ['native', 'tvbox', 'legado'];
const LABEL_MAP: Record<string, string> = { native: 'Pholix', tvbox: 'TVBox', legado: 'Legado' };

export function useFormatFilter(externalRules?: Ref<RuleSummary[]>) {
  const formatFilter = ref('');
  const internalRules = ref<RuleSummary[]>([]);
  const rules = externalRules ?? internalRules;

  const formatFilterOptions = computed<FormatOption[]>(() => {
    const counts: Record<string, number> = {};
    for (const r of rules.value) {
      const fmt = r.origin_format || 'native';
      counts[fmt] = (counts[fmt] || 0) + 1;
    }
    const opts: FormatOption[] = [{ value: '', label: '全部', count: rules.value.length }];
    for (const k of KNOWN_FORMATS) {
      if (counts[k]) opts.push({ value: k, label: LABEL_MAP[k], count: counts[k] });
    }
    for (const [k, c] of Object.entries(counts)) {
      if (!KNOWN_FORMATS.includes(k)) opts.push({ value: k, label: k, count: c });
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

  function ruleMatchesFormat(rule: RuleSummary): boolean {
    if (!formatFilter.value) return true;
    return (rule.origin_format || 'native') === formatFilter.value;
  }

  return {
    formatFilter,
    formatFilterOptions,
    rules,
    loadRulesForFilter,
    ruleMatchesFormat,
  };
}

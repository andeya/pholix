import { ref, computed, type Ref } from 'vue';
import { useQuasar } from 'quasar';
import type { ContentType } from '@/types/content';

export interface LayoutConfig {
  defaultMode: 'grid' | 'list';
  coverRatio: string;
  mobileMinWidth: string;
  tabletMinWidth: string;
  desktopMinWidth: string;
  gap: string;
}

const LAYOUT_MAP: Record<ContentType, LayoutConfig> = {
  Video: {
    defaultMode: 'grid',
    coverRatio: '16/9',
    mobileMinWidth: '160px',
    tabletMinWidth: '180px',
    desktopMinWidth: '200px',
    gap: '8px',
  },
  Novel: {
    defaultMode: 'grid',
    coverRatio: '3/4',
    mobileMinWidth: '100px',
    tabletMinWidth: '110px',
    desktopMinWidth: '120px',
    gap: '8px',
  },
  Comic: {
    defaultMode: 'grid',
    coverRatio: '3/4',
    mobileMinWidth: '100px',
    tabletMinWidth: '110px',
    desktopMinWidth: '120px',
    gap: '8px',
  },
  Article: {
    defaultMode: 'list',
    coverRatio: '4/3',
    mobileMinWidth: '1fr',
    tabletMinWidth: '1fr',
    desktopMinWidth: '1fr',
    gap: '8px',
  },
  Music: {
    defaultMode: 'grid',
    coverRatio: '1/1',
    mobileMinWidth: '140px',
    tabletMinWidth: '150px',
    desktopMinWidth: '160px',
    gap: '8px',
  },
};

const DEFAULT_LAYOUT: LayoutConfig = {
  defaultMode: 'grid',
  coverRatio: '3/4',
  mobileMinWidth: '120px',
  tabletMinWidth: '140px',
  desktopMinWidth: '160px',
  gap: '8px',
};

export function useContentLayout(contentType: Ref<ContentType | null>) {
  const $q = useQuasar();
  const manualOverride = ref<'grid' | 'list' | null>(null);

  const layoutConfig = computed<LayoutConfig>(() => {
    if (!contentType.value) return DEFAULT_LAYOUT;
    return LAYOUT_MAP[contentType.value] || DEFAULT_LAYOUT;
  });

  const effectiveMode = computed<'grid' | 'list'>(() => {
    if (manualOverride.value) return manualOverride.value;
    return layoutConfig.value.defaultMode;
  });

  const gridColumns = computed(() => {
    if (effectiveMode.value === 'list') return '1fr';
    const w = $q.screen.width;
    const cfg = layoutConfig.value;
    if (w >= 1200) return `repeat(auto-fill, minmax(${cfg.desktopMinWidth}, 1fr))`;
    if (w >= 768) return `repeat(auto-fill, minmax(${cfg.tabletMinWidth}, 1fr))`;
    return `repeat(auto-fill, minmax(${cfg.mobileMinWidth}, 1fr))`;
  });

  const gridStyle = computed(() => ({
    display: effectiveMode.value === 'grid' ? 'grid' : 'flex',
    gridTemplateColumns: effectiveMode.value === 'grid' ? gridColumns.value : undefined,
    flexDirection: effectiveMode.value === 'list' ? 'column' as const : undefined,
    gap: layoutConfig.value.gap,
  }));

  function setManualMode(mode: 'grid' | 'list') {
    manualOverride.value = mode;
  }

  function resetToAuto() {
    manualOverride.value = null;
  }

  return {
    effectiveMode,
    gridStyle,
    layoutConfig,
    manualOverride,
    setManualMode,
    resetToAuto,
  };
}

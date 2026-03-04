import { ref, computed, type Ref } from 'vue';
import { useQuasar } from 'quasar';
import type { ContentType } from '@/types/content';

export interface LayoutConfig {
  defaultMode: 'grid' | 'list';
  desktopColumns: string;
  mobileColumns: string;
  gap: string;
}

const LAYOUT_MAP: Record<ContentType, LayoutConfig> = {
  Video: {
    defaultMode: 'grid',
    desktopColumns: 'repeat(auto-fill, minmax(150px, 1fr))',
    mobileColumns: 'repeat(auto-fill, minmax(120px, 1fr))',
    gap: '12px',
  },
  Novel: {
    defaultMode: 'list',
    desktopColumns: '1fr',
    mobileColumns: '1fr',
    gap: '8px',
  },
  Comic: {
    defaultMode: 'grid',
    desktopColumns: 'repeat(auto-fill, minmax(140px, 1fr))',
    mobileColumns: 'repeat(auto-fill, minmax(120px, 1fr))',
    gap: '12px',
  },
  Article: {
    defaultMode: 'list',
    desktopColumns: '1fr',
    mobileColumns: '1fr',
    gap: '8px',
  },
  Music: {
    defaultMode: 'list',
    desktopColumns: '1fr',
    mobileColumns: '1fr',
    gap: '4px',
  },
};

const DEFAULT_LAYOUT: LayoutConfig = {
  defaultMode: 'grid',
  desktopColumns: 'repeat(auto-fill, minmax(140px, 1fr))',
  mobileColumns: 'repeat(auto-fill, minmax(120px, 1fr))',
  gap: '12px',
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
    const isDesktop = $q.platform.is.desktop;
    return isDesktop ? layoutConfig.value.desktopColumns : layoutConfig.value.mobileColumns;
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

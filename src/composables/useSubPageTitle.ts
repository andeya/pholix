import { ref, computed, watch, onActivated, onDeactivated, onBeforeUnmount } from 'vue';

const _title = ref('');

export const dynamicSubPageTitle = computed(() => _title.value);

export function useSubPageTitle(title: () => string) {
  const stop = watch(title, (val) => { _title.value = val; }, { immediate: true });
  onActivated(() => { _title.value = title(); });
  onDeactivated(() => { _title.value = ''; });
  onBeforeUnmount(() => { _title.value = ''; stop(); });
}

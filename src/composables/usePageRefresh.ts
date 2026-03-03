import { ref, computed, onActivated, onDeactivated } from 'vue';

type RefreshFn = () => Promise<void> | void;

const _handler = ref<RefreshFn | null>(null);
const _refreshing = ref(false);

export const hasPageRefresh = computed(() => _handler.value !== null);
export const pageRefreshing = _refreshing;

export async function triggerPageRefresh() {
  if (!_handler.value || _refreshing.value) return;
  _refreshing.value = true;
  try {
    await _handler.value();
  } finally {
    _refreshing.value = false;
  }
}

export function registerPageRefresh(fn: RefreshFn) {
  onActivated(() => { _handler.value = fn; });
  onDeactivated(() => { if (_handler.value === fn) _handler.value = null; });
}

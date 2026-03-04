import { ref } from 'vue';

const showSearchOverlay = ref(false);

export function useGlobalSearch() {
  function openSearch() {
    showSearchOverlay.value = true;
  }

  function closeSearch() {
    showSearchOverlay.value = false;
  }

  return {
    showSearchOverlay,
    openSearch,
    closeSearch,
  };
}

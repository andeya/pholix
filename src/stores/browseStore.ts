import { defineStore } from 'pinia'
import { ref } from 'vue'

export const useBrowseStore = defineStore('browse', () => {
  const category = ref<string>('')
  const sortBy = ref<string>('')
  const layoutMode = ref<'grid' | 'list'>('grid')
  const items = ref<unknown[]>([])
  const loading = ref<boolean>(false)

  return {
    category,
    sortBy,
    layoutMode,
    items,
    loading,
  }
})

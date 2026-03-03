import { defineStore } from 'pinia'
import { ref } from 'vue'

export const useSearchStore = defineStore('search', () => {
  const keyword = ref<string>('')
  const results = ref<unknown[]>([])
  const searchHistory = ref<string[]>([])
  const loading = ref<boolean>(false)

  return {
    keyword,
    results,
    searchHistory,
    loading,
  }
})

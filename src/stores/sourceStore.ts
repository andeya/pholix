import { defineStore } from 'pinia'
import { ref } from 'vue'

export const useSourceStore = defineStore('source', () => {
  const sources = ref<unknown[]>([])
  const selectedSourceId = ref<string | null>(null)

  return {
    sources,
    selectedSourceId,
  }
})

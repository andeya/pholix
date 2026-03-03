import { defineStore } from 'pinia'
import { ref } from 'vue'

export const useReaderStore = defineStore('reader', () => {
  const currentContent = ref<unknown | null>(null)
  const progress = ref<unknown | null>(null)
  const readerType = ref<string | null>(null)

  return {
    currentContent,
    progress,
    readerType,
  }
})

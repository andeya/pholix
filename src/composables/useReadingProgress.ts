import { ref, onBeforeUnmount } from 'vue'
import { saveProgress, getProgress } from '@/services/api'

interface ReadingProgressData {
  scrollTop?: number
  scrollPercentage?: number
  currentPage?: number
  timestamp?: number
}

export function useReadingProgress(contentId: string, sourceId: string, contentType: string) {
  const progress = ref<ReadingProgressData | null>(null)
  const loaded = ref(false)
  let saveTimer: ReturnType<typeof setTimeout> | null = null

  async function load(): Promise<ReadingProgressData | null> {
    try {
      const data = await getProgress(contentId)
      if (data && typeof data === 'object') {
        progress.value = data as ReadingProgressData
      }
      loaded.value = true
      return progress.value
    } catch {
      loaded.value = true
      return null
    }
  }

  function save(data: ReadingProgressData) {
    progress.value = { ...data, timestamp: Date.now() }
    if (saveTimer) clearTimeout(saveTimer)
    saveTimer = setTimeout(() => {
      saveProgress(contentId, sourceId, contentType, progress.value).catch(() => {})
    }, 500)
  }

  function saveImmediate(data: ReadingProgressData) {
    progress.value = { ...data, timestamp: Date.now() }
    saveProgress(contentId, sourceId, contentType, progress.value).catch(() => {})
  }

  onBeforeUnmount(() => {
    if (saveTimer) clearTimeout(saveTimer)
    if (progress.value) {
      saveProgress(contentId, sourceId, contentType, progress.value).catch(() => {})
    }
  })

  return {
    progress,
    loaded,
    load,
    save,
    saveImmediate,
  }
}

<template>
  <q-page class="column novel-reader" :class="`reader-theme-${readerSettings.effectiveTheme.value}`">
    <!-- Toolbar (hideable in fullscreen) -->
    <q-toolbar v-show="showControls" class="bg-surface text-on-surface novel-toolbar">
      <q-btn flat round dense icon="arrow_back" @click="router.back()" />
      <q-toolbar-title class="text-subtitle1 text-truncate">
        {{ chapter?.title || '加载中...' }}
      </q-toolbar-title>
      <q-space />
      <q-btn flat round dense icon="tune" @click="showSettings = true" />
      <q-btn flat round dense :icon="isFullscreen ? 'fullscreen_exit' : 'fullscreen'" @click="toggleFullscreen" />
    </q-toolbar>

    <!-- Content -->
    <LoadingState v-if="loading && !chapter" message="加载章节..." />
    <ErrorState
      v-else-if="error"
      :title="error"
      message="请检查网络连接或稍后重试"
      :retryable="true"
      @retry="loadChapter"
    />
    <q-scroll-area
      v-else-if="chapter"
      ref="scrollAreaRef"
      class="col flex-1 novel-scroll"
      v-touch-swipe.mouse.left="onSwipeLeft"
      v-touch-swipe.mouse.right="onSwipeRight"
      @scroll="onScroll"
    >
      <div
        class="novel-content"
        :style="readerSettings.contentStyle.value"
        @click="onContentClick"
      >
        <div v-html="sanitizedContent" />
      </div>
    </q-scroll-area>

    <!-- Bottom navigation (hideable in fullscreen) -->
    <div v-if="chapter" v-show="showControls" class="row q-pa-md q-gutter-sm bg-surface">
      <q-btn
        flat
        :disable="!chapter.prev_url"
        icon="chevron_left"
        label="上一章"
        @click="goToChapter(chapter.prev_url)"
      />
      <q-space />
      <q-btn
        flat
        :disable="!chapter.next_url"
        icon-right="chevron_right"
        label="下一章"
        @click="goToChapter(chapter.next_url)"
      />
    </div>

    <!-- Settings panel -->
    <ReaderSettingsPanel v-model="showSettings" />
  </q-page>
</template>

<script setup lang="ts">
import { ref, computed, watch, onMounted, nextTick } from 'vue'
import { useRouter } from 'vue-router'
import DOMPurify from 'dompurify'
import { getChapter } from '@/services/api'
import type { ChapterContent } from '@/types/content'
import { useReaderSettings } from '@/composables/useReaderSettings'
import { useReadingProgress } from '@/composables/useReadingProgress'
import LoadingState from '@/components/LoadingState.vue'
import ErrorState from '@/components/ErrorState.vue'
import ReaderSettingsPanel from './ReaderSettingsPanel.vue'
import '@/styles/reader-themes.css'

const props = defineProps<{
  sourceId: string
  url: string
}>()

const router = useRouter()
const readerSettings = useReaderSettings()

const chapter = ref<ChapterContent | null>(null)
const loading = ref(false)
const error = ref<string | null>(null)
const showSettings = ref(false)
const isFullscreen = ref(false)
const showControls = ref(true)
const scrollAreaRef = ref<any>(null)

const contentId = computed(() => `${props.sourceId}:${props.url}`)
const readingProgress = useReadingProgress(contentId.value, props.sourceId, 'Novel')

const sanitizedContent = computed(() => {
  const c = chapter.value?.content
  if (!c) return ''
  return DOMPurify.sanitize(c, { ALLOWED_TAGS: ['p', 'br', 'strong', 'em', 'b', 'i', 'u'] })
})

async function loadChapter() {
  if (!props.sourceId || !props.url) return
  loading.value = true
  error.value = null
  try {
    chapter.value = await getChapter(props.sourceId, props.url)
    await nextTick()
    const saved = await readingProgress.load()
    if (saved?.scrollTop && scrollAreaRef.value) {
      scrollAreaRef.value.setScrollPosition('vertical', saved.scrollTop, 0)
    }
  } catch (e) {
    error.value = e instanceof Error ? e.message : '加载章节失败'
    chapter.value = null
  } finally {
    loading.value = false
  }
}

function onScroll(details: { verticalPosition?: number }) {
  if (details.verticalPosition != null) {
    readingProgress.save({ scrollTop: details.verticalPosition })
  }
}

function onContentClick(e: MouseEvent) {
  if (!isFullscreen.value) return
  const target = e.currentTarget as HTMLElement
  const rect = target.getBoundingClientRect()
  const relativeY = (e.clientY - rect.top) / rect.height
  if (relativeY > 0.3 && relativeY < 0.7) {
    showControls.value = !showControls.value
  }
}

function toggleFullscreen() {
  isFullscreen.value = !isFullscreen.value
  showControls.value = !isFullscreen.value
}

function onSwipeLeft() {
  if (chapter.value?.next_url) goToChapter(chapter.value.next_url)
}

function onSwipeRight() {
  if (chapter.value?.prev_url) goToChapter(chapter.value.prev_url)
}

function goToChapter(url?: string) {
  if (!url) return
  readingProgress.saveImmediate({ scrollTop: 0 })
  router.push({
    name: 'reader',
    params: {
      type: 'Novel',
      sourceId: props.sourceId,
      url: encodeURIComponent(url),
    },
  })
}

watch([() => props.sourceId, () => props.url], loadChapter)
onMounted(loadChapter)
</script>

<style scoped>
.novel-reader {
  min-height: 100%;
}

.novel-toolbar {
  z-index: 10;
}

.novel-scroll {
  flex: 1;
}

.novel-content {
  max-width: 720px;
  margin: 0 auto;
  white-space: pre-wrap;
  word-break: break-word;
  min-height: 100%;
  transition: background-color 0.3s, color 0.3s;
}

.novel-content :deep(p) {
  margin-bottom: var(--reader-paragraph-spacing, 1em);
}
</style>

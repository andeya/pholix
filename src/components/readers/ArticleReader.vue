<template>
  <q-page class="column article-reader" :class="`reader-theme-${readerSettings.effectiveTheme.value}`">
    <!-- Reading progress bar -->
    <div class="article-progress-bar" :style="{ width: `${scrollPercent}%` }" />

    <!-- Toolbar -->
    <q-toolbar v-show="showControls" class="bg-surface text-on-surface article-toolbar">
      <q-btn flat round dense icon="arrow_back" @click="router.back()" />
      <q-toolbar-title class="text-subtitle1 text-truncate">
        {{ article?.title || '文章' }}
      </q-toolbar-title>
      <q-space />
      <q-btn v-if="tocItems.length > 0" flat round dense icon="toc" @click="showToc = true">
        <q-tooltip>目录</q-tooltip>
      </q-btn>
      <q-btn flat round dense icon="tune" @click="showSettings = true" />
      <q-btn flat round dense :icon="isFullscreen ? 'fullscreen_exit' : 'fullscreen'" @click="toggleFullscreen" />
    </q-toolbar>

    <!-- Content -->
    <LoadingState v-if="loading && !article" message="加载文章..." />
    <ErrorState
      v-else-if="error"
      :title="error"
      message="请检查网络连接或稍后重试"
      :retryable="true"
      @retry="loadArticle"
    />
    <q-scroll-area
      v-else-if="article"
      ref="scrollAreaRef"
      class="col flex-1 article-scroll"
      @scroll="onScroll"
    >
      <div class="article-content" :style="readerSettings.contentStyle.value" @click="onContentClick">
        <h1 class="article-title text-h6">{{ article.title }}</h1>
        <div class="article-meta q-mb-md text-body2" :style="{ color: 'var(--reader-text-secondary)' }">
          <span v-if="article.site_name">{{ article.site_name }}</span>
          <span v-if="article.publish_date" class="q-ml-sm">{{ article.publish_date }}</span>
          <span v-if="article.word_count" class="q-ml-sm">{{ article.word_count }} 字</span>
          <span v-if="readingTime" class="q-ml-sm">约 {{ readingTime }} 分钟阅读</span>
        </div>
        <div ref="articleBodyRef" class="article-body" v-html="sanitizedContent" />
      </div>
    </q-scroll-area>

    <!-- Settings panel -->
    <ReaderSettingsPanel v-model="showSettings" />

    <!-- TOC drawer -->
    <q-dialog v-model="showToc" position="left">
      <q-card class="toc-panel">
        <q-card-section class="q-pb-none">
          <div class="text-subtitle2 text-weight-medium">目录</div>
        </q-card-section>
        <q-list dense class="q-mt-sm">
          <q-item
            v-for="(item, idx) in tocItems"
            :key="idx"
            clickable
            @click="scrollToHeading(item.id)"
          >
            <q-item-section :class="`q-pl-${(item.level - 1) * 2}`">
              <q-item-label class="text-body2">{{ item.text }}</q-item-label>
            </q-item-section>
          </q-item>
        </q-list>
      </q-card>
    </q-dialog>
  </q-page>
</template>

<script setup lang="ts">
import { ref, computed, watch, onMounted, nextTick } from 'vue'
import { useRouter } from 'vue-router'
import DOMPurify from 'dompurify'
import { getArticleContent } from '@/services/api'
import type { ArticleContent } from '@/types/content'
import { useReaderSettings } from '@/composables/useReaderSettings'
import LoadingState from '@/components/LoadingState.vue'
import ErrorState from '@/components/ErrorState.vue'
import ReaderSettingsPanel from './ReaderSettingsPanel.vue'
import '@/styles/reader-themes.css'

interface TocItem {
  id: string
  text: string
  level: number
}

const props = defineProps<{
  sourceId: string
  url: string
}>()

const router = useRouter()
const readerSettings = useReaderSettings()

const article = ref<ArticleContent | null>(null)
const loading = ref(false)
const error = ref<string | null>(null)
const showSettings = ref(false)
const showToc = ref(false)
const isFullscreen = ref(false)
const showControls = ref(true)
const scrollPercent = ref(0)
const scrollAreaRef = ref<any>(null)
const articleBodyRef = ref<HTMLElement | null>(null)
const tocItems = ref<TocItem[]>([])

const sanitizedContent = computed(() => {
  const html = article.value?.content_html
  if (!html) return ''
  return DOMPurify.sanitize(html, {
    ALLOWED_TAGS: ['p', 'br', 'h1', 'h2', 'h3', 'h4', 'strong', 'em', 'b', 'i', 'u', 'a', 'ul', 'ol', 'li', 'blockquote', 'img'],
    ALLOWED_ATTR: ['href', 'src', 'alt'],
  })
})

const readingTime = computed(() => {
  const wc = article.value?.word_count
  if (!wc) return null
  return Math.ceil(wc / 300)
})

async function loadArticle() {
  if (!props.sourceId || !props.url) return
  loading.value = true
  error.value = null
  try {
    article.value = await getArticleContent(props.sourceId, props.url)
    await nextTick()
    extractToc()
  } catch (e) {
    error.value = e instanceof Error ? e.message : '加载文章失败'
    article.value = null
  } finally {
    loading.value = false
  }
}

function extractToc() {
  if (!articleBodyRef.value) return
  const headings = articleBodyRef.value.querySelectorAll('h1, h2, h3, h4')
  const items: TocItem[] = []
  headings.forEach((el, idx) => {
    const id = `toc-heading-${idx}`
    el.id = id
    items.push({
      id,
      text: el.textContent?.trim() || '',
      level: parseInt(el.tagName.charAt(1)),
    })
  })
  tocItems.value = items
}

function scrollToHeading(id: string) {
  showToc.value = false
  const el = document.getElementById(id)
  if (el) el.scrollIntoView({ behavior: 'smooth', block: 'start' })
}

function onScroll(details: { verticalPercentage?: number }) {
  scrollPercent.value = (details.verticalPercentage ?? 0) * 100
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

watch([() => props.sourceId, () => props.url], loadArticle)
onMounted(loadArticle)
</script>

<style scoped>
.article-reader {
  min-height: 100%;
  position: relative;
}

.article-progress-bar {
  position: fixed;
  top: 0;
  left: 0;
  height: 3px;
  background: var(--q-primary);
  z-index: 100;
  transition: width 0.1s linear;
}

.article-toolbar {
  z-index: 10;
}

.article-scroll {
  flex: 1;
}

.article-content {
  max-width: 720px;
  margin: 0 auto;
  min-height: 100%;
}

.article-title {
  margin-bottom: 0.5em;
}

.article-body :deep(p) {
  margin-bottom: var(--reader-paragraph-spacing, 1em);
}

.article-body :deep(h1),
.article-body :deep(h2),
.article-body :deep(h3),
.article-body :deep(h4) {
  margin-top: 1.5em;
  margin-bottom: 0.5em;
}

.article-body :deep(img) {
  max-width: 100%;
  height: auto;
}

.toc-panel {
  min-width: 260px;
  max-width: 320px;
  max-height: 80vh;
  overflow-y: auto;
}
</style>

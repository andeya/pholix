<template>
  <q-page class="column comic-reader">
    <!-- Toolbar -->
    <q-toolbar v-show="showControls" class="bg-surface text-on-surface comic-toolbar">
      <q-btn flat round dense icon="arrow_back" @click="router.back()" />
      <q-toolbar-title class="text-subtitle1 text-truncate">
        {{ chapterTitle || '漫画' }}
      </q-toolbar-title>
      <q-space />
      <q-btn-toggle
        v-model="readingMode"
        dense
        flat
        no-caps
        toggle-color="primary"
        :options="[
          { icon: 'view_day', value: 'webtoon', slot: 'webtoon' },
          { icon: 'crop_portrait', value: 'single', slot: 'single' },
          { icon: 'menu_book', value: 'double', slot: 'double' },
        ]"
      >
        <template #webtoon><q-tooltip>条漫</q-tooltip></template>
        <template #single><q-tooltip>单页</q-tooltip></template>
        <template #double><q-tooltip>双页</q-tooltip></template>
      </q-btn-toggle>
      <q-btn flat round dense :icon="readingDirection === 'ltr' ? 'format_textdirection_l_to_r' : 'format_textdirection_r_to_l'" @click="toggleDirection">
        <q-tooltip>{{ readingDirection === 'ltr' ? 'LTR' : 'RTL' }}</q-tooltip>
      </q-btn>
      <span class="text-caption text-grey-6 q-ml-sm">
        {{ currentPage }}/{{ images.length }}
      </span>
    </q-toolbar>

    <!-- Content -->
    <LoadingState v-if="loading && images.length === 0" message="加载图片..." />
    <ErrorState
      v-else-if="error"
      :title="error"
      message="请检查网络连接或稍后重试"
      :retryable="true"
      @retry="loadImages"
    />

    <!-- Webtoon mode: vertical scroll -->
    <q-scroll-area
      v-else-if="readingMode === 'webtoon'"
      ref="scrollAreaRef"
      class="col flex-1 comic-scroll"
      @scroll="onWebtoonScroll"
    >
      <div class="comic-content q-pa-md" @click="onContentClick">
        <div v-for="(imgUrl, idx) in images" :key="idx" class="comic-page q-mb-md">
          <q-img
            :src="imgUrl"
            :alt="`第 ${idx + 1} 页`"
            fit="contain"
            class="comic-img"
            :loading="isNearPage(idx) ? 'eager' : 'lazy'"
            @error="() => {}"
          >
            <template #loading>
              <div class="absolute-full flex flex-center bg-grey-3">
                <q-spinner-dots color="primary" size="32px" />
              </div>
            </template>
            <template #error>
              <div class="absolute-full flex flex-center column bg-grey-3">
                <q-icon name="broken_image" size="48px" color="grey-6" />
                <span class="text-caption text-grey-6 q-mt-sm">加载失败</span>
              </div>
            </template>
          </q-img>
        </div>
      </div>
    </q-scroll-area>

    <!-- Single/Double page mode -->
    <div
      v-else
      class="col flex-1 comic-pswp-container column items-center justify-center"
      @click="onContentClick"
    >
      <div class="pswp-page-display full-width column items-center justify-center">
        <template v-if="readingMode === 'single'">
          <q-img
            v-if="images[currentPage - 1]"
            :src="images[currentPage - 1]"
            :alt="`第 ${currentPage} 页`"
            fit="contain"
            class="pswp-single-img"
            v-touch-swipe.mouse.left="onPageSwipeLeft"
            v-touch-swipe.mouse.right="onPageSwipeRight"
          />
        </template>
        <template v-else-if="readingMode === 'double'">
          <div
            class="row no-wrap items-center justify-center full-width pswp-double-container"
            v-touch-swipe.mouse.left="onPageSwipeLeft"
            v-touch-swipe.mouse.right="onPageSwipeRight"
          >
            <q-img
              v-if="doublePages[0]"
              :src="doublePages[0]"
              fit="contain"
              class="pswp-double-img"
            />
            <q-img
              v-if="doublePages[1]"
              :src="doublePages[1]"
              fit="contain"
              class="pswp-double-img"
            />
          </div>
        </template>
      </div>
    </div>

    <!-- Bottom progress slider -->
    <div v-if="images.length > 0" v-show="showControls" class="comic-progress-bar bg-surface q-px-md q-py-sm">
      <div class="row items-center q-gutter-sm">
        <span class="text-caption">{{ currentPage }}</span>
        <q-slider
          v-model="currentPage"
          :min="1"
          :max="images.length"
          :step="1"
          dense
          class="col"
          @update:model-value="onSliderChange"
        />
        <span class="text-caption">{{ images.length }}</span>
      </div>
    </div>
  </q-page>
</template>

<script setup lang="ts">
import { ref, computed, watch, onMounted } from 'vue'
import { useRouter } from 'vue-router'
import { getImages } from '@/services/api'
import LoadingState from '@/components/LoadingState.vue'
import ErrorState from '@/components/ErrorState.vue'

const props = defineProps<{
  sourceId: string
  url: string
}>()

const router = useRouter()

const images = ref<string[]>([])
const chapterTitle = ref<string>('')
const loading = ref(false)
const error = ref<string | null>(null)
const currentPage = ref(1)
const readingMode = ref<'webtoon' | 'single' | 'double'>('webtoon')
const readingDirection = ref<'ltr' | 'rtl'>('ltr')
const showControls = ref(true)
const scrollAreaRef = ref<any>(null)

const doublePages = computed(() => {
  const idx = currentPage.value - 1
  const first = readingDirection.value === 'ltr' ? images.value[idx] : images.value[idx + 1]
  const second = readingDirection.value === 'ltr' ? images.value[idx + 1] : images.value[idx]
  return [first, second].filter(Boolean)
})

function isNearPage(idx: number): boolean {
  return Math.abs(idx - (currentPage.value - 1)) <= 3
}

async function loadImages() {
  if (!props.sourceId || !props.url) return
  loading.value = true
  error.value = null
  images.value = []
  try {
    images.value = await getImages(props.sourceId, props.url)
    chapterTitle.value = '漫画'
    currentPage.value = 1
  } catch (e) {
    error.value = e instanceof Error ? e.message : '加载图片失败'
  } finally {
    loading.value = false
  }
}

function onWebtoonScroll(details: { verticalPercentage?: number }) {
  if (images.value.length === 0) return
  const pct = details.verticalPercentage ?? 0
  currentPage.value = Math.min(images.value.length, Math.max(1, Math.floor(pct * images.value.length) + 1))
}

function onContentClick(e: MouseEvent) {
  const target = e.currentTarget as HTMLElement
  const rect = target.getBoundingClientRect()
  const relativeX = (e.clientX - rect.left) / rect.width
  const relativeY = (e.clientY - rect.top) / rect.height

  if (relativeY > 0.25 && relativeY < 0.75) {
    if (relativeX < 0.3 && readingMode.value !== 'webtoon') {
      readingDirection.value === 'ltr' ? prevPage() : nextPage()
      return
    }
    if (relativeX > 0.7 && readingMode.value !== 'webtoon') {
      readingDirection.value === 'ltr' ? nextPage() : prevPage()
      return
    }
    showControls.value = !showControls.value
  }
}

function nextPage() {
  const step = readingMode.value === 'double' ? 2 : 1
  if (currentPage.value + step <= images.value.length) {
    currentPage.value += step
  }
}

function prevPage() {
  const step = readingMode.value === 'double' ? 2 : 1
  if (currentPage.value - step >= 1) {
    currentPage.value -= step
  }
}

function onPageSwipeLeft() {
  readingDirection.value === 'ltr' ? nextPage() : prevPage()
}

function onPageSwipeRight() {
  readingDirection.value === 'ltr' ? prevPage() : nextPage()
}

function toggleDirection() {
  readingDirection.value = readingDirection.value === 'ltr' ? 'rtl' : 'ltr'
}

function onSliderChange(page: number | null) {
  if (page == null) return
  if (readingMode.value === 'webtoon' && scrollAreaRef.value && images.value.length > 0) {
    const pct = (page - 1) / images.value.length
    const scrollEl = scrollAreaRef.value.$el?.querySelector('.q-scrollarea__container')
    if (scrollEl) {
      scrollEl.scrollTop = pct * scrollEl.scrollHeight
    }
  }
}

// Preload adjacent images
watch(currentPage, (page) => {
  const start = Math.max(0, page - 3)
  const end = Math.min(images.value.length, page + 3)
  for (let i = start; i < end; i++) {
    const img = new Image()
    img.src = images.value[i]
  }
})

watch([() => props.sourceId, () => props.url], loadImages)
onMounted(loadImages)
</script>

<style scoped>
.comic-reader {
  min-height: 100%;
}

.comic-toolbar {
  z-index: 10;
}

.comic-scroll {
  flex: 1;
}

.comic-content {
  max-width: 800px;
  margin: 0 auto;
}

.comic-page {
  width: 100%;
}

.comic-img {
  width: 100%;
  min-height: 200px;
}

.comic-pswp-container {
  background: #111;
  overflow: hidden;
  position: relative;
}

.pswp-page-display {
  flex: 1;
}

.pswp-single-img {
  max-width: 100%;
  max-height: calc(100vh - 120px);
}

.pswp-double-container {
  gap: 4px;
  max-height: calc(100vh - 120px);
}

.pswp-double-img {
  max-width: 49%;
  max-height: calc(100vh - 120px);
}

.comic-progress-bar {
  z-index: 10;
}
</style>

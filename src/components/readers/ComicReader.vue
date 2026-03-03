<template>
  <q-page class="column comic-reader">
    <!-- Toolbar -->
    <q-toolbar class="bg-surface text-on-surface">
      <q-btn flat round dense icon="arrow_back" @click="router.back()" />
      <q-toolbar-title class="text-subtitle1 text-truncate">
        {{ chapterTitle || '漫画' }}
      </q-toolbar-title>
      <q-space />
      <span class="text-caption text-grey-6">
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
    <q-scroll-area v-else class="col flex-1 comic-scroll" @scroll="onScroll">
      <div class="comic-content q-pa-md">
        <div
          v-for="(imgUrl, idx) in images"
          :key="idx"
          class="comic-page q-mb-md"
        >
          <q-img
            :src="imgUrl"
            :alt="`第 ${idx + 1} 页`"
            fit="contain"
            class="comic-img"
            loading="lazy"
            @load="onImageLoad(idx)"
            @error="onImageError(idx)"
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
  </q-page>
</template>

<script setup lang="ts">
import { ref, watch, onMounted } from 'vue';
import { useRouter } from 'vue-router';
import { getImages } from '@/services/api';
import LoadingState from '@/components/LoadingState.vue';
import ErrorState from '@/components/ErrorState.vue';

const props = defineProps<{
  sourceId: string;
  url: string;
}>();

const router = useRouter();

const images = ref<string[]>([]);
const chapterTitle = ref<string>('');
const loading = ref(false);
const error = ref<string | null>(null);
const currentPage = ref(1);

async function loadImages() {
  if (!props.sourceId || !props.url) return;
  loading.value = true;
  error.value = null;
  images.value = [];
  try {
    images.value = await getImages(props.sourceId, props.url);
    chapterTitle.value = '漫画';
    currentPage.value = 1;
  } catch (e) {
    error.value = e instanceof Error ? e.message : '加载图片失败';
  } finally {
    loading.value = false;
  }
}

function onScroll(details: { verticalPosition?: number; verticalPercentage?: number }) {
  if (images.value.length === 0) return;
  const pct = details.verticalPercentage ?? 0;
  const page = Math.min(images.value.length, Math.max(1, Math.floor(pct * images.value.length) + 1));
  currentPage.value = page;
}

function onImageLoad(_idx: number) {
  // Could track loaded state per image
}

function onImageError(_idx: number) {
  // Error template handles display
}

watch([() => props.sourceId, () => props.url], loadImages);
onMounted(loadImages);
</script>

<style scoped>
.comic-reader {
  min-height: 100%;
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
</style>

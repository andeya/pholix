<template>
  <q-page class="column novel-reader">
    <!-- Toolbar -->
    <q-toolbar class="bg-surface text-on-surface">
      <q-btn flat round dense icon="arrow_back" @click="router.back()" />
      <q-toolbar-title class="text-subtitle1 text-truncate">
        {{ chapter?.title || '加载中...' }}
      </q-toolbar-title>
      <q-space />
      <div class="row items-center q-gutter-sm">
        <span class="text-caption text-grey-6">字号</span>
        <q-slider
          v-model="fontSize"
          :min="12"
          :max="28"
          :step="2"
          style="min-width: 100px"
          dense
          @change="saveFontSize"
        />
        <span class="text-caption">{{ fontSize }}px</span>
      </div>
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
    <q-scroll-area v-else-if="chapter" class="col flex-1 novel-scroll">
      <div
        class="novel-content q-pa-lg"
        :style="{ fontSize: `${fontSize}px`, lineHeight: lineHeight }"
        v-html="sanitizedContent"
      />
    </q-scroll-area>

    <!-- Bottom navigation -->
    <div v-if="chapter" class="row q-pa-md q-gutter-sm bg-surface">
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
  </q-page>
</template>

<script setup lang="ts">
import { ref, computed, watch, onMounted } from 'vue';
import { useRouter } from 'vue-router';
import DOMPurify from 'dompurify';
import { getChapter } from '@/services/api';
import type { ChapterContent } from '@/types/content';
import { useSettingsStore } from '@/stores/settingsStore';
import LoadingState from '@/components/LoadingState.vue';
import ErrorState from '@/components/ErrorState.vue';

const props = defineProps<{
  sourceId: string;
  url: string;
}>();

const router = useRouter();
const settingsStore = useSettingsStore();

const chapter = ref<ChapterContent | null>(null);
const loading = ref(false);
const error = ref<string | null>(null);

const fontSize = ref(settingsStore.novelFontSize);
const lineHeight = computed(() => String(settingsStore.novelLineHeight));

const sanitizedContent = computed(() => {
  const c = chapter.value?.content;
  if (!c) return '';
  return DOMPurify.sanitize(c, { ALLOWED_TAGS: ['p', 'br', 'strong', 'em', 'b', 'i', 'u'] });
});

function saveFontSize() {
  settingsStore.novelFontSize = fontSize.value;
}

async function loadChapter() {
  if (!props.sourceId || !props.url) return;
  loading.value = true;
  error.value = null;
  try {
    chapter.value = await getChapter(props.sourceId, props.url);
  } catch (e) {
    error.value = e instanceof Error ? e.message : '加载章节失败';
    chapter.value = null;
  } finally {
    loading.value = false;
  }
}

function goToChapter(url?: string) {
  if (!url) return;
  router.push({
    name: 'reader',
    params: {
      type: 'Novel',
      sourceId: props.sourceId,
      url: encodeURIComponent(url),
    },
  });
}

watch([() => props.sourceId, () => props.url], loadChapter);
onMounted(loadChapter);
</script>

<style scoped>
.novel-reader {
  min-height: 100%;
}

.novel-scroll {
  flex: 1;
}

.novel-content {
  max-width: 720px;
  margin: 0 auto;
  white-space: pre-wrap;
  word-break: break-word;
}

.novel-content :deep(p) {
  margin-bottom: 1em;
}
</style>

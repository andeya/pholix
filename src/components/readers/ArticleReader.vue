<template>
  <q-page class="column article-reader">
    <!-- Toolbar -->
    <q-toolbar class="bg-surface text-on-surface">
      <q-btn flat round dense icon="arrow_back" @click="router.back()" />
      <q-toolbar-title class="text-subtitle1 text-truncate">
        {{ article?.title || '文章' }}
      </q-toolbar-title>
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
    <q-scroll-area v-else-if="article" class="col flex-1 article-scroll">
      <div class="article-content q-pa-lg">
        <h1 class="article-title text-h6">{{ article.title }}</h1>
        <div class="article-meta q-mb-md text-body2 text-grey-6">
          <span v-if="article.site_name">{{ article.site_name }}</span>
          <span v-if="article.publish_date" class="q-ml-sm">{{ article.publish_date }}</span>
          <span v-if="article.word_count" class="q-ml-sm">{{ article.word_count }} 字</span>
          <span v-if="readingTime" class="q-ml-sm">约 {{ readingTime }} 分钟阅读</span>
        </div>
        <div
          class="article-body"
          v-html="sanitizedContent"
        />
      </div>
    </q-scroll-area>
  </q-page>
</template>

<script setup lang="ts">
import { ref, computed, watch, onMounted } from 'vue';
import { useRouter } from 'vue-router';
import DOMPurify from 'dompurify';
import { getArticleContent } from '@/services/api';
import type { ArticleContent } from '@/types/content';
import LoadingState from '@/components/LoadingState.vue';
import ErrorState from '@/components/ErrorState.vue';

const props = defineProps<{
  sourceId: string;
  url: string;
}>();

const router = useRouter();

const article = ref<ArticleContent | null>(null);
const loading = ref(false);
const error = ref<string | null>(null);

const sanitizedContent = computed(() => {
  const html = article.value?.content_html;
  if (!html) return '';
  return DOMPurify.sanitize(html, {
    ALLOWED_TAGS: ['p', 'br', 'h1', 'h2', 'h3', 'h4', 'strong', 'em', 'b', 'i', 'u', 'a', 'ul', 'ol', 'li', 'blockquote', 'img'],
    ALLOWED_ATTR: ['href', 'src', 'alt'],
  });
});

const readingTime = computed(() => {
  const wc = article.value?.word_count;
  if (!wc) return null;
  const minutes = Math.ceil(wc / 300);
  return minutes;
});

async function loadArticle() {
  if (!props.sourceId || !props.url) return;
  loading.value = true;
  error.value = null;
  try {
    article.value = await getArticleContent(props.sourceId, props.url);
  } catch (e) {
    error.value = e instanceof Error ? e.message : '加载文章失败';
    article.value = null;
  } finally {
    loading.value = false;
  }
}

watch([() => props.sourceId, () => props.url], loadArticle);
onMounted(loadArticle);
</script>

<style scoped>
.article-reader {
  min-height: 100%;
}

.article-scroll {
  flex: 1;
}

.article-content {
  max-width: 720px;
  margin: 0 auto;
}

.article-title {
  margin-bottom: 0.5em;
}

.article-body :deep(p) {
  margin-bottom: 1em;
}

.article-body :deep(h1),
.article-body :deep(h2),
.article-body :deep(h3) {
  margin-top: 1.5em;
  margin-bottom: 0.5em;
}

.article-body :deep(img) {
  max-width: 100%;
  height: auto;
}
</style>

<template>
  <q-page class="reader-page">
    <div v-if="paramError" class="flex flex-center q-pa-xl" style="min-height: 80vh">
      <q-banner class="bg-negative text-white">
        {{ paramError }}
        <template #action>
          <q-btn flat label="返回" @click="router.back()" />
        </template>
      </q-banner>
    </div>
    <MusicReader
      v-else-if="contentType === 'Music'"
      :source-id="sourceId"
      :url="decodedUrl"
      :tracks="musicTracks"
      :current-index="musicCurrentIndex"
      @navigate="onMusicNavigate"
    />
    <component :is="readerComponent" v-else-if="readerComponent" :source-id="sourceId" :url="decodedUrl" />
    <div v-else class="flex flex-center q-pa-xl" style="min-height: 80vh">
      <q-banner class="bg-negative text-white">
        不支持的阅读器类型: {{ contentType }}
        <template #action>
          <q-btn flat label="返回" @click="router.back()" />
        </template>
      </q-banner>
    </div>
  </q-page>
</template>

<script setup lang="ts">
defineOptions({ name: 'ReaderView' });

import { computed } from 'vue';
import { useRoute, useRouter } from 'vue-router';
import NovelReader from '@/components/readers/NovelReader.vue';
import VideoReader from '@/components/readers/VideoReader.vue';
import ComicReader from '@/components/readers/ComicReader.vue';
import ArticleReader from '@/components/readers/ArticleReader.vue';
import MusicReader from '@/components/readers/MusicReader.vue';

const route = useRoute();
const router = useRouter();

const contentType = computed(() => route.params.type as string);
const sourceId = computed(() => route.params.sourceId as string);
const decodedUrl = computed(() => {
  const raw = route.params.url as string;
  if (!raw) return '';
  try {
    return decodeURIComponent(raw);
  } catch {
    return raw;
  }
});

const paramError = computed(() => {
  if (!contentType.value) return '缺少内容类型参数';
  if (!sourceId.value) return '缺少来源 ID 参数';
  if (!decodedUrl.value) return '缺少内容 URL 参数';
  return null;
});

const readerMap: Record<string, any> = {
  Novel: NovelReader,
  Video: VideoReader,
  Comic: ComicReader,
  Article: ArticleReader,
};
const readerComponent = computed(() => paramError.value ? null : readerMap[contentType.value]);

const musicTracks = computed(() => {
  if (contentType.value !== 'Music') return undefined;
  try {
    const raw = sessionStorage.getItem('pholix-music-tracks');
    if (!raw) return undefined;
    return JSON.parse(raw) as { title: string; url: string }[];
  } catch {
    return undefined;
  }
});

const musicCurrentIndex = computed(() => {
  if (!musicTracks.value) return undefined;
  const idx = musicTracks.value.findIndex(t => t.url === decodedUrl.value);
  return idx >= 0 ? idx : undefined;
});

function onMusicNavigate(trackUrl: string) {
  router.replace({
    name: 'reader',
    params: {
      type: 'Music',
      sourceId: sourceId.value,
      url: encodeURIComponent(trackUrl),
    },
  });
}
</script>

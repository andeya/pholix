<template>
  <div class="video-reader">
    <q-toolbar class="bg-dark text-white video-toolbar">
      <q-btn flat round dense icon="arrow_back" @click="router.back()" />
      <q-toolbar-title class="text-subtitle1 text-truncate">
        {{ title || '视频播放' }}
      </q-toolbar-title>
    </q-toolbar>

    <div class="video-body">
      <LoadingState v-if="loading && !videoUrl" message="加载视频..." />
      <ErrorState
        v-else-if="error"
        :title="error"
        message="请检查网络连接或稍后重试"
        :retryable="true"
        @retry="loadVideo"
      />
      <div
        v-show="videoUrl && !error"
        ref="artRef"
        class="art-container"
      />

    </div>
  </div>
</template>

<script setup lang="ts">
import { ref, watch, onMounted, onBeforeUnmount, nextTick } from 'vue';
import { useRouter } from 'vue-router';
import Artplayer from 'artplayer';
import artplayerPluginDanmuku from 'artplayer-plugin-danmuku';
import Hls from 'hls.js';
import { getCurrentWindow } from '@tauri-apps/api/window';
import { getVideoUrl } from '@/services/api';
import LoadingState from '@/components/LoadingState.vue';
import ErrorState from '@/components/ErrorState.vue';

const props = defineProps<{
  sourceId: string;
  url: string;
}>();

const router = useRouter();
const artRef = ref<HTMLDivElement | null>(null);

const videoUrl = ref<string | null>(null);
const title = ref('');
const loading = ref(false);
const error = ref<string | null>(null);
let art: Artplayer | null = null;

function playM3u8(video: HTMLMediaElement, url: string, art: Artplayer) {
  if (Hls.isSupported()) {
    if (art.hls) (art.hls as Hls).destroy();
    const hls = new Hls({
      maxBufferLength: 30,
      maxMaxBufferLength: 60,
    });
    hls.loadSource(url);
    hls.attachMedia(video);
    art.hls = hls;
    art.on('destroy', () => hls.destroy());
  } else if (video.canPlayType('application/vnd.apple.mpegurl')) {
    video.src = url;
  }
}

const needsHlsCustomType = Hls.isSupported();

function destroyArt() {
  if (art) {
    art.destroy(false);
    art = null;
  }
}

async function loadVideo() {
  if (!props.sourceId || !props.url) return;
  loading.value = true;
  error.value = null;
  videoUrl.value = null;
  destroyArt();

  try {
    const info = await getVideoUrl(props.sourceId, props.url);
    videoUrl.value = info.url;
    title.value = '视频播放';
    await nextTick();
    initArt();
  } catch (e) {
    error.value = e instanceof Error ? e.message : '加载视频失败';
  } finally {
    loading.value = false;
  }
}

function initArt() {
  const container = artRef.value;
  const url = videoUrl.value;
  if (!container || !url) return;

  const isHls = /\.m3u8(\?|$)/i.test(url) || url.includes('m3u8');

  const opts: ConstructorParameters<typeof Artplayer>[0] = {
    container,
    url,
    volume: 0.8,
    autoplay: true,
    pip: true,
    autoSize: false,
    autoMini: true,
    screenshot: false,
    setting: true,
    loop: false,
    flip: true,
    playbackRate: true,
    aspectRatio: true,
    fullscreen: false,
    fullscreenWeb: true,
    miniProgressBar: true,
    mutex: true,
    backdrop: true,
    hotkey: true,
    playsInline: true,
    lock: true,
    fastForward: true,
    autoPlayback: true,
    autoOrientation: true,
    theme: '#1976D2',
    lang: 'zh-cn',
    moreVideoAttr: { crossOrigin: 'anonymous' },
  };

  if (isHls && needsHlsCustomType) {
    opts.customType = { m3u8: playM3u8 };
    opts.type = 'm3u8';
  }

  opts.plugins = [
    artplayerPluginDanmuku({
      danmuku: [],
      speed: 5,
      opacity: 1,
      fontSize: 25,
      color: '#FFFFFF',
      mode: 0,
      margin: [10, '25%'],
      antiOverlap: true,
      synchronousPlayback: false,
      mount: undefined,
      heatmap: false,
      visible: false,
    }),
  ];

  opts.subtitle = {
    url: '',
    type: 'srt',
    style: {
      color: '#fff',
      fontSize: '20px',
      textShadow: '0 1px 2px rgba(0,0,0,0.8)',
    },
    encoding: 'utf-8',
  };

  art = new Artplayer(opts);

  art.on('error', () => {
    error.value = '视频播放出错';
  });

  const tauriWin = getCurrentWindow();
  art.on('fullscreenWeb', (state: boolean) => {
    tauriWin.setFullscreen(state);
  });
}

watch([() => props.sourceId, () => props.url], loadVideo);
onMounted(loadVideo);
onBeforeUnmount(destroyArt);
</script>

<style>
.video-reader {
  position: absolute;
  inset: 0;
  display: flex;
  flex-direction: column;
  background: #000;
}

.video-reader .video-toolbar {
  flex-shrink: 0;
  z-index: 10;
}

.video-reader .video-body {
  flex: 1;
  position: relative;
  min-height: 0;
  display: flex;
  align-items: center;
  justify-content: center;
}

.video-reader .art-container {
  position: absolute;
  inset: 0;
}

</style>

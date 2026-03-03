<template>
  <q-page class="column music-reader">
    <!-- Toolbar -->
    <q-toolbar class="bg-surface text-on-surface">
      <q-btn flat round dense icon="arrow_back" @click="router.back()" />
      <q-toolbar-title class="text-subtitle1 text-truncate">
        {{ title || '音乐' }}
      </q-toolbar-title>
    </q-toolbar>

    <!-- Content -->
    <LoadingState v-if="loading && !trackUrl" message="加载音频..." />
    <ErrorState
      v-else-if="error"
      :title="error"
      message="请检查网络连接或稍后重试"
      :retryable="true"
      @retry="loadTrack"
    />
    <div v-else-if="trackUrl" class="col flex column items-center justify-center q-pa-lg">
      <!-- Album art placeholder -->
      <div class="album-art q-mb-lg">
        <q-icon name="music_note" size="80px" color="grey-6" />
      </div>

      <!-- Audio controls -->
      <div class="controls column items-center full-width">
        <audio
          ref="audioRef"
          :src="trackUrl"
          @timeupdate="onTimeUpdate"
          @loadedmetadata="onLoadedMetadata"
          @ended="onEnded"
        />
        <q-slider
          v-model="progress"
          :min="0"
          :max="duration"
          :step="0.1"
          class="progress-slider q-mb-md"
          @change="onSeek"
        />
        <div class="row q-gutter-md items-center">
          <q-btn flat round dense icon="skip_previous" size="lg" :disable="!hasPrev" @click="onPrev" />
          <q-btn
            flat
            round
            dense
            :icon="isPlaying ? 'pause' : 'play_arrow'"
            size="xl"
            color="primary"
            @click="togglePlay"
          />
          <q-btn flat round dense icon="skip_next" size="lg" :disable="!hasNext" @click="onNext" />
        </div>
        <div class="row q-mt-sm text-caption text-grey-6">
          <span>{{ formatTime(progress) }}</span>
          <span class="q-mx-sm">/</span>
          <span>{{ formatTime(duration) }}</span>
        </div>
      </div>
    </div>
  </q-page>
</template>

<script setup lang="ts">
import { ref, computed, watch, onMounted } from 'vue';
import { useRouter } from 'vue-router';
import { getTrackUrl } from '@/services/api';
import LoadingState from '@/components/LoadingState.vue';
import ErrorState from '@/components/ErrorState.vue';

interface TrackInfo {
  title: string;
  url: string;
}

const props = defineProps<{
  sourceId: string;
  url: string;
  tracks?: TrackInfo[];
  currentIndex?: number;
}>();

const emit = defineEmits<{
  navigate: [url: string];
}>();

const router = useRouter();
const audioRef = ref<HTMLAudioElement | null>(null);

const trackUrl = ref<string | null>(null);
const title = ref('音乐');
const loading = ref(false);
const error = ref<string | null>(null);
const progress = ref(0);
const duration = ref(0);
const isPlaying = ref(false);
const hasPrev = computed(() => {
  if (!props.tracks || props.currentIndex == null) return false;
  return props.currentIndex > 0;
});
const hasNext = computed(() => {
  if (!props.tracks || props.currentIndex == null) return false;
  return props.currentIndex < props.tracks.length - 1;
});

async function loadTrack() {
  if (!props.sourceId || !props.url) return;
  loading.value = true;
  error.value = null;
  trackUrl.value = null;
  progress.value = 0;
  duration.value = 0;
  isPlaying.value = false;
  try {
    const info = await getTrackUrl(props.sourceId, props.url);
    trackUrl.value = info.url;
    title.value = '音乐';
  } catch (e) {
    error.value = e instanceof Error ? e.message : '加载音频失败';
  } finally {
    loading.value = false;
  }
}

function togglePlay() {
  const audio = audioRef.value;
  if (!audio) return;
  if (audio.paused) {
    audio.play();
    isPlaying.value = true;
  } else {
    audio.pause();
    isPlaying.value = false;
  }
}

function onTimeUpdate() {
  const audio = audioRef.value;
  if (audio) progress.value = audio.currentTime;
}

function onLoadedMetadata() {
  const audio = audioRef.value;
  if (audio) duration.value = audio.duration;
}

function onEnded() {
  isPlaying.value = false;
  progress.value = 0;
  if (hasNext.value) onNext();
}

function onSeek(value: number) {
  const audio = audioRef.value;
  if (audio) audio.currentTime = value;
}

function onPrev() {
  if (hasPrev.value && props.tracks && props.currentIndex != null) {
    const prevTrack = props.tracks[props.currentIndex - 1];
    if (prevTrack) emit('navigate', prevTrack.url);
  }
}

function onNext() {
  if (hasNext.value && props.tracks && props.currentIndex != null) {
    const nextTrack = props.tracks[props.currentIndex + 1];
    if (nextTrack) emit('navigate', nextTrack.url);
  }
}

function formatTime(seconds: number): string {
  const m = Math.floor(seconds / 60);
  const s = Math.floor(seconds % 60);
  return `${m}:${s.toString().padStart(2, '0')}`;
}

watch([() => props.sourceId, () => props.url], loadTrack);
onMounted(loadTrack);
</script>

<style scoped>
.music-reader {
  min-height: 100%;
}

.album-art {
  width: 200px;
  height: 200px;
  border-radius: 12px;
  background: rgba(128, 128, 128, 0.2);
  display: flex;
  align-items: center;
  justify-content: center;
}

.progress-slider {
  width: 100%;
  max-width: 320px;
}
</style>

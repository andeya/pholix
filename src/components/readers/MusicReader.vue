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
      <!-- Album cover -->
      <div class="album-art q-mb-lg" :class="{ 'album-art--spinning': isPlaying }">
        <q-img v-if="coverUrl" :src="coverUrl" fit="cover" class="full-width full-height rounded-borders" />
        <q-icon v-else name="music_note" size="80px" color="grey-6" />
      </div>

      <!-- Track info -->
      <div class="text-h6 text-center q-mb-xs text-truncate" style="max-width: 300px">{{ title }}</div>
      <div class="text-body2 text-grey-6 text-center q-mb-lg">{{ artist }}</div>

      <!-- Audio controls -->
      <div class="controls column items-center full-width">
        <!-- Progress slider -->
        <q-slider
          v-model="progress"
          :min="0"
          :max="duration || 1"
          :step="0.1"
          class="progress-slider q-mb-xs"
          @change="onSeek"
        />
        <div class="row full-width justify-between q-mb-md" style="max-width: 320px">
          <span class="text-caption text-grey-6">{{ formatTime(progress) }}</span>
          <span class="text-caption text-grey-6">{{ formatTime(duration) }}</span>
        </div>

        <!-- Main controls -->
        <div class="row q-gutter-md items-center">
          <q-btn flat round dense :icon="playModeIcon" size="md" @click="cyclePlayMode">
            <q-tooltip>{{ playModeLabel }}</q-tooltip>
          </q-btn>
          <q-btn flat round dense icon="skip_previous" size="lg" :disable="!hasPrev" @click="onPrev" />
          <q-btn
            flat round dense
            :icon="isPlaying ? 'pause_circle' : 'play_circle'"
            size="xl"
            color="primary"
            @click="togglePlay"
          />
          <q-btn flat round dense icon="skip_next" size="lg" :disable="!hasNext" @click="onNext" />
          <q-btn flat round dense icon="lyrics" size="md" :disable="true">
            <q-tooltip>歌词（暂未接入）</q-tooltip>
          </q-btn>
        </div>

        <!-- Volume control -->
        <div class="row items-center q-mt-lg q-gutter-sm" style="max-width: 240px; width: 100%">
          <q-btn flat round dense :icon="volumeIcon" size="sm" @click="toggleMute" />
          <q-slider
            v-model="volume"
            :min="0"
            :max="1"
            :step="0.01"
            dense
            class="col"
            @update:model-value="onVolumeChange"
          />
        </div>
      </div>
    </div>
  </q-page>
</template>

<script setup lang="ts">
import { ref, computed, watch, onMounted, onBeforeUnmount } from 'vue'
import { useRouter } from 'vue-router'
import { Howl, Howler } from 'howler'
import { getTrackUrl } from '@/services/api'
import LoadingState from '@/components/LoadingState.vue'
import ErrorState from '@/components/ErrorState.vue'

interface TrackInfo {
  title: string
  url: string
}

const props = defineProps<{
  sourceId: string
  url: string
  tracks?: TrackInfo[]
  currentIndex?: number
}>()

const emit = defineEmits<{
  navigate: [url: string]
}>()

const router = useRouter()

const trackUrl = ref<string | null>(null)
const title = ref('音乐')
const artist = ref('')
const coverUrl = ref<string | null>(null)
const loading = ref(false)
const error = ref<string | null>(null)
const progress = ref(0)
const duration = ref(0)
const isPlaying = ref(false)
const volume = ref(0.8)
const isMuted = ref(false)
const playMode = ref<'list' | 'single' | 'shuffle'>('list')

let howl: Howl | null = null
let rafId: number | null = null

const hasPrev = computed(() => {
  if (!props.tracks || props.currentIndex == null) return false
  return props.currentIndex > 0
})

const hasNext = computed(() => {
  if (!props.tracks || props.currentIndex == null) return false
  return props.currentIndex < props.tracks.length - 1
})

const playModeIcon = computed(() => {
  if (playMode.value === 'single') return 'repeat_one'
  if (playMode.value === 'shuffle') return 'shuffle'
  return 'repeat'
})

const playModeLabel = computed(() => {
  if (playMode.value === 'single') return '单曲循环'
  if (playMode.value === 'shuffle') return '随机播放'
  return '列表循环'
})

const volumeIcon = computed(() => {
  if (isMuted.value || volume.value === 0) return 'volume_off'
  if (volume.value < 0.5) return 'volume_down'
  return 'volume_up'
})

function loadCoverFromSession() {
  try {
    const stored = sessionStorage.getItem('pholix-now-playing')
    if (stored) {
      const data = JSON.parse(stored)
      if (data.cover) coverUrl.value = data.cover
      if (data.title) title.value = data.title
      if (data.artist) artist.value = data.artist
    }
  } catch { /* ignore */ }
}

async function loadTrack() {
  if (!props.sourceId || !props.url) return
  loading.value = true
  error.value = null
  trackUrl.value = null
  progress.value = 0
  duration.value = 0
  isPlaying.value = false

  destroyHowl()
  loadCoverFromSession()

  try {
    const info = await getTrackUrl(props.sourceId, props.url)
    trackUrl.value = info.url

    howl = new Howl({
      src: [info.url],
      html5: true,
      volume: isMuted.value ? 0 : volume.value,
      onload: () => {
        duration.value = howl?.duration() ?? 0
      },
      onplay: () => {
        isPlaying.value = true
        startProgressUpdate()
        updateMediaSession()
      },
      onpause: () => { isPlaying.value = false },
      onstop: () => { isPlaying.value = false },
      onend: () => {
        isPlaying.value = false
        progress.value = 0
        handleTrackEnd()
      },
      onloaderror: () => {
        error.value = '音频加载失败'
        loading.value = false
      },
    })

    howl.play()
  } catch (e) {
    error.value = e instanceof Error ? e.message : '加载音频失败'
  } finally {
    loading.value = false
  }
}

function togglePlay() {
  if (!howl) return
  if (isPlaying.value) {
    howl.pause()
  } else {
    howl.play()
  }
}

function onSeek(value: number) {
  if (howl) howl.seek(value)
}

function startProgressUpdate() {
  if (rafId != null) cancelAnimationFrame(rafId)
  function update() {
    if (howl && isPlaying.value) {
      progress.value = howl.seek() as number
    }
    rafId = requestAnimationFrame(update)
  }
  update()
}

function stopProgressUpdate() {
  if (rafId != null) {
    cancelAnimationFrame(rafId)
    rafId = null
  }
}

function destroyHowl() {
  stopProgressUpdate()
  if (howl) {
    howl.unload()
    howl = null
  }
}

function handleTrackEnd() {
  if (playMode.value === 'single') {
    howl?.play()
    return
  }
  if (playMode.value === 'shuffle' && props.tracks && props.tracks.length > 1) {
    let idx: number
    do {
      idx = Math.floor(Math.random() * props.tracks.length)
    } while (idx === props.currentIndex && props.tracks.length > 1)
    emit('navigate', props.tracks[idx].url)
    return
  }
  if (hasNext.value) {
    onNext()
  } else if (props.tracks && props.tracks.length > 0) {
    emit('navigate', props.tracks[0].url)
  }
}

function cyclePlayMode() {
  const modes: ('list' | 'single' | 'shuffle')[] = ['list', 'single', 'shuffle']
  const idx = modes.indexOf(playMode.value)
  playMode.value = modes[(idx + 1) % modes.length]
}

function onVolumeChange(val: number | null) {
  if (val == null) return
  volume.value = val
  isMuted.value = false
  Howler.volume(val)
}

function toggleMute() {
  isMuted.value = !isMuted.value
  Howler.volume(isMuted.value ? 0 : volume.value)
}

function onPrev() {
  if (hasPrev.value && props.tracks && props.currentIndex != null) {
    const prevTrack = props.tracks[props.currentIndex - 1]
    if (prevTrack) emit('navigate', prevTrack.url)
  }
}

function onNext() {
  if (hasNext.value && props.tracks && props.currentIndex != null) {
    const nextTrack = props.tracks[props.currentIndex + 1]
    if (nextTrack) emit('navigate', nextTrack.url)
  }
}

function updateMediaSession() {
  if (!('mediaSession' in navigator)) return
  navigator.mediaSession.metadata = new MediaMetadata({
    title: title.value,
    artist: artist.value || undefined,
    artwork: coverUrl.value ? [{ src: coverUrl.value, sizes: '512x512', type: 'image/jpeg' }] : [],
  })
  navigator.mediaSession.setActionHandler('play', () => togglePlay())
  navigator.mediaSession.setActionHandler('pause', () => togglePlay())
  navigator.mediaSession.setActionHandler('previoustrack', hasPrev.value ? () => onPrev() : null)
  navigator.mediaSession.setActionHandler('nexttrack', hasNext.value ? () => onNext() : null)
}

function formatTime(seconds: number): string {
  const m = Math.floor(seconds / 60)
  const s = Math.floor(seconds % 60)
  return `${m}:${s.toString().padStart(2, '0')}`
}

watch([() => props.sourceId, () => props.url], loadTrack)
onMounted(loadTrack)
onBeforeUnmount(() => {
  destroyHowl()
})
</script>

<style scoped>
.music-reader {
  min-height: 100%;
}

.album-art {
  width: 220px;
  height: 220px;
  border-radius: 50%;
  background: rgba(128, 128, 128, 0.15);
  display: flex;
  align-items: center;
  justify-content: center;
  overflow: hidden;
  transition: transform 0.3s;
}

.album-art--spinning {
  animation: spin 12s linear infinite;
}

@keyframes spin {
  from { transform: rotate(0deg); }
  to { transform: rotate(360deg); }
}

.progress-slider {
  width: 100%;
  max-width: 320px;
}
</style>

<template>
  <q-page class="detail-page">
    <LoadingState
      v-if="loading && !detail"
      :skeleton="true"
      :skeleton-count="4"
      skeleton-height="120px"
    />

    <ErrorState
      v-else-if="error && !detail"
      :title="error"
      message="请检查网络连接或稍后重试"
      :retryable="true"
      @retry="loadDetail"
    >
      <template #actions>
        <q-btn
          v-if="sourceId"
          outline
          color="negative"
          icon="delete_outline"
          label="删除该源"
          @click="confirmDeleteSource"
        />
      </template>
    </ErrorState>

    <div v-else-if="detail" class="detail-content">
      <!-- ===== VIDEO TYPE: player on top ===== -->
      <template v-if="isVideo">
        <div class="player-section">
          <div ref="artRef" class="art-player-box" />
          <div v-if="!currentPlayUrl" class="player-placeholder flex flex-center">
            <div class="text-center text-white">
              <q-icon name="play_circle_outline" size="64px" class="q-mb-sm" />
              <div class="text-body1">选择剧集开始播放</div>
            </div>
          </div>

        </div>

        <div class="video-info-bar q-px-md q-py-sm">
          <div class="row items-center no-wrap">
            <div class="col">
              <div class="text-subtitle1 text-weight-medium ellipsis">{{ detail.title }}</div>
              <div class="text-caption text-grey-6">
                <span v-if="currentEpTitle">正在播放: {{ currentEpTitle }}</span>
                <span v-else>共 {{ totalEpisodeCount }} 集</span>
                <span v-if="detail.category"> · {{ detail.category }}</span>
              </div>
            </div>
            <q-btn
              :icon="isInBookshelf ? 'bookmark' : 'bookmark_border'"
              :color="isInBookshelf ? 'primary' : 'grey-6'"
              flat round dense
              :loading="bookshelfLoading"
              :disable="bookshelfLoading"
              @click="toggleBookshelf"
            />
            <q-btn
              icon="info_outline"
              flat round dense color="grey-6"
              @click="showInfoSheet = true"
            />
          </div>
        </div>

        <!-- Episode tabs + grid -->
        <div v-if="detail.episodes && detail.episodes.length > 0" class="episode-section">
          <q-tabs
            v-if="detail.episodes.length > 1"
            v-model="selectedEpisodeGroup"
            dense align="left"
            active-color="primary" indicator-color="primary"
            class="episode-tabs"
          >
            <q-tab
              v-for="(group, idx) in detail.episodes"
              :key="idx" :name="idx" :label="group.source_name"
            />
          </q-tabs>
          <div class="episode-grid q-px-md q-py-sm">
            <q-btn
              v-for="ep in currentEpisodes"
              :key="ep.url"
              :outline="currentPlayUrl !== ep.url"
              :unelevated="currentPlayUrl === ep.url"
              :color="currentPlayUrl === ep.url ? 'primary' : 'grey-7'"
              :text-color="currentPlayUrl === ep.url ? 'white' : undefined"
              size="sm" dense no-caps
              class="episode-btn"
              @click="playEpisode(ep)"
            >
              {{ ep.title || `第${ep.index + 1}集` }}
            </q-btn>
          </div>
        </div>
        <EmptyState
          v-else
          icon="video_library"
          title="暂无剧集"
          subtitle="该视频暂无可用剧集"
        />

        <!-- Info bottom sheet -->
        <q-dialog v-model="showInfoSheet" position="bottom">
          <q-card class="info-sheet">
            <q-card-section class="row items-center q-pb-none">
              <div class="text-h6">详情</div>
              <q-space />
              <q-btn icon="close" flat round dense v-close-popup />
            </q-card-section>
            <q-card-section>
              <div class="row q-gutter-md">
                <q-img
                  v-if="detail.cover"
                  :src="detail.cover"
                  class="info-cover"
                  ratio="3/4"
                >
                  <template #error>
                    <div class="absolute-full flex flex-center bg-grey-3">
                      <q-icon name="image_not_supported" size="36px" color="grey-6" />
                    </div>
                  </template>
                </q-img>
                <div class="col">
                  <div class="text-subtitle1 text-weight-medium q-mb-xs">{{ detail.title }}</div>
                  <div v-if="detail.author" class="text-caption text-grey-7">导演: {{ detail.author }}</div>
                  <div v-if="detail.category" class="text-caption text-grey-7">类型: {{ detail.category }}</div>
                </div>
              </div>
              <div v-if="detail.description" class="text-body2 text-grey-7 q-mt-md">
                {{ detail.description }}
              </div>
            </q-card-section>
          </q-card>
        </q-dialog>
      </template>

      <!-- ===== NON-VIDEO TYPES: original layout ===== -->
      <template v-else>
        <div class="top-section q-pa-md">
          <div class="row q-gutter-md">
            <div class="cover-col">
              <q-img
                v-if="detail.cover"
                :src="detail.cover"
                ratio="3/4"
                class="cover-img"
              >
                <template #error>
                  <div class="absolute-full flex flex-center bg-grey-3">
                    <q-icon name="image_not_supported" size="48px" color="grey-6" />
                  </div>
                </template>
              </q-img>
              <div v-else class="cover-placeholder flex flex-center bg-grey-3" style="aspect-ratio: 3/4; min-width: 120px">
                <q-icon name="article" size="48px" color="grey-6" />
              </div>
            </div>
            <div class="info-col col">
              <div class="text-h5 text-weight-medium q-mb-sm">{{ detail.title }}</div>
              <div v-if="detail.author" class="text-body2 text-grey-7 q-mb-xs">{{ detail.author }}</div>
              <div v-if="detail.category" class="q-mb-sm">
                <q-chip dense size="sm" color="primary" text-color="white">{{ detail.category }}</q-chip>
              </div>
              <q-btn
                :icon="isInBookshelf ? 'bookmark' : 'bookmark_border'"
                :color="isInBookshelf ? 'primary' : 'grey-7'"
                flat round
                :loading="bookshelfLoading"
                :disable="bookshelfLoading"
                @click="toggleBookshelf"
              />
              <q-expansion-item
                v-if="detail.description"
                icon="description" label="简介"
                header-class="text-body2" class="q-mt-sm"
              >
                <div class="text-body2 text-grey-7 q-pa-sm">{{ detail.description }}</div>
              </q-expansion-item>
            </div>
          </div>
        </div>

        <div class="content-section q-px-md q-pb-lg">
          <!-- Novel / Comic -->
          <template v-if="detail.meta.type === 'Novel' || detail.meta.type === 'Comic'">
            <div v-if="detail.chapters && detail.chapters.length > 0" class="chapter-list">
              <div class="text-subtitle1 q-mb-sm">目录</div>
              <q-virtual-scroll :items="detail.chapters" virtual-scroll-item-size="48" separator class="chapter-scroll">
                <template #default="{ item: chapter }">
                  <q-item clickable v-ripple @click="goToReader(detail.meta.type, chapter.url)">
                    <q-item-section><q-item-label>{{ chapter.title }}</q-item-label></q-item-section>
                    <q-item-section side><q-icon name="chevron_right" size="sm" color="grey" /></q-item-section>
                  </q-item>
                </template>
              </q-virtual-scroll>
            </div>
            <EmptyState v-else icon="menu_book" title="暂无章节" subtitle="该内容暂无可用章节" />
          </template>

          <!-- Music -->
          <template v-else-if="detail.meta.type === 'Music'">
            <div v-if="detail.tracks && detail.tracks.length > 0" class="track-list">
              <div class="text-subtitle1 q-mb-sm">曲目</div>
              <q-list separator>
                <q-item v-for="track in detail.tracks" :key="track.url" clickable v-ripple @click="goToReader('Music', track.url)">
                  <q-item-section avatar><q-icon name="music_note" color="primary" /></q-item-section>
                  <q-item-section>
                    <q-item-label>{{ track.title }}</q-item-label>
                    <q-item-label v-if="track.artist" caption>
                      {{ track.artist }}
                      <span v-if="track.duration"> · {{ formatDuration(track.duration) }}</span>
                    </q-item-label>
                  </q-item-section>
                  <q-item-section side><q-icon name="play_arrow" color="primary" /></q-item-section>
                </q-item>
              </q-list>
            </div>
            <EmptyState v-else icon="library_music" title="暂无曲目" subtitle="该专辑暂无可用曲目" />
          </template>

          <!-- Article -->
          <template v-else-if="detail.meta.type === 'Article'">
            <q-btn color="primary" icon="menu_book" label="阅读" unelevated @click="goToReader('Article', detail.url)" />
          </template>
        </div>
      </template>
    </div>
  </q-page>
</template>

<script setup lang="ts">
defineOptions({ name: 'DetailView' });

import { ref, computed, watch, onMounted, onBeforeUnmount, nextTick } from 'vue';
import { useRoute, useRouter } from 'vue-router';
import { Notify } from 'quasar';
import Artplayer from 'artplayer';
import Hls from 'hls.js';
import { getCurrentWindow } from '@tauri-apps/api/window';
import { Dialog } from 'quasar';
import {
  getDetail, getVideoUrl,
  addToBookshelf, removeFromBookshelf, listBookshelf,
  deleteRules,
  saveProgress, getProgress,
} from '@/services/api';
import type { ContentDetail, ContentItem, Episode } from '@/types/content';
import LoadingState from '@/components/LoadingState.vue';
import ErrorState from '@/components/ErrorState.vue';
import EmptyState from '@/components/EmptyState.vue';
import { setNowPlaying } from '@/composables/useNowPlaying';
import { useSubPageTitle } from '@/composables/useSubPageTitle';

const route = useRoute();
const router = useRouter();

const detail = ref<ContentDetail | null>(null);

useSubPageTitle(() => detail.value?.title ?? '详情');
const loading = ref(false);
const error = ref<string | null>(null);
const bookshelfLoading = ref(false);
const bookshelfIds = ref<Set<string>>(new Set());
const selectedEpisodeGroup = ref(0);
const showInfoSheet = ref(false);

const currentPlayUrl = ref<string | null>(null);
const currentEpTitle = ref('');
const artRef = ref<HTMLDivElement | null>(null);
let art: Artplayer | null = null;
let currentEpIndex = 0;
let lastProgressSaveMs = 0;

const sourceId = computed(() => String(route.params.sourceId ?? ''));
const urlParam = computed(() => String(route.params.url ?? ''));
const decodedUrl = computed(() => {
  try { return decodeURIComponent(urlParam.value); }
  catch { return urlParam.value; }
});

const isVideo = computed(() => detail.value?.meta?.type === 'Video');
const isInBookshelf = computed(() => detail.value && bookshelfIds.value.has(detail.value.id));

const currentEpisodes = computed(() => {
  if (!detail.value?.episodes?.length) return [];
  return detail.value.episodes[selectedEpisodeGroup.value]?.episodes ?? [];
});

const totalEpisodeCount = computed(() => {
  if (!detail.value?.episodes) return 0;
  return detail.value.episodes.reduce((sum, g) => sum + g.episodes.length, 0);
});

function confirmDeleteSource() {
  if (!sourceId.value) return;
  Dialog.create({
    title: '删除来源',
    message: '确定要删除该来源吗？删除后不可恢复。',
    cancel: { flat: true, label: '取消' },
    ok: { color: 'negative', label: '删除' },
    persistent: true,
  }).onOk(async () => {
    try {
      await deleteRules([sourceId.value]);
      Notify.create({ type: 'positive', message: '来源已删除' });
      router.back();
    } catch (e) {
      Notify.create({ type: 'negative', message: e instanceof Error ? e.message : '删除失败' });
    }
  });
}

// ---- Data loading ----

async function loadDetail() {
  if (!sourceId.value || !decodedUrl.value) { error.value = '缺少参数'; return; }
  loading.value = true;
  error.value = null;
  try {
    detail.value = await getDetail(sourceId.value, decodedUrl.value);
    selectedEpisodeGroup.value = 0;
    currentPlayUrl.value = null;
    currentEpTitle.value = '';
    if (detail.value.meta.type === 'Video' && detail.value.episodes?.length) {
      await nextTick();
      await autoPlayFromHistory();
    }
  } catch (e) {
    error.value = e instanceof Error ? e.message : '加载详情失败';
    detail.value = null;
  } finally {
    loading.value = false;
  }
}

async function loadBookshelfIds() {
  try {
    const items = await listBookshelf(undefined, undefined, 0, 100000);
    bookshelfIds.value = new Set(items.map((i) => i.id));
  } catch { bookshelfIds.value = new Set(); }
}

async function toggleBookshelf() {
  if (!detail.value || bookshelfLoading.value) return;
  bookshelfLoading.value = true;
  try {
    if (isInBookshelf.value) {
      await removeFromBookshelf([detail.value.id]);
      bookshelfIds.value.delete(detail.value.id);
    } else {
      await addToBookshelf(detail.value as ContentItem);
      bookshelfIds.value.add(detail.value.id);
    }
  } catch (e) {
    Notify.create({ type: 'negative', message: e instanceof Error ? e.message : '操作失败' });
  } finally { bookshelfLoading.value = false; }
}

// ---- Auto-play from history ----

interface VideoProgressData {
  episode_group: number;
  episode_url: string;
  episode_title: string;
  episode_index: number;
  current_time?: number;
}

async function autoPlayFromHistory() {
  if (!detail.value?.episodes?.length) return;

  try {
    const progress = await getProgress(detail.value.id) as VideoProgressData | null;
    if (progress?.episode_url) {
      const savedTime = progress.current_time || 0;
      const groupIdx = progress.episode_group ?? 0;
      if (groupIdx < detail.value.episodes.length) {
        const ep = detail.value.episodes[groupIdx].episodes.find(e => e.url === progress.episode_url);
        if (ep) {
          selectedEpisodeGroup.value = groupIdx;
          playEpisode(ep, savedTime);
          return;
        }
      }
      for (let i = 0; i < detail.value.episodes.length; i++) {
        const ep = detail.value.episodes[i].episodes.find(e => e.url === progress.episode_url);
        if (ep) {
          selectedEpisodeGroup.value = i;
          playEpisode(ep, savedTime);
          return;
        }
      }
    }
  } catch { /* ignore */ }

  const firstGroup = detail.value.episodes[0];
  if (firstGroup?.episodes?.length) {
    selectedEpisodeGroup.value = 0;
    playEpisode(firstGroup.episodes[0]);
  }
}

// ---- Video playback ----

function hlsCustomPlay(video: HTMLMediaElement, url: string, artInstance: Artplayer) {
  if (Hls.isSupported()) {
    if (artInstance.hls) (artInstance.hls as Hls).destroy();
    const hls = new Hls({ maxBufferLength: 30, maxMaxBufferLength: 60 });
    hls.loadSource(url);
    hls.attachMedia(video);
    artInstance.hls = hls;
    artInstance.on('destroy', () => hls.destroy());
  } else if (video.canPlayType('application/vnd.apple.mpegurl')) {
    video.src = url;
  }
}

const needsHlsJs = Hls.isSupported();

function destroyArt() {
  if (art) { art.destroy(false); art = null; }
}

function saveProgressWithTime() {
  if (!art || !detail.value || !currentPlayUrl.value) return;
  saveProgress(detail.value.id, sourceId.value, 'Video', {
    episode_group: selectedEpisodeGroup.value,
    episode_url: currentPlayUrl.value,
    episode_title: currentEpTitle.value,
    episode_index: currentEpIndex,
    current_time: art.currentTime || 0,
  } as VideoProgressData).catch(() => {});
}

async function playEpisode(ep: Episode, seekTo?: number) {
  if (currentPlayUrl.value === ep.url) return;

  currentPlayUrl.value = ep.url;
  currentEpTitle.value = ep.title || `第${ep.index + 1}集`;
  currentEpIndex = ep.index;

  if (detail.value) {
    const progressData: VideoProgressData = {
      episode_group: selectedEpisodeGroup.value,
      episode_url: ep.url,
      episode_title: currentEpTitle.value,
      episode_index: ep.index,
    };
    saveProgress(detail.value.id, sourceId.value, 'Video', progressData).catch(() => {});
  }

  try {
    const info = await getVideoUrl(sourceId.value, ep.url);
    await nextTick();
    setupPlayer(info.url);
    if (seekTo && seekTo > 0 && art) {
      const player = art;
      player.once('video:canplay', () => {
        player.currentTime = seekTo;
      });
    }
    setNowPlaying({
      title: detail.value?.title ?? '',
      episodeTitle: currentEpTitle.value,
      routePath: route.fullPath,
    });
  } catch (e) {
    Notify.create({ type: 'negative', message: e instanceof Error ? e.message : '获取播放地址失败' });
  }
}

function setupPlayer(url: string) {
  const container = artRef.value;
  if (!container) return;

  const isHls = /\.m3u8(\?|$)/i.test(url) || url.includes('m3u8');

  if (art) {
    // Reuse existing player, just switch URL
    if (isHls && needsHlsJs) {
      if (art.hls) (art.hls as Hls).destroy();
      const hls = new Hls({ maxBufferLength: 30, maxMaxBufferLength: 60 });
      hls.loadSource(url);
      hls.attachMedia(art.video);
      art.hls = hls;
    } else {
      art.switchUrl(url);
    }
    return;
  }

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

  if (isHls && needsHlsJs) {
    opts.customType = { m3u8: hlsCustomPlay };
    opts.type = 'm3u8';
  }

  art = new Artplayer(opts);

  art.on('dblclick', () => {
    art!.fullscreenWeb = !art!.fullscreenWeb;
  });

  art.on('video:timeupdate', () => {
    const now = Date.now();
    if (now - lastProgressSaveMs > 15000) {
      lastProgressSaveMs = now;
      saveProgressWithTime();
    }
  });

  const tauriWin = getCurrentWindow();
  art.on('fullscreenWeb', (state: boolean) => {
    tauriWin.setFullscreen(state);
  });
}

// ---- Non-video navigation ----

function goToReader(type: string, itemUrl: string) {
  const targetRoute = router.resolve({
    name: 'reader',
    params: { type, sourceId: sourceId.value, url: encodeURIComponent(itemUrl) },
  });
  if (route.fullPath === targetRoute.fullPath) return;

  if (type === 'Music' && detail.value?.tracks) {
    try {
      sessionStorage.setItem('pholix-music-tracks', JSON.stringify(
        detail.value.tracks.map(t => ({ title: t.title, url: t.url }))
      ));
    } catch { /* ignore */ }
  }
  router.push({
    name: 'reader',
    params: { type, sourceId: sourceId.value, url: encodeURIComponent(itemUrl) },
  });
}

function formatDuration(seconds: number): string {
  const m = Math.floor(seconds / 60);
  const s = Math.floor(seconds % 60);
  return `${m}:${s.toString().padStart(2, '0')}`;
}

watch([sourceId, decodedUrl], loadDetail);
onMounted(() => { loadDetail(); loadBookshelfIds(); });
onBeforeUnmount(() => {
  saveProgressWithTime();
  destroyArt();
});
</script>

<style>
.detail-page { min-height: 100%; }
.detail-content { padding-bottom: 24px; }

/* ===== Video layout ===== */
.player-section {
  position: relative;
  width: 100%;
  aspect-ratio: 16 / 9;
  background: #000;
}

.art-player-box {
  position: absolute;
  inset: 0;
}

.player-placeholder {
  position: absolute;
  inset: 0;
  background: linear-gradient(135deg, #1a1a2e 0%, #16213e 100%);
}

.video-info-bar {
  background: #fafafa;
  border-bottom: 1px solid rgba(0, 0, 0, 0.08);
}
.body--dark .video-info-bar {
  background: #1e1e1e;
  border-bottom: 1px solid rgba(255, 255, 255, 0.08);
}

.episode-section {
  border-bottom: 1px solid rgba(0, 0, 0, 0.06);
}
.body--dark .episode-section {
  border-bottom: 1px solid rgba(255, 255, 255, 0.06);
}

.episode-tabs {
  border-bottom: 1px solid rgba(0, 0, 0, 0.06);
}
.body--dark .episode-tabs {
  border-bottom: 1px solid rgba(255, 255, 255, 0.06);
}

.episode-grid {
  display: grid;
  grid-template-columns: repeat(auto-fill, minmax(72px, 1fr));
  gap: 6px;
  max-height: 240px;
  overflow-y: auto;
}

.episode-btn {
  min-height: 32px;
  font-size: 12px;
}

.info-sheet {
  width: 100%;
  max-width: 600px;
  border-radius: 16px 16px 0 0;
}

.info-cover {
  width: 100px;
  border-radius: 8px;
  flex-shrink: 0;
}

/* ===== Non-video layout ===== */
.top-section { border-bottom: 1px solid rgba(0, 0, 0, 0.08); }
.body--dark .top-section { border-bottom: 1px solid rgba(255, 255, 255, 0.08); }
.cover-col { flex-shrink: 0; }
.cover-img { border-radius: 8px; max-width: 140px; }
.cover-placeholder { border-radius: 8px; min-width: 120px; }
.info-col { min-width: 0; }
.chapter-list { margin-top: 16px; }
.chapter-scroll {
  max-height: 400px;
  border: 1px solid rgba(0, 0, 0, 0.08);
  border-radius: 8px;
}
.body--dark .chapter-scroll {
  border-color: rgba(255, 255, 255, 0.08);
}
.track-list { margin-top: 16px; }
</style>

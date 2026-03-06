<template>
  <q-page class="detail-page">
    <LoadingState v-if="loading && !detail" :skeleton="true" :skeleton-count="4" skeleton-height="120px" />

    <ErrorState
      v-else-if="error && !detail"
      :title="error"
      message="请检查网络连接或稍后重试"
      :retryable="true"
      @retry="loadDetail"
    >
      <template #actions>
        <q-btn v-if="sourceId" outline color="negative" icon="delete_outline" label="删除该源" @click="confirmDeleteSource" />
      </template>
    </ErrorState>

    <div v-else-if="detail" class="detail-content">
      <!-- ===== VIDEO: player + episodes ===== -->
      <template v-if="isVideo">
        <div class="player-section">
          <div ref="artRef" class="art-player-box" />
          <div v-if="!currentPlayUrl" class="player-placeholder flex flex-center">
            <div class="text-center text-white">
              <q-icon name="play_circle_outline" size="64px" class="q-mb-sm" />
              <div>选择剧集开始播放</div>
            </div>
          </div>
        </div>

        <div class="video-info-bar">
          <div class="info-row">
            <div class="info-text">
              <div class="detail-title line-clamp-1">{{ detail.title }}</div>
              <div class="detail-sub pholix-text-secondary">
                <span v-if="currentEpTitle">正在播放: {{ currentEpTitle }}</span>
                <span v-else>共 {{ totalEpisodeCount }} 集</span>
                <span v-if="detail.category"> · {{ detail.category }}</span>
              </div>
            </div>
            <q-btn
              :icon="isInBookshelf ? 'bookmark' : 'bookmark_border'"
              :color="isInBookshelf ? 'primary' : undefined"
              flat round dense
              :loading="bookshelfLoading"
              @click="toggleBookshelf"
            />
            <q-btn icon="info_outline" flat round dense @click="showInfoSheet = true" />
          </div>
        </div>

        <div v-if="detail.episodes && detail.episodes.length > 0" class="episode-section">
          <q-tabs
            v-if="detail.episodes.length > 1"
            v-model="selectedEpisodeGroup"
            dense align="left"
            active-color="primary" indicator-color="primary"
            class="episode-tabs"
          >
            <q-tab v-for="(group, idx) in detail.episodes" :key="idx" :name="idx" :label="group.source_name" />
          </q-tabs>
          <div class="episode-grid">
            <q-btn
              v-for="ep in currentEpisodes" :key="ep.url"
              :outline="currentPlayUrl !== ep.url"
              :unelevated="currentPlayUrl === ep.url"
              :color="currentPlayUrl === ep.url ? 'primary' : undefined"
              :text-color="currentPlayUrl === ep.url ? 'white' : undefined"
              size="sm" dense no-caps
              class="episode-btn"
              @click="playEpisode(ep)"
            >{{ ep.title || `第${ep.index + 1}集` }}</q-btn>
          </div>
        </div>
        <EmptyState v-else icon="video_library" title="暂无剧集" />

        <!-- Info sheet -->
        <q-dialog v-model="showInfoSheet" position="bottom">
          <q-card class="info-sheet">
            <q-card-section class="row items-center q-pb-none">
              <div class="text-h6">详情</div>
              <q-space /><q-btn icon="close" flat round dense v-close-popup />
            </q-card-section>
            <q-card-section>
              <div class="row q-gutter-md">
                <ProxiedImage v-if="detail.cover" :src="detail.cover" :source-id="sourceId" class="info-cover" ratio="3/4" />
                <div class="col">
                  <div class="text-subtitle1 text-weight-medium q-mb-xs">{{ detail.title }}</div>
                  <div v-if="detail.author" class="pholix-text-secondary">导演: {{ detail.author }}</div>
                  <div v-if="detail.category" class="pholix-text-secondary">类型: {{ detail.category }}</div>
                </div>
              </div>
              <div v-if="detail.description" class="pholix-text-secondary q-mt-md">{{ detail.description }}</div>
            </q-card-section>
          </q-card>
        </q-dialog>
      </template>

      <!-- ===== NON-VIDEO: responsive layout ===== -->
      <template v-else>
        <div class="detail-layout" :class="{ 'detail-layout--desktop': isDesktop }">
          <!-- Left: Cover + Info -->
          <div class="detail-left">
            <div class="cover-area">
              <ProxiedImage
                v-if="detail.cover" :src="detail.cover" :source-id="sourceId" ratio="3/4"
                class="detail-cover"
              >
                <template #error>
                  <div class="absolute-full flex flex-center bg-grey-3">
                    <q-icon name="image_not_supported" size="48px" color="grey-6" />
                  </div>
                </template>
              </ProxiedImage>
              <div v-else class="cover-placeholder flex flex-center" style="aspect-ratio: 3/4">
                <q-icon name="article" size="48px" color="grey-6" />
              </div>
            </div>

            <div class="meta-area">
              <div class="detail-title-lg">{{ detail.title }}</div>
              <div v-if="detail.author" class="detail-author pholix-text-secondary">{{ detail.author }}</div>
              <div v-if="detail.category" class="detail-category">
                <q-badge color="primary" :label="detail.category" />
              </div>

              <!-- Action buttons -->
              <div class="action-buttons">
                <q-btn
                  :icon="isInBookshelf ? 'bookmark' : 'bookmark_border'"
                  :color="isInBookshelf ? 'primary' : undefined"
                  :label="isInBookshelf ? '已收藏' : '收藏'"
                  outline
                  :loading="bookshelfLoading"
                  @click="toggleBookshelf"
                />
                <q-btn
                  v-if="detail.meta.type === 'Novel' || detail.meta.type === 'Comic'"
                  color="primary"
                  :label="continueLabel"
                  icon="menu_book"
                  unelevated
                  @click="continueReading"
                />
                <q-btn
                  v-if="detail.meta.type === 'Article'"
                  color="primary" icon="menu_book" label="阅读"
                  unelevated @click="goToReader('Article', detail.url)"
                />
                <q-btn
                  v-if="detail.meta.type === 'Music' && detail.tracks?.length"
                  color="primary" icon="play_arrow" label="播放全部"
                  unelevated @click="goToReader('Music', detail.tracks[0].url)"
                />
              </div>

              <q-expansion-item v-if="detail.description" icon="description" label="简介" header-class="text-body2" class="q-mt-sm">
                <div class="pholix-text-secondary q-pa-sm">{{ detail.description }}</div>
              </q-expansion-item>
            </div>
          </div>

          <!-- Right: Content list -->
          <div class="detail-right">
            <!-- Novel / Comic chapters -->
            <template v-if="detail.meta.type === 'Novel' || detail.meta.type === 'Comic'">
              <div v-if="detail.chapters && detail.chapters.length > 0" class="chapter-section">
                <div class="section-header">
                  <span class="section-title">目录 ({{ detail.chapters.length }})</span>
                  <q-btn flat dense size="sm" :icon="chapterReversed ? 'arrow_upward' : 'arrow_downward'" :label="chapterReversed ? '正序' : '倒序'" @click="chapterReversed = !chapterReversed" />
                </div>
                <!-- Chapter search -->
                <div class="chapter-search-area">
                  <div class="chapter-search-wrap">
                    <q-icon name="search" size="16px" class="pholix-text-secondary" />
                    <input v-model="chapterSearchQuery" type="text" class="chapter-search-input" placeholder="搜索章节..." />
                  </div>
                </div>
                <q-virtual-scroll :items="displayChapters" virtual-scroll-item-size="48" separator class="chapter-scroll">
                  <template #default="{ item: chapter }">
                    <q-item clickable v-ripple class="chapter-item" @click="goToReader(detail!.meta.type, chapter.url)">
                      <q-item-section><q-item-label>{{ chapter.title }}</q-item-label></q-item-section>
                      <q-item-section side><q-icon name="chevron_right" size="sm" class="pholix-text-secondary" /></q-item-section>
                    </q-item>
                  </template>
                </q-virtual-scroll>
              </div>
              <EmptyState v-else icon="menu_book" title="暂无章节" />
            </template>

            <!-- Music tracks -->
            <template v-else-if="detail.meta.type === 'Music'">
              <div v-if="detail.tracks && detail.tracks.length > 0" class="track-section">
                <div class="section-header">
                  <span class="section-title">曲目 ({{ detail.tracks.length }})</span>
                </div>
                <q-list separator class="track-list">
                  <q-item
                    v-for="(track, idx) in detail.tracks" :key="track.url"
                    clickable v-ripple
                    :class="{ 'track-active': playingTrackUrl === track.url }"
                    @click="goToReader('Music', track.url)"
                  >
                    <q-item-section avatar>
                      <span class="track-index" :class="{ 'text-primary': playingTrackUrl === track.url }">
                        {{ playingTrackUrl === track.url ? '♫' : idx + 1 }}
                      </span>
                    </q-item-section>
                    <q-item-section>
                      <q-item-label :class="{ 'text-primary': playingTrackUrl === track.url }">{{ track.title }}</q-item-label>
                      <q-item-label v-if="track.artist" caption>{{ track.artist }}</q-item-label>
                    </q-item-section>
                    <q-item-section side class="pholix-text-secondary">
                      {{ track.duration ? formatDuration(track.duration) : '' }}
                    </q-item-section>
                  </q-item>
                </q-list>
              </div>
              <EmptyState v-else icon="library_music" title="暂无曲目" />
            </template>
          </div>
        </div>
      </template>
    </div>
  </q-page>
</template>

<script setup lang="ts">
defineOptions({ name: 'DetailView' });

import { ref, computed, watch, onMounted, onBeforeUnmount, nextTick } from 'vue';
import { useRoute, useRouter } from 'vue-router';
import { useQuasar, Notify, Dialog } from 'quasar';
import Artplayer from 'artplayer';
import Hls from 'hls.js';
import { getCurrentWindow } from '@tauri-apps/api/window';
import {
  getDetail, getVideoUrl,
  addToBookshelf, removeFromBookshelf, listBookshelf,
  deleteRules,
  saveProgress, getProgress,
} from '@/services/api';
import type { ContentDetail, ContentItem, Episode, Chapter } from '@/types/content';
import LoadingState from '@/components/LoadingState.vue';
import ErrorState from '@/components/ErrorState.vue';
import EmptyState from '@/components/EmptyState.vue';
import { setNowPlaying } from '@/composables/useNowPlaying';
import { useSubPageTitle } from '@/composables/useSubPageTitle';
import ProxiedImage from '@/components/ProxiedImage.vue';

const $q = useQuasar();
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
const chapterReversed = ref(false);
const chapterSearchQuery = ref('');
const playingTrackUrl = ref<string | null>(null);

const currentPlayUrl = ref<string | null>(null);
const currentEpTitle = ref('');
const artRef = ref<HTMLDivElement | null>(null);
let art: Artplayer | null = null;
let currentEpIndex = 0;
let lastProgressSaveMs = 0;

const isDesktop = computed(() => $q.screen.width >= 768);
const sourceId = computed(() => String(route.params.sourceId ?? ''));
const urlParam = computed(() => String(route.params.url ?? ''));
const decodedUrl = computed(() => { try { return decodeURIComponent(urlParam.value); } catch { return urlParam.value; } });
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

const displayChapters = computed(() => {
  let list = detail.value?.chapters ?? [];
  if (chapterSearchQuery.value.trim()) {
    const q = chapterSearchQuery.value.trim().toLowerCase();
    list = list.filter(c => c.title.toLowerCase().includes(q));
  }
  if (chapterReversed.value) list = [...list].reverse();
  return list;
});

const continueLabel = computed(() => {
  return '继续阅读';
});

function continueReading() {
  if (!detail.value?.chapters?.length) return;
  goToReader(detail.value.meta.type, detail.value.chapters[0].url);
}

function confirmDeleteSource() {
  if (!sourceId.value) return;
  Dialog.create({
    title: '删除来源', message: '确定要删除该来源吗？',
    cancel: { flat: true, label: '取消' }, ok: { color: 'negative', label: '删除' }, persistent: true,
  }).onOk(async () => {
    try { await deleteRules([sourceId.value]); Notify.create({ type: 'positive', message: '来源已删除' }); router.back(); }
    catch (e) { Notify.create({ type: 'negative', message: e instanceof Error ? e.message : '删除失败' }); }
  });
}

async function loadDetail() {
  if (!sourceId.value || !decodedUrl.value) { error.value = '缺少参数'; return; }
  loading.value = true; error.value = null;
  try {
    detail.value = await getDetail(sourceId.value, decodedUrl.value);
    selectedEpisodeGroup.value = 0; currentPlayUrl.value = null; currentEpTitle.value = '';
    if (detail.value.meta.type === 'Video' && detail.value.episodes?.length) {
      await nextTick(); await autoPlayFromHistory();
    }
  } catch (e) { error.value = e instanceof Error ? e.message : '加载详情失败'; detail.value = null; }
  finally { loading.value = false; }
}

async function loadBookshelfIds() {
  try { const items = await listBookshelf(undefined, undefined, 0, 100000); bookshelfIds.value = new Set(items.map(i => i.id)); }
  catch { bookshelfIds.value = new Set(); }
}

async function toggleBookshelf() {
  if (!detail.value || bookshelfLoading.value) return;
  bookshelfLoading.value = true;
  try {
    if (isInBookshelf.value) { await removeFromBookshelf([detail.value.id]); bookshelfIds.value.delete(detail.value.id); }
    else { await addToBookshelf(detail.value as ContentItem); bookshelfIds.value.add(detail.value.id); }
  } catch (e) { Notify.create({ type: 'negative', message: e instanceof Error ? e.message : '操作失败' }); }
  finally { bookshelfLoading.value = false; }
}

interface VideoProgressData { episode_group: number; episode_url: string; episode_title: string; episode_index: number; current_time?: number; }

async function autoPlayFromHistory() {
  if (!detail.value?.episodes?.length) return;
  try {
    const progress = await getProgress(detail.value.id) as VideoProgressData | null;
    if (progress?.episode_url) {
      const savedTime = progress.current_time || 0;
      const groupIdx = progress.episode_group ?? 0;
      if (groupIdx < detail.value.episodes.length) {
        const ep = detail.value.episodes[groupIdx].episodes.find(e => e.url === progress.episode_url);
        if (ep) { selectedEpisodeGroup.value = groupIdx; playEpisode(ep, savedTime); return; }
      }
      for (let i = 0; i < detail.value.episodes.length; i++) {
        const ep = detail.value.episodes[i].episodes.find(e => e.url === progress.episode_url);
        if (ep) { selectedEpisodeGroup.value = i; playEpisode(ep, savedTime); return; }
      }
    }
  } catch {}
  const first = detail.value.episodes[0]; if (first?.episodes?.length) { selectedEpisodeGroup.value = 0; playEpisode(first.episodes[0]); }
}

function hlsCustomPlay(video: HTMLMediaElement, url: string, artInstance: Artplayer) {
  if (Hls.isSupported()) {
    if (artInstance.hls) (artInstance.hls as Hls).destroy();
    const hls = new Hls({ maxBufferLength: 30, maxMaxBufferLength: 60 });
    hls.loadSource(url); hls.attachMedia(video); artInstance.hls = hls;
    artInstance.on('destroy', () => hls.destroy());
  } else if (video.canPlayType('application/vnd.apple.mpegurl')) { video.src = url; }
}

const needsHlsJs = Hls.isSupported();
function destroyArt() { if (art) { art.destroy(false); art = null; } }

function saveProgressWithTime() {
  if (!art || !detail.value || !currentPlayUrl.value) return;
  saveProgress(detail.value.id, sourceId.value, 'Video', {
    episode_group: selectedEpisodeGroup.value, episode_url: currentPlayUrl.value,
    episode_title: currentEpTitle.value, episode_index: currentEpIndex, current_time: art.currentTime || 0,
  }).catch(() => {});
}

async function playEpisode(ep: Episode, seekTo?: number) {
  if (currentPlayUrl.value === ep.url) return;
  currentPlayUrl.value = ep.url; currentEpTitle.value = ep.title || `第${ep.index + 1}集`; currentEpIndex = ep.index;
  if (detail.value) saveProgress(detail.value.id, sourceId.value, 'Video', { episode_group: selectedEpisodeGroup.value, episode_url: ep.url, episode_title: currentEpTitle.value, episode_index: ep.index }).catch(() => {});
  try {
    const info = await getVideoUrl(sourceId.value, ep.url);
    await nextTick(); setupPlayer(info.url);
    if (seekTo && seekTo > 0 && art) { const p = art; p.once('video:canplay', () => { p.currentTime = seekTo; }); }
    setNowPlaying({ title: detail.value?.title ?? '', episodeTitle: currentEpTitle.value, routePath: route.fullPath });
  } catch (e) { Notify.create({ type: 'negative', message: e instanceof Error ? e.message : '获取播放地址失败' }); }
}

function setupPlayer(url: string) {
  const container = artRef.value; if (!container) return;
  const isHls = /\.m3u8(\?|$)/i.test(url) || url.includes('m3u8');
  if (art) {
    if (isHls && needsHlsJs) {
      if (art.hls) (art.hls as Hls).destroy();
      const hls = new Hls({ maxBufferLength: 30, maxMaxBufferLength: 60 });
      hls.loadSource(url); hls.attachMedia(art.video); art.hls = hls;
    } else { art.switchUrl(url); }
    return;
  }
  const opts: ConstructorParameters<typeof Artplayer>[0] = {
    container, url, volume: 0.8, autoplay: true, pip: true, autoSize: false, autoMini: true,
    screenshot: false, setting: true, loop: false, flip: true, playbackRate: true, aspectRatio: true,
    fullscreen: false, fullscreenWeb: true, miniProgressBar: true, mutex: true, backdrop: true,
    hotkey: true, playsInline: true, lock: true, fastForward: true, autoPlayback: true, autoOrientation: true,
    theme: '#5C6BC0', lang: 'zh-cn', moreVideoAttr: { crossOrigin: 'anonymous' },
  };
  if (isHls && needsHlsJs) { opts.customType = { m3u8: hlsCustomPlay }; opts.type = 'm3u8'; }
  art = new Artplayer(opts);
  art.on('dblclick', () => { art!.fullscreenWeb = !art!.fullscreenWeb; });
  art.on('video:timeupdate', () => { const now = Date.now(); if (now - lastProgressSaveMs > 15000) { lastProgressSaveMs = now; saveProgressWithTime(); } });
  const tauriWin = getCurrentWindow();
  art.on('fullscreenWeb', (state: boolean) => { tauriWin.setFullscreen(state); });
}

function goToReader(type: string, itemUrl: string) {
  const target = router.resolve({ name: 'reader', params: { type, sourceId: sourceId.value, url: encodeURIComponent(itemUrl) } });
  if (route.fullPath === target.fullPath) return;
  if (type === 'Music' && detail.value?.tracks) {
    try { sessionStorage.setItem('pholix-music-tracks', JSON.stringify(detail.value.tracks.map(t => ({ title: t.title, url: t.url })))); } catch {}
  }
  router.push(target);
}

function formatDuration(seconds: number): string {
  const m = Math.floor(seconds / 60); const s = Math.floor(seconds % 60);
  return `${m}:${s.toString().padStart(2, '0')}`;
}

watch([sourceId, decodedUrl], loadDetail);
onMounted(() => { loadDetail(); loadBookshelfIds(); });
onBeforeUnmount(() => { saveProgressWithTime(); destroyArt(); });
</script>

<style scoped>
.detail-page { min-height: 100%; }
.detail-content { padding-bottom: var(--pholix-space-2xl); }

/* Video */
.player-section { position: relative; width: 100%; aspect-ratio: 16 / 9; background: #000; }
.art-player-box { position: absolute; inset: 0; }
.player-placeholder { position: absolute; inset: 0; background: linear-gradient(135deg, #1a1a2e 0%, #16213e 100%); }

.video-info-bar {
  padding: var(--pholix-space-sm) var(--pholix-space-base);
  background: var(--pholix-bg-surface);
  border-bottom: 1px solid var(--pholix-divider);
}

.info-row { display: flex; align-items: center; gap: var(--pholix-space-sm); }
.info-text { flex: 1; min-width: 0; }
.detail-title { font-size: var(--pholix-text-md); font-weight: 600; color: var(--pholix-text-primary); }
.detail-sub { font-size: var(--pholix-text-sm); margin-top: 2px; }

.episode-section { border-bottom: 1px solid var(--pholix-divider); }
.episode-tabs { border-bottom: 1px solid var(--pholix-divider); }

.episode-grid {
  display: grid;
  grid-template-columns: repeat(auto-fill, minmax(72px, 1fr));
  gap: 6px;
  padding: var(--pholix-space-sm) var(--pholix-space-base);
  max-height: 240px;
  overflow-y: auto;
}

.episode-btn { min-height: 32px; font-size: 12px; border-radius: var(--pholix-radius-sm); }

.info-sheet { width: 100%; max-width: 600px; border-radius: var(--pholix-radius-lg) var(--pholix-radius-lg) 0 0; }
.info-cover { width: 100px; border-radius: var(--pholix-radius-md); flex-shrink: 0; }

/* Non-video responsive layout */
.detail-layout {
  padding: var(--pholix-space-base);
}

.detail-layout--desktop {
  display: flex;
  gap: var(--pholix-space-lg);
}

.detail-left {
  display: flex;
  gap: var(--pholix-space-base);
}

.detail-layout--desktop .detail-left {
  flex-direction: column;
  width: 280px;
  flex-shrink: 0;
}

.detail-layout--desktop .detail-right {
  flex: 1;
  min-width: 0;
}

.cover-area { flex-shrink: 0; }
.detail-cover { border-radius: var(--pholix-radius-md); max-width: 160px; }
.cover-placeholder { border-radius: var(--pholix-radius-md); min-width: 120px; background: var(--pholix-bg-secondary); }

.meta-area { flex: 1; min-width: 0; }
.detail-title-lg { font-size: var(--pholix-text-xl); font-weight: 700; color: var(--pholix-text-primary); }
.detail-author { font-size: var(--pholix-text-base); margin-top: var(--pholix-space-xs); }
.detail-category { margin-top: var(--pholix-space-xs); }

.action-buttons {
  display: flex;
  gap: var(--pholix-space-sm);
  margin-top: var(--pholix-space-base);
  flex-wrap: wrap;
}

/* Chapter section */
.chapter-section { margin-top: var(--pholix-space-base); }

.section-header {
  display: flex; align-items: center; justify-content: space-between;
  margin-bottom: var(--pholix-space-sm);
}

.section-title { font-size: var(--pholix-text-md); font-weight: 600; color: var(--pholix-text-primary); }

.chapter-search-area { margin-bottom: var(--pholix-space-sm); }

.chapter-search-wrap {
  display: flex; align-items: center; gap: var(--pholix-space-xs);
  padding: 0 var(--pholix-space-sm); height: 36px;
  background: var(--pholix-bg-secondary); border-radius: var(--pholix-radius-sm);
}

.chapter-search-input {
  flex: 1; border: none; outline: none; background: transparent;
  font-size: var(--pholix-text-sm); color: var(--pholix-text-primary);
}
.chapter-search-input::placeholder { color: var(--pholix-text-disabled); }

.chapter-scroll {
  max-height: 400px;
  border: 1px solid var(--pholix-divider);
  border-radius: var(--pholix-radius-md);
}

.chapter-item { min-height: 44px; }

/* Track section */
.track-section { margin-top: var(--pholix-space-base); }
.track-list { border: 1px solid var(--pholix-divider); border-radius: var(--pholix-radius-md); }
.track-index { font-size: var(--pholix-text-sm); min-width: 24px; text-align: center; color: var(--pholix-text-secondary); }
.track-active { background: rgba(92, 107, 192, 0.08); }
</style>

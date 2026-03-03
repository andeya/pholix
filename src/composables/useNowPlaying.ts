import { ref, computed } from 'vue';

export interface NowPlayingInfo {
  title: string;
  episodeTitle: string;
  routePath: string;
}

const _info = ref<NowPlayingInfo | null>(null);

export const nowPlaying = computed(() => _info.value);
export const hasNowPlaying = computed(() => !!_info.value);

export function setNowPlaying(info: NowPlayingInfo) {
  _info.value = info;
}

export function clearNowPlaying() {
  _info.value = null;
}

export function isActiveVideo(routePath: string): boolean {
  return _info.value?.routePath === routePath;
}

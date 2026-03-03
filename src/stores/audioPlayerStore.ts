import { defineStore } from 'pinia'
import { ref } from 'vue'

export const useAudioPlayerStore = defineStore('audioPlayer', () => {
  const currentTrack = ref<unknown | null>(null)
  const playlist = ref<unknown[]>([])
  const isPlaying = ref<boolean>(false)
  const volume = ref<number>(1)
  const playMode = ref<'sequential' | 'shuffle' | 'repeat-one' | 'repeat-all'>('sequential')

  return {
    currentTrack,
    playlist,
    isPlaying,
    volume,
    playMode,
  }
})

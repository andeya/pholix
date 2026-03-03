import { defineStore } from 'pinia'
import { ref } from 'vue'

export const useUserDataStore = defineStore('userData', () => {
  const bookshelf = ref<unknown[]>([])
  const history = ref<unknown[]>([])

  return {
    bookshelf,
    history,
  }
})

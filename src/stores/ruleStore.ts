import { defineStore } from 'pinia'
import { ref } from 'vue'

export const useRuleStore = defineStore('rule', () => {
  const rules = ref<unknown[]>([])
  const loading = ref<boolean>(false)

  return {
    rules,
    loading,
  }
})

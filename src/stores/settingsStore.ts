import { defineStore } from 'pinia'
import { ref, watch } from 'vue'
import { Dark } from 'quasar'

const STORE_KEY = 'pholix-settings'

function isTauri(): boolean {
  return !!(window as any).__TAURI_INTERNALS__
}

export const useSettingsStore = defineStore('settings', () => {
  const theme = ref<'light' | 'dark' | 'system'>('system')
  const novelFontSize = ref<number>(18)
  const novelLineHeight = ref<number>(1.8)
  const readerTheme = ref<'light' | 'dark' | 'eye-care' | 'paper'>('light')
  const readerFontFamily = ref<string>('system')
  const readerParagraphSpacing = ref<number>(1)
  const readerMargin = ref<number>(24)
  const httpTimeout = ref<number>(10)
  const httpConcurrency = ref<number>(10)
  const webviewConcurrency = ref<number>(3)
  const defaultChannel = ref<'http' | 'webview' | 'hybrid'>('hybrid')
  const pageSize = ref<number>(20)

  const webdavUrl = ref('')
  const webdavUser = ref('')
  const webdavPass = ref('')
  const webdavDir = ref('/Pholix/backups/')

  const onboardingCompleted = ref(false)
  const hintsShown = ref<Record<string, boolean>>({})

  let storeInstance: any = null
  let initialized = false

  function applyTheme() {
    Dark.set(theme.value === 'dark' ? true : theme.value === 'system' ? 'auto' : false)
  }

  function setTheme(newTheme: 'light' | 'dark' | 'system') {
    theme.value = newTheme
    applyTheme()
  }

  function toggleTheme() {
    const next = theme.value === 'light' ? 'dark' : theme.value === 'dark' ? 'light' : 'light'
    setTheme(next)
  }

  async function getStore() {
    if (storeInstance) return storeInstance
    if (!isTauri()) return null
    try {
      const { load } = await import('@tauri-apps/plugin-store')
      storeInstance = await load(STORE_KEY)
      return storeInstance
    } catch {
      return null
    }
  }

  async function init() {
    if (initialized) return
    initialized = true

    const store = await getStore()
    if (!store) {
      applyTheme()
      return
    }

    try {
      const saved = (await store.get('settings')) as Record<string, any> | null
      if (saved) {
        if (saved.theme) theme.value = saved.theme
        if (saved.novelFontSize != null) novelFontSize.value = saved.novelFontSize
        if (saved.novelLineHeight != null) novelLineHeight.value = saved.novelLineHeight
        if (saved.readerTheme) readerTheme.value = saved.readerTheme
        if (saved.readerFontFamily) readerFontFamily.value = saved.readerFontFamily
        if (saved.readerParagraphSpacing != null) readerParagraphSpacing.value = saved.readerParagraphSpacing
        if (saved.readerMargin != null) readerMargin.value = saved.readerMargin
        if (saved.httpTimeout != null) httpTimeout.value = saved.httpTimeout
        if (saved.httpConcurrency != null) httpConcurrency.value = saved.httpConcurrency
        if (saved.webviewConcurrency != null) webviewConcurrency.value = saved.webviewConcurrency
        if (saved.defaultChannel) defaultChannel.value = saved.defaultChannel
        if (saved.pageSize != null) pageSize.value = saved.pageSize
        if (saved.webdavUrl != null) webdavUrl.value = saved.webdavUrl
        if (saved.webdavUser != null) webdavUser.value = saved.webdavUser
        if (saved.webdavPass != null) webdavPass.value = saved.webdavPass
        if (saved.webdavDir != null) webdavDir.value = saved.webdavDir
        if (saved.onboardingCompleted != null) onboardingCompleted.value = saved.onboardingCompleted
        if (saved.hintsShown != null) hintsShown.value = saved.hintsShown
      }
    } catch {
      // use defaults
    }

    applyTheme()

    watch(
      [theme, novelFontSize, novelLineHeight, readerTheme, readerFontFamily, readerParagraphSpacing, readerMargin, httpTimeout, httpConcurrency, webviewConcurrency, defaultChannel, pageSize, webdavUrl, webdavUser, webdavPass, webdavDir, onboardingCompleted, hintsShown],
      () => { persistSettings() },
      { deep: true }
    )
  }

  async function persistSettings() {
    const store = await getStore()
    if (!store) return
    try {
      await store.set('settings', {
        theme: theme.value,
        novelFontSize: novelFontSize.value,
        novelLineHeight: novelLineHeight.value,
        readerTheme: readerTheme.value,
        readerFontFamily: readerFontFamily.value,
        readerParagraphSpacing: readerParagraphSpacing.value,
        readerMargin: readerMargin.value,
        httpTimeout: httpTimeout.value,
        httpConcurrency: httpConcurrency.value,
        webviewConcurrency: webviewConcurrency.value,
        defaultChannel: defaultChannel.value,
        pageSize: pageSize.value,
        webdavUrl: webdavUrl.value,
        webdavUser: webdavUser.value,
        webdavPass: webdavPass.value,
        webdavDir: webdavDir.value,
        onboardingCompleted: onboardingCompleted.value,
        hintsShown: hintsShown.value,
      })
      await store.save()
    } catch {
      // ignore save errors
    }
  }

  applyTheme()

  return {
    theme,
    novelFontSize,
    novelLineHeight,
    readerTheme,
    readerFontFamily,
    readerParagraphSpacing,
    readerMargin,
    httpTimeout,
    httpConcurrency,
    webviewConcurrency,
    defaultChannel,
    pageSize,
    webdavUrl,
    webdavUser,
    webdavPass,
    webdavDir,
    onboardingCompleted,
    hintsShown,
    init,
    applyTheme,
    setTheme,
    toggleTheme,
  }
})

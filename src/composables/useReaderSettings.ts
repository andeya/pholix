import { computed } from 'vue'
import { Dark } from 'quasar'
import { useSettingsStore } from '@/stores/settingsStore'

export type ReaderTheme = 'light' | 'dark' | 'eye-care' | 'paper'

const FONT_FAMILY_MAP: Record<string, string> = {
  system: '-apple-system, BlinkMacSystemFont, "Segoe UI", Roboto, sans-serif',
  songti: '"Songti SC", "SimSun", serif',
  kaiti: '"Kaiti SC", "KaiTi", serif',
  heiti: '"Heiti SC", "SimHei", sans-serif',
  fangsong: '"STFangsong", "FangSong", serif',
}

const THEME_VARS: Record<ReaderTheme, Record<string, string>> = {
  light: {
    '--reader-bg': '#ffffff',
    '--reader-text': '#333333',
    '--reader-text-secondary': '#666666',
    '--reader-border': '#eeeeee',
  },
  dark: {
    '--reader-bg': '#1a1a1a',
    '--reader-text': '#e0e0e0',
    '--reader-text-secondary': '#999999',
    '--reader-border': '#333333',
  },
  'eye-care': {
    '--reader-bg': '#c7edcc',
    '--reader-text': '#333333',
    '--reader-text-secondary': '#555555',
    '--reader-border': '#a8d5ae',
  },
  paper: {
    '--reader-bg': '#f5e6c8',
    '--reader-text': '#5b4636',
    '--reader-text-secondary': '#7a6852',
    '--reader-border': '#e0d0b8',
  },
}

export function useReaderSettings() {
  const settings = useSettingsStore()

  const effectiveTheme = computed<ReaderTheme>(() => {
    if (settings.readerTheme !== 'light' || hasManuallySelected()) {
      return settings.readerTheme
    }
    return Dark.isActive ? 'dark' : 'light'
  })

  function hasManuallySelected(): boolean {
    return localStorage.getItem('pholix-reader-theme-manual') === 'true'
  }

  function setTheme(theme: ReaderTheme) {
    settings.readerTheme = theme
    localStorage.setItem('pholix-reader-theme-manual', 'true')
  }

  const themeVars = computed(() => THEME_VARS[effectiveTheme.value])

  const cssVars = computed(() => ({
    ...themeVars.value,
    '--reader-font-size': `${settings.novelFontSize}px`,
    '--reader-font-family': FONT_FAMILY_MAP[settings.readerFontFamily] || FONT_FAMILY_MAP.system,
    '--reader-line-height': String(settings.novelLineHeight),
    '--reader-paragraph-spacing': `${settings.readerParagraphSpacing}em`,
    '--reader-margin': `${settings.readerMargin}px`,
  }))

  const contentStyle = computed(() => ({
    backgroundColor: themeVars.value['--reader-bg'],
    color: themeVars.value['--reader-text'],
    fontSize: `${settings.novelFontSize}px`,
    fontFamily: FONT_FAMILY_MAP[settings.readerFontFamily] || FONT_FAMILY_MAP.system,
    lineHeight: String(settings.novelLineHeight),
    padding: `16px ${settings.readerMargin}px`,
  }))

  return {
    effectiveTheme,
    setTheme,
    cssVars,
    contentStyle,
    fontSize: computed({
      get: () => settings.novelFontSize,
      set: (v: number) => { settings.novelFontSize = v },
    }),
    fontFamily: computed({
      get: () => settings.readerFontFamily,
      set: (v: string) => { settings.readerFontFamily = v },
    }),
    lineHeight: computed({
      get: () => settings.novelLineHeight,
      set: (v: number) => { settings.novelLineHeight = v },
    }),
    paragraphSpacing: computed({
      get: () => settings.readerParagraphSpacing,
      set: (v: number) => { settings.readerParagraphSpacing = v },
    }),
    margin: computed({
      get: () => settings.readerMargin,
      set: (v: number) => { settings.readerMargin = v },
    }),
    FONT_FAMILY_MAP,
  }
}

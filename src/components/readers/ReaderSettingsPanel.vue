<template>
  <q-dialog :model-value="modelValue" position="bottom" @update:model-value="$emit('update:modelValue', $event)">
    <q-card class="reader-settings-panel">
      <q-card-section class="q-pb-none">
        <div class="text-subtitle2 text-weight-medium">阅读设置</div>
      </q-card-section>

      <!-- Theme selection -->
      <q-card-section class="q-py-sm">
        <div class="text-caption text-grey-7 q-mb-xs">主题</div>
        <div class="row q-gutter-md items-center">
          <div
            v-for="t in themes"
            :key="t.value"
            class="theme-dot-wrapper column items-center cursor-pointer"
            @click="readerSettings.setTheme(t.value)"
          >
            <div
              class="theme-dot"
              :style="{ background: t.bg, border: `2px solid ${t.border}` }"
              :class="{ 'theme-dot--active': readerSettings.effectiveTheme.value === t.value }"
            />
            <span class="text-caption q-mt-xs">{{ t.label }}</span>
          </div>
        </div>
      </q-card-section>

      <!-- Font size -->
      <q-card-section class="q-py-sm">
        <div class="row items-center justify-between">
          <span class="text-caption text-grey-7">字号</span>
          <span class="text-caption">{{ readerSettings.fontSize.value }}px</span>
        </div>
        <q-slider
          :model-value="readerSettings.fontSize.value"
          :min="12"
          :max="32"
          :step="1"
          label
          @update:model-value="(v: number | null) => { if (v != null) readerSettings.fontSize.value = v }"
        />
      </q-card-section>

      <!-- Font family -->
      <q-card-section class="q-py-sm">
        <div class="text-caption text-grey-7 q-mb-xs">字体</div>
        <q-btn-toggle
          :model-value="readerSettings.fontFamily.value"
          spread
          no-caps
          dense
          toggle-color="primary"
          :options="fontOptions"
          @update:model-value="(v: string) => { readerSettings.fontFamily.value = v }"
        />
      </q-card-section>

      <!-- Line height -->
      <q-card-section class="q-py-sm">
        <div class="row items-center justify-between">
          <span class="text-caption text-grey-7">行高</span>
          <span class="text-caption">{{ readerSettings.lineHeight.value.toFixed(1) }}</span>
        </div>
        <q-slider
          :model-value="readerSettings.lineHeight.value"
          :min="1.4"
          :max="2.4"
          :step="0.1"
          label
          @update:model-value="(v: number | null) => { if (v != null) readerSettings.lineHeight.value = v }"
        />
      </q-card-section>

      <!-- Paragraph spacing -->
      <q-card-section class="q-py-sm">
        <div class="row items-center justify-between">
          <span class="text-caption text-grey-7">段间距</span>
          <span class="text-caption">{{ readerSettings.paragraphSpacing.value.toFixed(1) }}em</span>
        </div>
        <q-slider
          :model-value="readerSettings.paragraphSpacing.value"
          :min="0.5"
          :max="2"
          :step="0.1"
          label
          @update:model-value="(v: number | null) => { if (v != null) readerSettings.paragraphSpacing.value = v }"
        />
      </q-card-section>

      <!-- Page margin -->
      <q-card-section class="q-py-sm q-pb-md">
        <div class="row items-center justify-between">
          <span class="text-caption text-grey-7">页边距</span>
          <span class="text-caption">{{ readerSettings.margin.value }}px</span>
        </div>
        <q-slider
          :model-value="readerSettings.margin.value"
          :min="16"
          :max="48"
          :step="2"
          label
          @update:model-value="(v: number | null) => { if (v != null) readerSettings.margin.value = v }"
        />
      </q-card-section>
    </q-card>
  </q-dialog>
</template>

<script setup lang="ts">
import { useReaderSettings } from '@/composables/useReaderSettings'
import type { ReaderTheme } from '@/composables/useReaderSettings'

defineProps<{ modelValue: boolean }>()
defineEmits<{ 'update:modelValue': [value: boolean] }>()

const readerSettings = useReaderSettings()

const themes: { value: ReaderTheme; label: string; bg: string; border: string }[] = [
  { value: 'light', label: '浅色', bg: '#ffffff', border: '#ddd' },
  { value: 'dark', label: '深色', bg: '#1a1a1a', border: '#555' },
  { value: 'eye-care', label: '护眼', bg: '#c7edcc', border: '#8bc' },
  { value: 'paper', label: '纸质', bg: '#f5e6c8', border: '#d4b' },
]

const fontOptions = [
  { label: '默认', value: 'system' },
  { label: '宋体', value: 'songti' },
  { label: '楷体', value: 'kaiti' },
  { label: '黑体', value: 'heiti' },
  { label: '仿宋', value: 'fangsong' },
]
</script>

<style scoped>
.reader-settings-panel {
  width: 100%;
  max-width: 480px;
  border-radius: 16px 16px 0 0;
}

.theme-dot {
  width: 32px;
  height: 32px;
  border-radius: 50%;
  transition: transform 0.15s;
}

.theme-dot--active {
  transform: scale(1.2);
  box-shadow: 0 0 0 3px var(--q-primary);
}
</style>

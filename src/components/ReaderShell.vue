<template>
  <div class="reader-shell" :class="{ 'reader-shell--immersive': isImmersive }">
    <!-- Top toolbar -->
    <transition name="reader-bar">
      <div v-show="barsVisible" class="reader-top-bar">
        <slot name="toolbar">
          <q-btn flat round dense icon="arrow_back" @click="$router.back()" />
          <div class="reader-bar-title line-clamp-1">{{ title }}</div>
          <q-space />
          <slot name="toolbar-actions" />
        </slot>
      </div>
    </transition>

    <!-- Content area -->
    <div class="reader-content" @click="onContentClick">
      <slot />
    </div>

    <!-- Bottom action bar -->
    <transition name="reader-bar">
      <div v-show="barsVisible" class="reader-bottom-bar">
        <slot name="bottom-bar">
          <div class="bottom-bar-default">
            <div v-if="chapterName" class="chapter-label pholix-text-secondary line-clamp-1">
              {{ chapterName }}
            </div>
            <div class="bottom-actions">
              <q-btn flat dense icon="skip_previous" :disable="!hasPrev" @click="$emit('prev')" />
              <q-btn flat dense icon="skip_next" :disable="!hasNext" @click="$emit('next')" />
              <q-btn flat dense icon="settings" @click="$emit('open-settings')" />
            </div>
          </div>
        </slot>
      </div>
    </transition>
  </div>
</template>

<script setup lang="ts">
import { ref, onMounted, onBeforeUnmount } from 'vue';

const props = withDefaults(defineProps<{
  title?: string;
  chapterName?: string;
  hasPrev?: boolean;
  hasNext?: boolean;
  immersiveDefault?: boolean;
}>(), {
  title: '',
  chapterName: '',
  hasPrev: false,
  hasNext: false,
  immersiveDefault: true,
});

defineEmits<{
  prev: [];
  next: [];
  'open-settings': [];
}>();

const barsVisible = ref(!props.immersiveDefault);
const isImmersive = ref(props.immersiveDefault);

function toggleBars() {
  barsVisible.value = !barsVisible.value;
  isImmersive.value = !barsVisible.value;
}

function onContentClick(e: MouseEvent) {
  const target = e.target as HTMLElement;
  if (target.closest('a, button, input, [role="button"]')) return;

  const rect = (e.currentTarget as HTMLElement).getBoundingClientRect();
  const y = e.clientY - rect.top;
  const h = rect.height;
  if (y > h * 0.25 && y < h * 0.75) {
    toggleBars();
  }
}

function showBars() {
  barsVisible.value = true;
  isImmersive.value = false;
}

function hideBars() {
  barsVisible.value = false;
  isImmersive.value = true;
}

defineExpose({ toggleBars, showBars, hideBars, barsVisible });
</script>

<style scoped>
.reader-shell {
  position: relative;
  display: flex;
  flex-direction: column;
  height: 100vh;
  overflow: hidden;
  background: var(--pholix-bg-primary);
}

.reader-top-bar {
  position: absolute;
  top: 0;
  left: 0;
  right: 0;
  z-index: 10;
  display: flex;
  align-items: center;
  gap: var(--pholix-space-sm);
  padding: var(--pholix-space-sm) var(--pholix-space-base);
  background: var(--pholix-bg-surface);
  border-bottom: 1px solid var(--pholix-divider);
  min-height: 48px;
  backdrop-filter: blur(12px);
}

.reader-bar-title {
  font-size: var(--pholix-text-md);
  font-weight: 500;
  color: var(--pholix-text-primary);
  flex: 1;
  min-width: 0;
}

.reader-content {
  flex: 1;
  overflow-y: auto;
  min-height: 0;
}

.reader-bottom-bar {
  position: absolute;
  bottom: 0;
  left: 0;
  right: 0;
  z-index: 10;
  background: var(--pholix-bg-surface);
  border-top: 1px solid var(--pholix-divider);
  padding: var(--pholix-space-sm) var(--pholix-space-base);
  backdrop-filter: blur(12px);
}

.bottom-bar-default {
  display: flex;
  align-items: center;
  gap: var(--pholix-space-sm);
}

.chapter-label {
  flex: 1;
  min-width: 0;
  font-size: var(--pholix-text-sm);
}

.bottom-actions {
  display: flex;
  align-items: center;
  gap: var(--pholix-space-xs);
}

/* Transition */
.reader-bar-enter-active,
.reader-bar-leave-active {
  transition: transform 0.3s ease, opacity 0.3s ease;
}

.reader-top-bar.reader-bar-enter-from,
.reader-top-bar.reader-bar-leave-to {
  transform: translateY(-100%);
  opacity: 0;
}

.reader-bottom-bar.reader-bar-enter-from,
.reader-bottom-bar.reader-bar-leave-to {
  transform: translateY(100%);
  opacity: 0;
}
</style>

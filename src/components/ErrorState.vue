<template>
  <div class="error-state">
    <q-icon name="error_outline" size="64px" color="negative" class="error-icon" />
    <div class="error-title">{{ title }}</div>
    <div v-if="message" class="error-message">{{ message }}</div>
    <div class="error-actions">
      <q-btn v-if="retryable" color="primary" outline label="重试" icon="refresh" @click="$emit('retry')" />
      <slot name="actions" />
    </div>
  </div>
</template>

<script setup lang="ts">
withDefaults(defineProps<{
  title?: string;
  message?: string;
  retryable?: boolean;
}>(), {
  title: '加载失败',
  retryable: true,
});

defineEmits<{
  retry: [];
}>();
</script>

<style scoped>
.error-state {
  display: flex;
  flex-direction: column;
  align-items: center;
  justify-content: center;
  padding: var(--pholix-space-2xl) var(--pholix-space-lg);
  text-align: center;
}

.error-icon {
  margin-bottom: var(--pholix-space-base);
}

.error-title {
  font-size: var(--pholix-text-lg);
  font-weight: 600;
  color: var(--q-negative);
  margin-bottom: var(--pholix-space-xs);
}

.error-message {
  font-size: var(--pholix-text-base);
  color: var(--pholix-text-secondary);
  max-width: 480px;
  word-break: break-word;
  margin-bottom: var(--pholix-space-base);
  line-height: 1.5;
}

.error-actions {
  display: flex;
  align-items: center;
  gap: var(--pholix-space-sm);
}
</style>

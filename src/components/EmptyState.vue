<template>
  <div class="empty-state">
    <q-icon :name="icon" size="64px" class="empty-icon" />
    <div class="empty-title">{{ title }}</div>
    <div v-if="subtitle" class="empty-subtitle">{{ subtitle }}</div>
    <slot />
  </div>
</template>

<script setup lang="ts">
withDefaults(defineProps<{
  icon?: string;
  title?: string;
  subtitle?: string;
}>(), {
  icon: 'inbox',
  title: '暂无数据',
});
</script>

<style scoped>
.empty-state {
  display: flex;
  flex-direction: column;
  align-items: center;
  justify-content: center;
  padding: var(--pholix-space-2xl) var(--pholix-space-lg);
  text-align: center;
}

.empty-icon {
  color: var(--pholix-text-disabled);
  margin-bottom: var(--pholix-space-base);
}

.empty-title {
  font-size: var(--pholix-text-lg);
  font-weight: 600;
  color: var(--pholix-text-primary);
  margin-bottom: var(--pholix-space-xs);
}

.empty-subtitle {
  font-size: var(--pholix-text-base);
  color: var(--pholix-text-secondary);
  max-width: 320px;
  line-height: 1.5;
}
</style>

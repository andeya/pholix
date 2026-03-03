<template>
  <div class="column items-center justify-center q-pa-xl text-grey-6">
    <q-icon :name="icon" size="64px" class="q-mb-md" />
    <div class="text-h6 q-mb-sm">{{ title }}</div>
    <div v-if="subtitle" class="text-body2 text-grey-5">{{ subtitle }}</div>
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

<template>
  <div class="column items-center justify-center q-pa-xl text-grey-6">
    <q-icon name="error_outline" size="64px" color="negative" class="q-mb-md" />
    <div class="text-h6 q-mb-sm text-negative">{{ title }}</div>
    <div v-if="message" class="text-body2 text-grey-5 q-mb-md" style="max-width: 480px; text-align: center; word-break: break-word;">{{ message }}</div>
    <div class="row items-center q-gutter-sm">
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

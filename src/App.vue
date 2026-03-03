<template>
  <router-view />
</template>

<script setup lang="ts">
import { useWindowState } from '@/composables/useWindowState';
import { useSettingsStore } from '@/stores/settingsStore';

useWindowState();

const settingsStore = useSettingsStore();
settingsStore.init();
</script>

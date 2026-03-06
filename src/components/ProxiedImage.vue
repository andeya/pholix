<template>
  <q-img
    :src="currentSrc"
    v-bind="$attrs"
    @error="onLoadError"
  >
    <template v-for="(_, name) in $slots" #[name]="slotData">
      <slot :name="name" v-bind="slotData ?? {}" />
    </template>
  </q-img>
</template>

<script setup lang="ts">
import { ref, computed, watch } from 'vue';
import { useImageProxy } from '@/composables/useImageProxy';

defineOptions({ inheritAttrs: false });

const props = defineProps<{
  src?: string;
  sourceId: string;
}>();

const { proxyImage } = useImageProxy();

const useProxy = ref(false);

const currentSrc = computed(() => {
  if (!props.src) return undefined;
  if (useProxy.value) return proxyImage(props.src, props.sourceId);
  return props.src;
});

watch(() => props.src, () => {
  useProxy.value = false;
});

function onLoadError() {
  if (!useProxy.value && props.src) {
    useProxy.value = true;
  }
}
</script>

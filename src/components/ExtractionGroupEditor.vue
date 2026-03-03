<template>
  <div class="extraction-group q-mb-md">
    <div class="text-subtitle2 text-weight-medium q-mb-sm">{{ label }}</div>
    <q-input
      :model-value="effectiveModel?.list_selector"
      outlined
      dense
      label="List Selector"
      placeholder="ul.items > li"
      class="q-mb-sm"
      @update:model-value="setListSelector"
    />
    <div v-for="[fieldName, fieldRule] in fieldEntries" :key="fieldName" class="field-row q-mb-sm q-pl-md">
      <div class="row q-col-gutter-sm">
        <q-input
          :model-value="fieldName"
          outlined
          dense
          label="字段名"
          class="col-3"
          @update:model-value="(v: string | number | null) => renameField(fieldName, String(v ?? ''))"
        />
        <q-input
          :model-value="fieldRule.selector"
          outlined
          dense
          label="Selector"
          class="col"
          @update:model-value="(v: string | number | null) => updateField(fieldName, 'selector', String(v ?? ''))"
        />
        <q-btn flat dense round icon="delete" color="negative" size="sm" @click="removeField(fieldName)" />
      </div>
      <div class="row q-col-gutter-sm q-mt-xs">
        <q-input
          :model-value="fieldRule.attr"
          outlined
          dense
          label="attr"
          placeholder="href"
          class="col-4"
          @update:model-value="(v: string | number | null) => updateField(fieldName, 'attr', String(v ?? '') || undefined)"
        />
        <q-input
          :model-value="fieldRule.filter"
          outlined
          dense
          label="filter"
          class="col-4"
          @update:model-value="(v: string | number | null) => updateField(fieldName, 'filter', String(v ?? '') || undefined)"
        />
        <q-input
          :model-value="fieldRule.default"
          outlined
          dense
          label="default"
          class="col-4"
          @update:model-value="(v: string | number | null) => updateField(fieldName, 'default', String(v ?? '') || undefined)"
        />
      </div>
    </div>
    <q-btn flat dense label="添加字段" icon="add" size="sm" @click="addField" />
  </div>
</template>

<script setup lang="ts">
import { computed } from 'vue';
import type { ExtractionGroup, ExtractionRule } from '@/types/rule';

const props = defineProps<{
  modelValue: ExtractionGroup | null | undefined;
  label: string;
}>();

const emit = defineEmits<{
  (e: 'update:modelValue', v: ExtractionGroup): void;
}>();

const effectiveModel = computed(() => props.modelValue);

const fieldEntries = computed(() => {
  const m = props.modelValue;
  if (!m?.fields || typeof m.fields !== 'object') return [];
  return Object.entries(m.fields);
});

function ensureModel(): ExtractionGroup {
  const m = props.modelValue;
  if (m && typeof m === 'object') return { ...m, fields: { ...(m.fields || {}) } };
  return { fields: {} };
}

function setListSelector(val: string | number | null) {
  const next = ensureModel();
  next.list_selector = String(val ?? '') || undefined;
  emit('update:modelValue', next);
}

function updateField(key: string, prop: keyof ExtractionRule, value: string | undefined) {
  const next = ensureModel();
  const field = { ...(next.fields[key] || { selector: '' }) };
  (field as Record<string, unknown>)[prop] = value || undefined;
  next.fields = { ...next.fields, [key]: field };
  emit('update:modelValue', next);
}

function renameField(oldKey: string, newKey: string) {
  if (!newKey || newKey === oldKey) return;
  const next = ensureModel();
  const field = next.fields[oldKey];
  if (!field) return;
  const { [oldKey]: _, ...rest } = next.fields;
  next.fields = { ...rest, [newKey]: field };
  emit('update:modelValue', next);
}

function removeField(key: string) {
  const next = ensureModel();
  const { [key]: _, ...rest } = next.fields;
  next.fields = rest;
  emit('update:modelValue', next);
}

function addField() {
  const next = ensureModel();
  const base = 'field';
  let i = 0;
  while (`${base}${i}` in next.fields) i++;
  next.fields = { ...next.fields, [`${base}${i}`]: { selector: '' } };
  emit('update:modelValue', next);
}
</script>

<style scoped>
.field-row {
  border-left: 3px solid #e0e0e0;
}
</style>

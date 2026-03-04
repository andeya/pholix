<template>
  <q-page class="rule-list-page">
    <q-pull-to-refresh :disable="loading" @refresh="onRefresh">
    <q-toolbar class="q-pa-md">
      <q-toolbar-title>规则管理</q-toolbar-title>
      <q-space />
      <q-btn
        flat
        dense
        label="新建"
        icon="add"
        @click="router.push({ name: 'rule-ide' })"
      />
      <q-btn
        flat
        dense
        label="导入"
        icon="upload_file"
        @click="handleImportFromFile"
      />
      <q-btn
        flat
        dense
        label="从URL导入"
        icon="link"
        @click="showUrlImportDialog = true"
      />
      <q-btn
        flat
        dense
        label="导出选中"
        icon="download"
        :disable="selectedIdsList.length === 0"
        @click="handleExportSelected"
      />
      <q-btn
        v-if="selectionMode"
        flat
        dense
        :label="isAllSelected ? '取消全选' : '全选'"
        :icon="isAllSelected ? 'deselect' : 'select_all'"
        @click="toggleSelectAll"
      />
      <q-btn
        v-if="selectionMode"
        flat
        dense
        color="negative"
        label="删除选中"
        icon="delete"
        :disable="selectedIdsList.length === 0"
        @click="confirmDeleteSelected"
      />
      <q-btn
        :flat="!selectionMode"
        :unelevated="selectionMode"
        dense
        :label="selectionMode ? '取消' : '选择'"
        :icon="selectionMode ? 'close' : 'checklist'"
        @click="toggleSelectionMode"
      />
    </q-toolbar>

    <!-- Format filter chips -->
    <div v-if="rules.length > 0 || formatFilter !== ''" class="format-filter q-px-md q-pt-sm">
      <div class="format-track">
        <q-chip
          v-for="opt in formatFilterOptions"
          :key="opt.value"
          :outline="formatFilter !== opt.value"
          :color="formatFilter === opt.value ? 'primary' : 'grey-5'"
          :text-color="formatFilter === opt.value ? 'white' : 'dark'"
          clickable dense
          @click="formatFilter = opt.value"
        >
          {{ opt.label }}
          <span v-if="opt.count > 0" class="chip-count">{{ opt.count }}</span>
        </q-chip>
      </div>
    </div>

    <EmptyState
      v-if="!loading && filteredRules.length === 0 && formatFilter !== ''"
      icon="filter_list_off"
      title="无匹配规则"
      subtitle="该分类下暂无规则"
    />
    <EmptyState
      v-else-if="!loading && rules.length === 0"
      icon="rule"
      title="暂无规则"
      subtitle="点击「导入」从文件或URL导入规则"
    />

    <q-table
      v-else
      flat
      bordered
      :rows="filteredRules"
      :columns="columns"
      row-key="id"
      :loading="loading"
      :selection="selectionMode ? 'multiple' : 'none'"
      v-model:selected="selectedRows"
      v-model:pagination="pagination"
      :rows-per-page-options="[10, 20, 50, 100]"
      class="rule-table q-mx-md"
      @row-click="onRowClick"
    >
      <template #body-cell-name="props">
        <q-td :props="props">
          <div class="text-weight-medium">{{ props.row.name }}</div>
          <div class="text-caption text-grey-7 ellipsis" style="max-width: 300px">{{ props.row.base_url }}</div>
        </q-td>
      </template>
      <template #body-cell-content_type="props">
        <q-td :props="props">
          <q-badge :color="contentTypeColor(props.row.content_type)" :label="props.row.content_type" />
        </q-td>
      </template>
      <template #body-cell-origin_format="props">
        <q-td :props="props">
          <q-badge v-if="props.row.origin_format" color="grey-6" :label="props.row.origin_format" />
          <span v-else class="text-grey-5">-</span>
        </q-td>
      </template>
      <template #body-cell-enabled="props">
        <q-td :props="props">
          <q-icon :name="props.row.enabled ? 'check_circle' : 'cancel'" :color="props.row.enabled ? 'positive' : 'grey-5'" size="20px" />
        </q-td>
      </template>
      <template #body-cell-actions="props">
        <q-td :props="props" auto-width>
          <q-btn flat dense round icon="chevron_right" color="grey-5" @click.stop="router.push({ name: 'rule-ide', params: { id: props.row.id } })" />
        </q-td>
      </template>
    </q-table>

    <!-- Delete confirmation -->
    <q-dialog v-model="showDeleteDialog" persistent>
      <q-card style="min-width: 320px">
        <q-card-section>
          <div class="text-h6">确认删除</div>
          <div class="q-mt-sm text-body2">
            确定要删除选中的 {{ selectedIdsList.length }} 条规则吗？此操作不可恢复。
          </div>
        </q-card-section>
        <q-card-actions align="right">
          <q-btn flat label="取消" color="grey" v-close-popup />
          <q-btn flat label="删除" color="negative" @click="executeDelete" v-close-popup />
        </q-card-actions>
      </q-card>
    </q-dialog>

    <!-- URL import dialog -->
    <q-dialog v-model="showUrlImportDialog" persistent>
      <q-card style="min-width: 400px">
        <q-card-section>
          <div class="text-h6">从URL导入</div>
          <q-input
            v-model="importUrl"
            outlined
            dense
            label="规则URL"
            placeholder="https://example.com/rules.json"
            class="q-mt-md"
            :loading="urlImportLoading"
            @keyup.enter="doImportFromUrl"
          />
          <q-banner v-if="isLanzouUrl" dense rounded class="bg-blue-1 text-blue-9 q-mt-sm">
            <template #avatar><q-icon name="cloud_download" color="blue" /></template>
            检测到蓝奏云链接，将自动解析并下载其中的 JSON 规则文件
          </q-banner>
          <q-input
            v-if="isLanzouUrl"
            v-model="importPassword"
            outlined
            dense
            label="访问密码（如无密码留空）"
            class="q-mt-sm"
          />
          <q-select
            v-model="importFormatHint"
            :options="importFormatOptions"
            emit-value
            map-options
            outlined
            dense
            label="规则格式"
            class="q-mt-sm"
          />
          <div class="text-caption text-grey-6 q-mt-xs">
            选择「自动检测」可自动识别格式；如已知格式可手动指定以提高准确性
          </div>
        </q-card-section>
        <q-card-actions align="right">
          <q-btn flat label="取消" color="grey" v-close-popup />
          <q-btn
            unelevated
            label="导入"
            color="primary"
            :loading="urlImportLoading"
            @click="doImportFromUrl"
          />
        </q-card-actions>
      </q-card>
    </q-dialog>

    <!-- Import result dialog -->
    <q-dialog v-model="showImportResultDialog" persistent>
      <q-card style="min-width: 360px">
        <q-card-section>
          <div class="text-h6">导入结果</div>
          <div class="q-mt-md text-body2">
            <div>成功: {{ importResult?.success_count ?? 0 }}</div>
            <div>跳过: {{ importResult?.skipped_count ?? 0 }}</div>
            <div v-if="(importResult?.warnings?.length ?? 0) > 0" class="q-mt-sm">
              <div class="text-weight-medium">警告:</div>
              <ul class="q-mt-xs q-pl-md">
                <li v-for="(w, i) in importResult?.warnings" :key="i">{{ w }}</li>
              </ul>
            </div>
          </div>
        </q-card-section>
        <q-card-actions align="right">
          <q-btn flat label="确定" color="primary" v-close-popup />
        </q-card-actions>
      </q-card>
    </q-dialog>
    </q-pull-to-refresh>
  </q-page>
</template>

<script setup lang="ts">
defineOptions({ name: 'RuleListView' });

import { ref, computed, onMounted } from 'vue';
import { useRouter } from 'vue-router';
import { open, save } from '@tauri-apps/plugin-dialog';
import { registerPageRefresh } from '@/composables/usePageRefresh';
import {
  listRules,
  deleteRules,
  importRulesFromFile,
  importRulesFromUrl,
  exportRulesToFile,
  type ImportResultPayload,
} from '@/services/api';
import type { RuleSummary } from '@/types/rule';
import type { QTableColumn } from 'quasar';
import EmptyState from '@/components/EmptyState.vue';
import { Notify } from 'quasar';

const router = useRouter();

registerPageRefresh(() => loadRules());

const rules = ref<RuleSummary[]>([]);
const loading = ref(true);
const selectionMode = ref(false);
const selectedRows = ref<RuleSummary[]>([]);
const showDeleteDialog = ref(false);
const showUrlImportDialog = ref(false);
const importUrl = ref('');
const importPassword = ref('');
const importFormatHint = ref('auto');

const isLanzouUrl = computed(() => {
  const u = importUrl.value.trim().toLowerCase();
  return /^https?:\/\/(?:www\.)?lanzou[a-z]*\.com\//.test(u);
});

const importFormatOptions = [
  { value: 'auto', label: '自动检测' },
  { value: 'tvbox', label: 'TVBox' },
  { value: 'legado', label: 'Legado (阅读)' },
  { value: 'native', label: 'Pholix 原生' },
];
const urlImportLoading = ref(false);
const showImportResultDialog = ref(false);
const importResult = ref<ImportResultPayload | null>(null);

const pagination = ref({ page: 1, rowsPerPage: 20 });
const formatFilter = ref<string>('');

const columns: QTableColumn[] = [
  { name: 'name', label: '名称', field: 'name', align: 'left', sortable: true },
  { name: 'content_type', label: '类型', field: 'content_type', align: 'center', sortable: true },
  { name: 'origin_format', label: '格式', field: 'origin_format', align: 'center' },
  { name: 'enabled', label: '启用', field: 'enabled', align: 'center', sortable: true },
  { name: 'actions', label: '', field: 'id', align: 'right' },
];

const selectedIdsList = computed(() => selectedRows.value.map(r => r.id));
const selectedIds = computed(() => new Set(selectedIdsList.value));

const currentPageRows = computed(() => {
  const { page: p, rowsPerPage } = pagination.value;
  if (rowsPerPage <= 0) return filteredRules.value;
  const start = (p - 1) * rowsPerPage;
  return filteredRules.value.slice(start, start + rowsPerPage);
});

const isAllSelected = computed(() => {
  const rows = currentPageRows.value;
  if (rows.length === 0) return false;
  return rows.every(r => selectedIds.value.has(r.id));
});

const filteredRules = computed(() => {
  if (!formatFilter.value) return rules.value;
  return rules.value.filter(r => (r.origin_format || 'native') === formatFilter.value);
});

const formatFilterOptions = computed(() => {
  const counts: Record<string, number> = {};
  for (const r of rules.value) {
    const fmt = r.origin_format || 'native';
    counts[fmt] = (counts[fmt] || 0) + 1;
  }
  const opts = [{ value: '', label: '全部', count: rules.value.length }];
  const known = ['native', 'tvbox', 'legado'];
  const labelMap: Record<string, string> = { native: 'Pholix', tvbox: 'TVBox', legado: 'Legado' };
  for (const k of known) {
    if (counts[k]) opts.push({ value: k, label: labelMap[k], count: counts[k] });
  }
  for (const [k, c] of Object.entries(counts)) {
    if (!known.includes(k)) opts.push({ value: k, label: k, count: c });
  }
  return opts;
});

async function loadRules() {
  loading.value = true;
  try {
    rules.value = await listRules();
  } catch (e) {
    Notify.create({
      type: 'negative',
      message: e instanceof Error ? e.message : '加载规则失败',
    });
  } finally {
    loading.value = false;
  }
}

function contentTypeColor(ct: string): string {
  const map: Record<string, string> = {
    Novel: 'teal',
    Video: 'red',
    Comic: 'purple',
    Article: 'blue',
    Music: 'orange',
  };
  return map[ct] ?? 'grey';
}

function onRowClick(_evt: Event, row: RuleSummary) {
  if (selectionMode.value) {
    const idx = selectedRows.value.findIndex(r => r.id === row.id);
    if (idx >= 0) selectedRows.value.splice(idx, 1);
    else selectedRows.value.push(row);
  } else {
    router.push({ name: 'rule-ide', params: { id: row.id } });
  }
}

function toggleSelectAll() {
  const pageRows = currentPageRows.value;
  if (isAllSelected.value) {
    const pageIds = new Set(pageRows.map(r => r.id));
    selectedRows.value = selectedRows.value.filter(r => !pageIds.has(r.id));
  } else {
    const alreadySelected = new Set(selectedRows.value.map(r => r.id));
    const toAdd = pageRows.filter(r => !alreadySelected.has(r.id));
    selectedRows.value = [...selectedRows.value, ...toAdd];
  }
}

function toggleSelectionMode() {
  selectionMode.value = !selectionMode.value;
  if (!selectionMode.value) {
    selectedRows.value = [];
  }
}

async function handleImportFromFile() {
  try {
    const selected = await open({
      multiple: false,
      filters: [{ name: 'JSON', extensions: ['json'] }],
    });
    if (selected === null || Array.isArray(selected)) return;
    const result = await importRulesFromFile(selected);
    importResult.value = result;
    showImportResultDialog.value = true;
    await loadRules();
  } catch (e) {
    Notify.create({
      type: 'negative',
      message: e instanceof Error ? e.message : '导入失败',
    });
  }
}

async function doImportFromUrl() {
  const url = importUrl.value.trim();
  if (!url) return;
  urlImportLoading.value = true;
  try {
    const hint = importFormatHint.value === 'auto' ? undefined : importFormatHint.value;
    const pwd = importPassword.value.trim() || undefined;
    const result = await importRulesFromUrl(url, hint, pwd);
    importResult.value = result;
    showImportResultDialog.value = true;
    showUrlImportDialog.value = false;
    importUrl.value = '';
    importPassword.value = '';
    importFormatHint.value = 'auto';
    await loadRules();
  } catch (e) {
    Notify.create({
      type: 'negative',
      message: e instanceof Error ? e.message : '从URL导入失败',
    });
  } finally {
    urlImportLoading.value = false;
  }
}

async function handleExportSelected() {
  const ids = selectedIdsList.value;
  if (ids.length === 0) return;
  try {
    const path = await save({
      filters: [{ name: 'JSON', extensions: ['json'] }],
      defaultPath: 'rules-export.json',
    });
    if (path === null) return;
    await exportRulesToFile(ids, path);
    Notify.create({ type: 'positive', message: '导出成功' });
  } catch (e) {
    Notify.create({
      type: 'negative',
      message: e instanceof Error ? e.message : '导出失败',
    });
  }
}

function confirmDeleteSelected() {
  if (selectedIdsList.value.length === 0) return;
  showDeleteDialog.value = true;
}

async function executeDelete() {
  const ids = selectedIdsList.value;
  if (ids.length === 0) return;
  try {
    await deleteRules(ids);
    selectedRows.value = [];
    selectionMode.value = false;
    await loadRules();
    Notify.create({ type: 'positive', message: '删除成功' });
  } catch (e) {
    Notify.create({
      type: 'negative',
      message: e instanceof Error ? e.message : '删除失败',
    });
  }
}

async function onRefresh(done: () => void) {
  await loadRules();
  done();
}

onMounted(loadRules);
</script>

<style scoped>
.rule-list-page {
  display: flex;
  flex-direction: column;
}
.format-filter {
  flex-shrink: 0;
  overflow: hidden;
}
.format-track {
  display: flex;
  gap: 6px;
  overflow-x: auto;
  -webkit-overflow-scrolling: touch;
  scrollbar-width: none;
}
.format-track::-webkit-scrollbar {
  display: none;
}
.format-track .q-chip {
  flex-shrink: 0;
}
.chip-count {
  margin-left: 4px;
  font-size: 11px;
  opacity: 0.7;
}
.rule-table {
  flex: 1;
}
.rule-table :deep(tbody tr) {
  cursor: pointer;
}
</style>

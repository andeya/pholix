<template>
  <q-page class="rule-list-page">
    <!-- Toolbar -->
    <div class="toolbar-area">
      <div v-if="!searchActive" class="toolbar-row">
        <div class="filter-chips">
          <q-chip
            v-for="opt in formatFilterOptions"
            :key="opt.value"
            :outline="formatFilter !== opt.value"
            :color="formatFilter === opt.value ? 'primary' : undefined"
            :text-color="formatFilter === opt.value ? 'white' : undefined"
            clickable dense
            @click="formatFilter = opt.value"
          >{{ opt.label }} ({{ opt.count }})</q-chip>
        </div>

        <div class="health-filter-chips">
          <q-chip
            v-for="opt in [
              { value: '', label: '全部' },
              { value: 'ok', label: '正常' },
              { value: 'failed', label: '异常' },
              { value: 'unknown', label: '未检查' },
            ]"
            :key="opt.value"
            :outline="healthFilter !== opt.value"
            :color="healthFilter === opt.value ? (opt.value === 'ok' ? 'positive' : opt.value === 'failed' ? 'negative' : 'primary') : undefined"
            :text-color="healthFilter === opt.value ? 'white' : undefined"
            clickable dense size="sm"
            @click="healthFilter = healthFilter === opt.value ? '' : opt.value"
          >{{ opt.label }}</q-chip>
        </div>

        <div class="toolbar-actions">
          <q-btn flat dense round icon="search" @click="searchActive = true" />

          <!-- Add dropdown -->
          <q-btn flat dense round icon="add" color="primary">
            <q-menu>
              <q-list dense style="min-width: 180px">
                <q-item clickable v-close-popup @click="router.push({ name: 'rule-ide' })">
                  <q-item-section avatar><q-icon name="edit" size="18px" /></q-item-section>
                  <q-item-section>创建新规则</q-item-section>
                </q-item>
                <q-item clickable v-close-popup @click="showUrlImportDialog = true">
                  <q-item-section avatar><q-icon name="link" size="18px" /></q-item-section>
                  <q-item-section>从 URL 导入</q-item-section>
                </q-item>
                <q-item clickable v-close-popup @click="handleImportFromFile">
                  <q-item-section avatar><q-icon name="upload_file" size="18px" /></q-item-section>
                  <q-item-section>从文件导入</q-item-section>
                </q-item>
                <q-item clickable v-close-popup @click="handleImportFromClipboard">
                  <q-item-section avatar><q-icon name="content_paste" size="18px" /></q-item-section>
                  <q-item-section>从剪贴板导入</q-item-section>
                </q-item>
              </q-list>
            </q-menu>
          </q-btn>

          <q-btn
            flat dense round icon="content_copy"
            :loading="dedupLoading"
            @click="handleFindDuplicates"
          >
            <q-tooltip>一键去重</q-tooltip>
          </q-btn>
          <q-btn
            flat dense round icon="monitor_heart"
            :loading="healthCheckRunning"
            @click="handleHealthCheck"
          >
            <q-tooltip>{{ healthCheckRunning ? healthCheckProgress : '健康检查' }}</q-tooltip>
          </q-btn>
          <q-btn
            v-if="!selectionMode"
            flat dense round icon="checklist"
            @click="selectionMode = true"
          />
          <q-btn
            v-if="selectionMode"
            flat dense round icon="close"
            @click="exitSelectionMode"
          />
        </div>
      </div>

      <!-- Search bar -->
      <div v-else class="search-row">
        <q-btn flat dense round icon="arrow_back" @click="searchActive = false; searchQuery = ''" />
        <div class="search-input-wrap">
          <q-icon name="search" size="18px" class="pholix-text-secondary" />
          <input
            ref="searchInputRef"
            v-model="searchQuery"
            type="text"
            class="search-native-input"
            placeholder="搜索规则..."
            autofocus
          />
          <q-btn v-if="searchQuery" flat round dense icon="close" size="sm" @click="searchQuery = ''" />
        </div>
      </div>
    </div>

    <!-- Content -->
    <div class="content-area">
      <q-pull-to-refresh :disable="loading" @refresh="onRefresh">
        <div class="scroll-container">
          <LoadingState v-if="loading && rules.length === 0" message="加载规则中..." />

          <EmptyState
            v-else-if="rules.length === 0"
            icon="extension"
            title="暂无规则"
            subtitle="导入规则源开始探索内容"
          >
            <q-btn color="primary" label="导入规则" icon="add" class="q-mt-md" @click="showUrlImportDialog = true" />
          </EmptyState>

          <EmptyState
            v-else-if="displayRules.length === 0"
            icon="filter_list_off"
            title="无匹配规则"
            subtitle="该分类下暂无规则"
          />

          <div v-else class="rule-list">
            <div
              v-for="rule in displayRules"
              :key="rule.id"
              class="rule-card"
              :class="{ 'rule-card--selected': selectedIds.has(rule.id) }"
              @click="selectionMode ? toggleSelect(rule.id) : router.push({ name: 'rule-ide', params: { id: rule.id } })"
              @mousedown.prevent="onLongPressStart(rule.id)"
              @mouseup="onLongPressEnd"
              @mouseleave="onLongPressEnd"
              @touchstart.passive="onLongPressStart(rule.id)"
              @touchend="onLongPressEnd"
              @touchcancel="onLongPressEnd"
            >
              <!-- Checkbox -->
              <q-checkbox
                v-if="selectionMode"
                :model-value="selectedIds.has(rule.id)"
                class="rule-checkbox"
                @update:model-value="toggleSelect(rule.id)"
                @click.stop
              />

              <!-- Status dot -->
              <div class="status-dot" :class="statusClass(rule)" />

              <!-- Info -->
              <div class="rule-info">
                <div class="rule-name line-clamp-1">{{ rule.name }}</div>
                <div class="rule-url pholix-text-secondary line-clamp-1">{{ rule.base_url }}</div>
                <div class="rule-badges">
                  <q-badge :color="contentTypeColor(rule.content_type)" :label="rule.content_type" />
                  <q-badge v-if="rule.origin_format" color="grey-6" :label="formatLabel(rule.origin_format)" />
                </div>
              </div>

              <!-- Test button -->
              <q-btn
                v-if="!selectionMode"
                flat dense round
                :icon="testingIds.has(rule.id) ? undefined : 'speed'"
                :loading="testingIds.has(rule.id)"
                size="sm"
                class="test-btn"
                @click.stop="testRule(rule)"
              />
              <q-icon v-if="!selectionMode" name="chevron_right" size="20px" class="pholix-text-secondary" />
            </div>
          </div>
        </div>
      </q-pull-to-refresh>
    </div>

    <!-- Batch bar -->
    <transition name="slide-up">
      <div v-if="selectionMode" class="batch-bar">
        <q-btn flat dense no-caps @click="toggleSelectAll">
          {{ isAllSelected ? '取消全选' : '全选' }}
        </q-btn>
        <q-space />
        <span class="pholix-text-secondary batch-count">已选 {{ selectedIds.size }} 项</span>
        <q-btn flat dense color="negative" icon="delete_outline" label="删除" :disable="selectedIds.size === 0" @click="confirmDeleteSelected" />
        <q-btn flat dense icon="download" label="导出" :disable="selectedIds.size === 0" @click="handleExportSelected" />
        <q-btn flat dense icon="speed" label="测试" :disable="selectedIds.size === 0" @click="testSelectedRules" />
      </div>
    </transition>

    <!-- Delete dialog -->
    <q-dialog v-model="showDeleteDialog" persistent>
      <q-card style="min-width: 320px">
        <q-card-section>
          <div class="text-h6">确认删除</div>
          <div class="q-mt-sm text-body2">确定要删除选中的 {{ selectedIds.size }} 条规则吗？</div>
        </q-card-section>
        <q-card-actions align="right">
          <q-btn flat label="取消" v-close-popup />
          <q-btn flat label="删除" color="negative" @click="executeDelete" v-close-popup />
        </q-card-actions>
      </q-card>
    </q-dialog>

    <!-- URL import dialog -->
    <q-dialog v-model="showUrlImportDialog" persistent>
      <q-card style="min-width: 420px">
        <q-card-section>
          <div class="text-h6">从 URL 导入</div>
          <q-input
            v-model="importUrl"
            outlined dense
            label="规则URL"
            placeholder="https://example.com/rules.json"
            class="q-mt-md"
            :loading="urlImportLoading"
            @keyup.enter="doImportFromUrl"
          />
          <q-banner v-if="isLanzouUrl" dense rounded class="bg-blue-1 text-blue-9 q-mt-sm">
            <template #avatar><q-icon name="cloud_download" color="blue" /></template>
            检测到蓝奏云链接，将自动解析并下载 JSON 规则文件
          </q-banner>
          <q-input
            v-if="isLanzouUrl"
            v-model="importPassword"
            outlined dense
            label="访问密码（如无留空）"
            class="q-mt-sm"
          />
          <q-select
            v-model="importFormatHint"
            :options="importFormatOptions"
            emit-value map-options
            outlined dense
            label="规则格式"
            class="q-mt-sm"
          />

          <!-- Progress -->
          <div v-if="urlImportLoading" class="q-mt-md">
            <div class="pholix-text-secondary q-mb-xs">{{ importProgress }}</div>
            <q-linear-progress indeterminate color="primary" size="4px" />
          </div>
        </q-card-section>
        <q-card-actions align="right">
          <q-btn flat label="取消" v-close-popup />
          <q-btn unelevated label="导入" color="primary" :loading="urlImportLoading" @click="doImportFromUrl" />
        </q-card-actions>
      </q-card>
    </q-dialog>

    <!-- Import result dialog -->
    <q-dialog v-model="showImportResultDialog" persistent>
      <q-card style="min-width: 360px">
        <q-card-section>
          <div class="text-h6">导入结果</div>
          <div class="q-mt-md import-stats">
            <div class="stat-item stat-success">
              <q-icon name="check_circle" color="positive" size="20px" />
              <span>成功 {{ importResult?.success_count ?? 0 }}</span>
            </div>
            <div class="stat-item stat-skip">
              <q-icon name="skip_next" color="warning" size="20px" />
              <span>跳过 {{ importResult?.skipped_count ?? 0 }}</span>
            </div>
          </div>
          <div v-if="(importResult?.skipped_dedup?.length ?? 0) > 0" class="q-mt-sm">
            <div class="text-weight-medium pholix-text-secondary">去重跳过:</div>
            <ul class="q-mt-xs q-pl-md">
              <li v-for="(d, i) in importResult?.skipped_dedup" :key="i" class="pholix-text-secondary">
                「{{ d.name }}」与已有规则「{{ d.existing_name }}」实现相同
              </li>
            </ul>
          </div>
          <div v-if="(importResult?.warnings?.length ?? 0) > 0" class="q-mt-sm">
            <div class="text-weight-medium pholix-text-secondary">警告:</div>
            <ul class="q-mt-xs q-pl-md">
              <li v-for="(w, i) in importResult?.warnings" :key="i" class="pholix-text-secondary">{{ w }}</li>
            </ul>
          </div>
        </q-card-section>
        <q-card-actions align="right">
          <q-btn flat label="确定" color="primary" v-close-popup />
        </q-card-actions>
      </q-card>
    </q-dialog>
    <!-- Dedup dialog -->
    <q-dialog v-model="showDedupDialog" persistent maximized>
      <q-card>
        <q-card-section class="row items-center">
          <div class="text-h6">重复规则</div>
          <q-space />
          <q-btn flat round dense icon="close" v-close-popup />
        </q-card-section>
        <q-separator />
        <q-card-section class="q-pa-md" style="max-height: 70vh; overflow-y: auto">
          <div v-for="group in dedupGroups" :key="group.impl_hash" class="dedup-group q-mb-lg">
            <div class="text-subtitle2 pholix-text-secondary q-mb-sm">重复组（{{ group.rules.length }} 条）</div>
            <q-list dense bordered separator class="rounded-borders">
              <q-item
                v-for="r in group.rules"
                :key="r.id"
                clickable
                :active="dedupKeepMap[group.impl_hash] === r.id"
                active-class="bg-green-1"
                @click="dedupKeepMap[group.impl_hash] = r.id"
              >
                <q-item-section avatar>
                  <q-radio :model-value="dedupKeepMap[group.impl_hash]" :val="r.id" @update:model-value="dedupKeepMap[group.impl_hash] = $event" />
                </q-item-section>
                <q-item-section>
                  <q-item-label>{{ r.name }}</q-item-label>
                  <q-item-label caption>{{ r.base_url }}</q-item-label>
                </q-item-section>
                <q-item-section side>
                  <q-badge :color="r.enabled ? 'positive' : 'grey'" :label="r.enabled ? '启用' : '禁用'" />
                </q-item-section>
              </q-item>
            </q-list>
          </div>
        </q-card-section>
        <q-separator />
        <q-card-actions align="right" class="q-pa-md">
          <q-btn flat label="取消" v-close-popup />
          <q-btn unelevated label="确认去重" color="primary" @click="executeDedupResolve" />
        </q-card-actions>
      </q-card>
    </q-dialog>
  </q-page>
</template>

<script setup lang="ts">
defineOptions({ name: 'RuleListView' });

import { ref, computed, onMounted, onUnmounted, nextTick, watch } from 'vue';
import { useRouter } from 'vue-router';
import { open, save } from '@tauri-apps/plugin-dialog';
import { readText } from '@tauri-apps/plugin-clipboard-manager';
import { listen, type UnlistenFn } from '@tauri-apps/api/event';
import { registerPageRefresh } from '@/composables/usePageRefresh';
import {
  listRules,
  listContent,
  deleteRules,
  importRules,
  importRulesFromFile,
  importRulesFromUrl,
  exportRulesToFile,
  findDuplicateRules,
  resolveDuplicates,
  checkRulesHealth,
  type ImportResultPayload,
} from '@/services/api';
import type { RuleSummary, DuplicateGroup } from '@/types/rule';
import EmptyState from '@/components/EmptyState.vue';
import LoadingState from '@/components/LoadingState.vue';
import { Notify } from 'quasar';

const router = useRouter();
registerPageRefresh(() => loadRules());

const rules = ref<RuleSummary[]>([]);
const loading = ref(true);
const searchActive = ref(false);
const searchQuery = ref('');
const searchInputRef = ref<HTMLInputElement | null>(null);
const selectionMode = ref(false);
const selectedIds = ref(new Set<string>());
const showDeleteDialog = ref(false);
const testingIds = ref(new Set<string>());

const formatFilter = ref('');
let longPressTimer: ReturnType<typeof setTimeout> | null = null;

watch(searchActive, async (v) => {
  if (v) { await nextTick(); searchInputRef.value?.focus(); }
});

// Import state
const showUrlImportDialog = ref(false);
const importUrl = ref('');
const importPassword = ref('');
const importFormatHint = ref('auto');
const urlImportLoading = ref(false);
const importProgress = ref('正在下载...');
const showImportResultDialog = ref(false);
const importResult = ref<ImportResultPayload | null>(null);

// Dedup state
const showDedupDialog = ref(false);
const dedupLoading = ref(false);
const dedupGroups = ref<DuplicateGroup[]>([]);
const dedupKeepMap = ref<Record<string, string>>({});

// Health check state
const healthCheckRunning = ref(false);
const healthCheckProgress = ref('');
const healthFilter = ref('');

let healthUnlisten: UnlistenFn | null = null;

onUnmounted(() => { healthUnlisten?.(); });

const isLanzouUrl = computed(() => /^https?:\/\/(?:www\.)?lanzou[a-z]*\.com\//.test(importUrl.value.trim().toLowerCase()));

const importFormatOptions = [
  { value: 'auto', label: '自动检测' },
  { value: 'tvbox', label: 'TVBox' },
  { value: 'legado', label: 'Legado (阅读)' },
  { value: 'native', label: 'Pholix 原生' },
];

// Format filter
const formatFilterOptions = computed(() => {
  const counts: Record<string, number> = {};
  for (const r of rules.value) { const fmt = r.origin_format || 'native'; counts[fmt] = (counts[fmt] || 0) + 1; }
  const opts = [{ value: '', label: '全部', count: rules.value.length }];
  const known = ['native', 'tvbox', 'legado'];
  const labelMap: Record<string, string> = { native: 'Pholix', tvbox: 'TVBox', legado: 'Legado' };
  for (const k of known) { if (counts[k]) opts.push({ value: k, label: labelMap[k], count: counts[k] }); }
  for (const [k, c] of Object.entries(counts)) { if (!known.includes(k)) opts.push({ value: k, label: k, count: c }); }
  return opts;
});

const filteredRules = computed(() => {
  let list = rules.value;
  if (formatFilter.value) list = list.filter(r => (r.origin_format || 'native') === formatFilter.value);
  if (healthFilter.value) {
    list = list.filter(r => r.health_status === healthFilter.value);
  }
  return list;
});

const displayRules = computed(() => {
  if (!searchQuery.value.trim()) return filteredRules.value;
  const q = searchQuery.value.trim().toLowerCase();
  return filteredRules.value.filter(r =>
    r.name.toLowerCase().includes(q) || (r.base_url ?? '').toLowerCase().includes(q)
  );
});

const isAllSelected = computed(() => displayRules.value.length > 0 && displayRules.value.every(r => selectedIds.value.has(r.id)));

function contentTypeColor(ct: string): string {
  return ({ Novel: 'teal', Video: 'red', Comic: 'purple', Article: 'blue', Music: 'orange' })[ct] ?? 'grey';
}

function formatLabel(fmt: string): string {
  return ({ native: 'Pholix', tvbox: 'TVBox', legado: 'Legado' })[fmt] ?? fmt;
}

function statusClass(rule: RuleSummary): string {
  if (!rule.enabled) return 'status-disabled';
  if ((rule as any)._testResult === 'ok' || rule.health_status === 'ok') return 'status-ok';
  if ((rule as any)._testResult === 'fail' || rule.health_status === 'failed') return 'status-fail';
  return 'status-default';
}

async function loadRules() {
  loading.value = true;
  try { rules.value = await listRules(); }
  catch (e) { Notify.create({ type: 'negative', message: e instanceof Error ? e.message : '加载规则失败' }); }
  finally { loading.value = false; }
}

function toggleSelect(id: string) {
  const set = new Set(selectedIds.value);
  if (set.has(id)) set.delete(id); else set.add(id);
  selectedIds.value = set;
}

function toggleSelectAll() {
  if (isAllSelected.value) selectedIds.value = new Set();
  else selectedIds.value = new Set(displayRules.value.map(r => r.id));
}

function exitSelectionMode() { selectionMode.value = false; selectedIds.value = new Set(); }

function onLongPressStart(id: string) {
  if (selectionMode.value) return;
  longPressTimer = setTimeout(() => {
    selectionMode.value = true;
    selectedIds.value = new Set([id]);
  }, 500);
}

function onLongPressEnd() {
  if (longPressTimer) { clearTimeout(longPressTimer); longPressTimer = null; }
}

async function testRule(rule: RuleSummary) {
  const set = new Set(testingIds.value);
  set.add(rule.id);
  testingIds.value = set;
  try {
    await listContent(rule.id, undefined, undefined, 1);
    (rule as any)._testResult = 'ok';
    Notify.create({ type: 'positive', message: `${rule.name}: 可用`, timeout: 2000 });
  } catch {
    (rule as any)._testResult = 'fail';
    Notify.create({ type: 'negative', message: `${rule.name}: 不可用`, timeout: 2000 });
  } finally {
    const s = new Set(testingIds.value);
    s.delete(rule.id);
    testingIds.value = s;
  }
}

async function testSelectedRules() {
  const ids = [...selectedIds.value];
  for (const id of ids) {
    const rule = rules.value.find(r => r.id === id);
    if (rule) await testRule(rule);
  }
}

function confirmDeleteSelected() { if (selectedIds.value.size > 0) showDeleteDialog.value = true; }

async function executeDelete() {
  const ids = [...selectedIds.value];
  try {
    await deleteRules(ids);
    exitSelectionMode();
    await loadRules();
    Notify.create({ type: 'positive', message: '删除成功' });
  } catch (e) {
    Notify.create({ type: 'negative', message: e instanceof Error ? e.message : '删除失败' });
  }
}

async function handleImportFromFile() {
  try {
    const selected = await open({ multiple: false, filters: [{ name: 'JSON', extensions: ['json'] }] });
    if (selected === null || Array.isArray(selected)) return;
    const result = await importRulesFromFile(selected);
    importResult.value = result;
    showImportResultDialog.value = true;
    await loadRules();
  } catch (e) {
    Notify.create({ type: 'negative', message: e instanceof Error ? e.message : '导入失败' });
  }
}

async function handleImportFromClipboard() {
  try {
    const text = await readText();
    if (!text?.trim()) { Notify.create({ type: 'warning', message: '剪贴板为空' }); return; }
    const result = await importRules(text);
    importResult.value = result;
    showImportResultDialog.value = true;
    await loadRules();
  } catch (e) {
    Notify.create({ type: 'negative', message: e instanceof Error ? e.message : '从剪贴板导入失败' });
  }
}

async function doImportFromUrl() {
  const url = importUrl.value.trim();
  if (!url) return;
  urlImportLoading.value = true;
  importProgress.value = '正在下载...';
  try {
    const hint = importFormatHint.value === 'auto' ? undefined : importFormatHint.value;
    const pwd = importPassword.value.trim() || undefined;
    importProgress.value = '正在解析规则...';
    const result = await importRulesFromUrl(url, hint, pwd);
    importResult.value = result;
    showImportResultDialog.value = true;
    showUrlImportDialog.value = false;
    importUrl.value = '';
    importPassword.value = '';
    importFormatHint.value = 'auto';
    await loadRules();
  } catch (e) {
    Notify.create({ type: 'negative', message: e instanceof Error ? e.message : '从URL导入失败' });
  } finally {
    urlImportLoading.value = false;
  }
}

async function handleExportSelected() {
  const ids = [...selectedIds.value];
  if (ids.length === 0) return;
  try {
    const path = await save({ filters: [{ name: 'JSON', extensions: ['json'] }], defaultPath: 'rules-export.json' });
    if (path === null) return;
    await exportRulesToFile(ids, path);
    Notify.create({ type: 'positive', message: '导出成功' });
  } catch (e) {
    Notify.create({ type: 'negative', message: e instanceof Error ? e.message : '导出失败' });
  }
}

// === Dedup ===
async function handleFindDuplicates() {
  dedupLoading.value = true;
  try {
    const groups = await findDuplicateRules();
    if (groups.length === 0) {
      Notify.create({ type: 'positive', message: '没有发现重复规则' });
      return;
    }
    dedupGroups.value = groups;
    dedupKeepMap.value = {};
    for (const g of groups) {
      const sorted = [...g.rules].sort((a, b) => (b.health_checked_at ?? '').localeCompare(a.health_checked_at ?? ''));
      dedupKeepMap.value[g.impl_hash] = sorted[0].id;
    }
    showDedupDialog.value = true;
  } catch (e) {
    Notify.create({ type: 'negative', message: e instanceof Error ? e.message : '去重查找失败' });
  } finally {
    dedupLoading.value = false;
  }
}

async function executeDedupResolve() {
  try {
    let totalDeleted = 0;
    for (const g of dedupGroups.value) {
      const keepId = dedupKeepMap.value[g.impl_hash];
      const deleteIds = g.rules.filter(r => r.id !== keepId).map(r => r.id);
      if (deleteIds.length > 0) {
        totalDeleted += await resolveDuplicates(keepId, deleteIds);
      }
    }
    showDedupDialog.value = false;
    Notify.create({ type: 'positive', message: `去重完成，删除了 ${totalDeleted} 条重复规则` });
    await loadRules();
  } catch (e) {
    Notify.create({ type: 'negative', message: e instanceof Error ? e.message : '去重失败' });
  }
}

// === Health Check ===
async function handleHealthCheck() {
  healthCheckRunning.value = true;
  let checked = 0;
  try {
    healthUnlisten = await listen<{ rule_id: string; status: string }>('health-check-result', (event) => {
      checked++;
      const r = rules.value.find(x => x.id === event.payload.rule_id);
      if (r) {
        r.health_status = event.payload.status;
        r.health_checked_at = new Date().toISOString();
      }
      healthCheckProgress.value = `检查中 ${checked}...`;
    });

    const enabledCount = rules.value.filter(r => r.enabled).length;
    healthCheckProgress.value = `检查中 0/${enabledCount}...`;
    const total = await checkRulesHealth([]);
    healthCheckProgress.value = '';
    Notify.create({ type: 'positive', message: `健康检查完成，共检查 ${total} 条规则` });
  } catch (e) {
    Notify.create({ type: 'negative', message: e instanceof Error ? e.message : '健康检查失败' });
  } finally {
    healthCheckRunning.value = false;
    healthUnlisten?.();
    healthUnlisten = null;
  }
}

async function onRefresh(done: () => void) { await loadRules(); done(); }

onMounted(loadRules);
</script>

<style scoped>
.rule-list-page { display: flex; flex-direction: column; min-height: 100%; }

.toolbar-area {
  padding: var(--pholix-space-base);
  flex-shrink: 0;
}

.toolbar-row, .search-row {
  display: flex;
  align-items: center;
  gap: var(--pholix-space-sm);
}

.filter-chips {
  display: flex; gap: var(--pholix-space-xs); overflow-x: auto; scrollbar-width: none; flex: 1;
}
.filter-chips::-webkit-scrollbar { display: none; }

.health-filter-chips {
  display: flex; gap: var(--pholix-space-xs); flex-shrink: 0;
}

.toolbar-actions { display: flex; align-items: center; gap: var(--pholix-space-xs); flex-shrink: 0; }

.search-input-wrap {
  flex: 1; display: flex; align-items: center; gap: var(--pholix-space-sm);
  padding: 0 var(--pholix-space-md); height: 40px;
  background: var(--pholix-bg-secondary); border-radius: var(--pholix-radius-md);
}

.search-native-input {
  flex: 1; border: none; outline: none; background: transparent;
  font-size: var(--pholix-text-base); color: var(--pholix-text-primary); min-width: 0;
}
.search-native-input::placeholder { color: var(--pholix-text-disabled); }

/* Content */
.content-area { flex: 1; overflow: hidden; display: flex; flex-direction: column; }
.scroll-container { flex: 1; overflow-y: auto; min-height: 200px; }

.rule-list { padding: 0 var(--pholix-space-base) var(--pholix-space-2xl); }

.rule-card {
  display: flex;
  align-items: center;
  gap: var(--pholix-space-sm);
  padding: var(--pholix-space-sm) var(--pholix-space-sm);
  border-radius: var(--pholix-radius-md);
  cursor: pointer;
  transition: background 0.15s ease;
}

.rule-card:hover { background: var(--pholix-bg-secondary); }
.rule-card--selected { background: rgba(92, 107, 192, 0.08); }

.rule-card + .rule-card { border-top: 1px solid var(--pholix-divider); }

.rule-checkbox { flex-shrink: 0; }

.status-dot {
  flex-shrink: 0; width: 8px; height: 8px; border-radius: 50%;
}
.status-default { background: var(--pholix-text-disabled); }
.status-ok { background: var(--q-positive); }
.status-fail { background: var(--q-negative); }
.status-disabled { background: var(--pholix-border); }

.rule-info { flex: 1; min-width: 0; }

.rule-name {
  font-size: var(--pholix-text-base); font-weight: 500; color: var(--pholix-text-primary);
}

.rule-url { font-size: var(--pholix-text-sm); margin-top: 1px; }

.rule-badges { display: flex; gap: var(--pholix-space-xs); margin-top: var(--pholix-space-xs); }

.test-btn { flex-shrink: 0; }

/* Batch bar */
.batch-bar {
  display: flex; align-items: center; gap: var(--pholix-space-sm);
  padding: var(--pholix-space-sm) var(--pholix-space-base);
  background: var(--pholix-bg-surface); border-top: 1px solid var(--pholix-divider);
}

.batch-count { font-size: var(--pholix-text-sm); }

.slide-up-enter-active, .slide-up-leave-active { transition: transform 0.2s ease, opacity 0.2s ease; }
.slide-up-enter-from, .slide-up-leave-to { transform: translateY(100%); opacity: 0; }

/* Import stats */
.import-stats { display: flex; gap: var(--pholix-space-base); }
.stat-item { display: flex; align-items: center; gap: var(--pholix-space-xs); font-size: var(--pholix-text-base); }

/* Dedup */
.dedup-group + .dedup-group { border-top: 1px solid var(--pholix-divider); padding-top: var(--pholix-space-base); }
</style>

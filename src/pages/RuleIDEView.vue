<template>
  <q-page class="rule-ide-page column no-wrap" :style-fn="pageStyle">
    <!-- Toolbar -->
    <q-toolbar class="ide-toolbar q-pa-sm">
      <q-input
        v-model="targetUrl"
        outlined
        dense
        placeholder="目标 URL（用于抓取源码和测试提取）"
        class="col-grow q-mr-sm"
        @keyup.enter="doFetchPage"
      >
        <template #append>
          <q-btn
            v-if="form.source.base_url && targetUrl !== form.source.base_url"
            flat dense round size="xs" icon="link"
            @click="targetUrl = form.source.base_url"
          >
            <q-tooltip>从 Base URL 填充</q-tooltip>
          </q-btn>
        </template>
      </q-input>
      <q-btn flat dense label="抓取" icon="download" :loading="fetching" @click="doFetchPage" />
      <q-separator vertical inset class="q-mx-xs" />
      <q-btn-dropdown flat dense label="测试" icon="play_arrow" :loading="testing" :disable="!ruleId" split @click="doTestExtraction(selectedTestGroup)">
        <q-list dense>
          <q-item v-for="g in testGroups" :key="g.value" clickable v-close-popup @click="doTestExtraction(g.value)">
            <q-item-section>{{ g.label }}</q-item-section>
          </q-item>
        </q-list>
      </q-btn-dropdown>
      <q-separator vertical inset class="q-mx-xs" />
      <q-btn flat dense label="保存" icon="save" color="primary" :loading="saving" @click="saveRule" />
    </q-toolbar>

    <q-splitter v-model="splitterRatio" unit="px" :limits="[200, 800]" class="rule-ide-splitter">
      <!-- Left: Source viewer + Console -->
      <template #before>
        <div class="column full-height">
          <!-- Source code viewer -->
          <div class="source-area col">
            <div v-if="fetchedSource" class="source-viewer">
              <div class="source-header row items-center q-px-sm q-py-xs">
                <q-icon name="code" size="16px" class="q-mr-xs" />
                <span class="text-caption ellipsis">{{ fetchedUrl }} ({{ fetchedStatus }})</span>
                <q-space />
                <q-btn flat dense round size="xs" icon="content_copy" @click="copySource">
                  <q-tooltip>复制源码</q-tooltip>
                </q-btn>
              </div>
              <pre class="source-code">{{ fetchedSource }}</pre>
            </div>
            <div v-else class="source-placeholder full-width full-height flex flex-center">
              <div class="text-center text-grey-6">
                <q-icon name="code" size="48px" class="q-mb-sm block" />
                <div class="text-body2">源码查看器</div>
                <div class="text-caption q-mt-xs">
                  输入 URL 后点击「抓取」查看页面源码
                </div>
                <div class="text-caption">源码可帮助你编写 CSS / XPath / JSONPath 选择器</div>
              </div>
            </div>
          </div>
          <q-separator />
          <!-- Console output -->
          <q-expansion-item
            v-model="consoleExpanded"
            icon="terminal"
            :label="`控制台输出${consoleLines > 0 ? ' (' + consoleLines + ')' : ''}`"
            header-class="ide-console-header"
            class="console-expansion"
          >
            <q-card flat bordered>
              <q-card-section class="console-output q-pa-sm">
                <div class="row q-mb-xs">
                  <q-space />
                  <q-btn flat dense size="xs" icon="delete_sweep" label="清空" @click="consoleOutput = ''" />
                </div>
                <pre class="text-caption console-text">{{ consoleOutput || '暂无输出' }}</pre>
              </q-card-section>
            </q-card>
          </q-expansion-item>
        </div>
      </template>

      <!-- Right: Editor -->
      <template #after>
        <div class="editor-panel column full-height">
          <div class="q-pa-sm ide-editor-header">
            <q-btn-toggle
              v-model="editorMode"
              :options="[
                { label: '表单', value: 'form', icon: 'edit_note' },
                { label: '代码', value: 'code', icon: 'code' },
              ]"
              spread
              no-caps
              toggle-color="primary"
              @update:model-value="onModeChange"
            />
          </div>

          <q-scroll-area class="col editor-scroll">
            <!-- Form mode -->
            <div v-if="editorMode === 'form'" class="q-pa-md">
              <q-expansion-item v-model="expanded.basic" icon="info" label="基本信息" default-opened>
                <q-card flat bordered class="q-pa-md">
                  <q-input v-model="form.source.name" outlined dense label="名称" class="q-mb-sm" />
                  <q-input v-model="form.source.base_url" outlined dense label="Base URL" class="q-mb-sm" />
                  <q-select
                    v-model="form.source.content_type"
                    :options="contentTypes"
                    outlined
                    dense
                    label="内容类型"
                    emit-value
                    map-options
                    class="q-mb-sm"
                  />
                  <q-input v-model="form.source.group" outlined dense label="分组" class="q-mb-sm" />
                  <q-toggle v-model="form.source.enabled" label="启用" />
                </q-card>
              </q-expansion-item>

              <q-expansion-item v-model="expanded.fetch" icon="cloud_download" label="采集配置">
                <q-card flat bordered class="q-pa-md">
                  <q-select
                    v-model="form.fetch.method"
                    :options="['http', 'webview', 'hybrid']"
                    outlined
                    dense
                    label="Method"
                    class="q-mb-sm"
                  />
                  <q-input v-model="form.fetch.user_agent" outlined dense label="User-Agent" class="q-mb-sm" />
                  <q-input v-model.number="form.fetch.timeout" type="number" outlined dense label="Timeout (ms)" class="q-mb-sm" />
                  <div class="text-caption q-mb-xs">Headers (JSON)</div>
                  <q-input
                    v-model="headersJson"
                    outlined
                    dense
                    type="textarea"
                    rows="3"
                    placeholder='{"Accept": "text/html"}'
                    class="q-mb-sm"
                  />
                </q-card>
              </q-expansion-item>

              <q-expansion-item v-model="expanded.extraction" icon="filter_alt" label="提取规则">
                <q-card flat bordered class="q-pa-md">
                  <ExtractionGroupEditor v-model="form.extraction.browse" label="Browse" />
                  <ExtractionGroupEditor v-model="form.extraction.detail" label="Detail" />
                  <ExtractionGroupEditor v-model="form.extraction.search" label="Search" />
                  <ExtractionGroupEditor v-model="form.extraction.chapters" label="Chapters" />
                  <ExtractionGroupEditor v-model="form.extraction.content" label="Content" />
                </q-card>
              </q-expansion-item>

              <q-expansion-item v-model="expanded.search" icon="search" label="搜索配置">
                <q-card flat bordered class="q-pa-md">
                  <q-input v-model="form.search!.url_template" outlined dense label="URL 模板" class="q-mb-sm" />
                  <q-input v-model="form.search!.method" outlined dense label="Method" class="q-mb-sm" />
                  <q-input v-model="form.search!.body" outlined dense type="textarea" rows="2" label="Body" class="q-mb-sm" />
                </q-card>
              </q-expansion-item>

              <q-expansion-item v-model="expanded.pagination" icon="pages" label="分页配置">
                <q-card flat bordered class="q-pa-md">
                  <q-input v-model="form.pagination!.page_param" outlined dense label="Page Param" class="q-mb-sm" />
                  <q-input v-model.number="form.pagination!.max_pages" type="number" outlined dense label="Max Pages" class="q-mb-sm" />
                </q-card>
              </q-expansion-item>

              <q-expansion-item v-model="expanded.script" icon="code" label="脚本扩展">
                <q-card flat bordered class="q-pa-md">
                  <q-input
                    v-model="form.script!.inline"
                    outlined
                    dense
                    type="textarea"
                    rows="6"
                    label="Inline Script"
                    placeholder="// JavaScript"
                    class="font-mono"
                  />
                </q-card>
              </q-expansion-item>
            </div>

            <!-- Code mode -->
            <div v-else class="q-pa-md code-mode-container">
              <q-input
                v-model="codeJson"
                outlined
                type="textarea"
                class="code-editor font-mono"
                placeholder='{"source": {...}, "fetch": {...}, ...}'
                @blur="parseCodeToForm"
              />
            </div>
          </q-scroll-area>
        </div>
      </template>
    </q-splitter>
  </q-page>
</template>

<script setup lang="ts">
defineOptions({ name: 'RuleIDEView' });

import { ref, reactive, computed, watch, onMounted } from 'vue';
import ExtractionGroupEditor from '@/components/ExtractionGroupEditor.vue';
import { useRoute, useRouter } from 'vue-router';
import { getRule, createRule, updateRule, fetchPage, testExtraction } from '@/services/api';
import type {
  Rule,
  RuleSource,
  FetchConfig,
  ExtractionRuleSet,
  SearchConfig,
  PaginationConfig,
  ScriptConfig,
} from '@/types/rule';
import { Notify, copyToClipboard } from 'quasar';

const route = useRoute();
const router = useRouter();
const ruleId = computed(() => route.params.id as string | undefined);

function pageStyle(offset: number) {
  return { height: `calc(100vh - ${offset}px)` };
}

const splitterRatio = ref(400);
const targetUrl = ref('');
const consoleExpanded = ref(false);
const consoleOutput = ref('');
const consoleLines = computed(() => consoleOutput.value ? consoleOutput.value.split('\n').filter(Boolean).length : 0);
const editorMode = ref<'form' | 'code'>('form');
const saving = ref(false);
const fetching = ref(false);
const testing = ref(false);
const selectedTestGroup = ref('browse');

const fetchedSource = ref('');
const fetchedUrl = ref('');
const fetchedStatus = ref(0);

const testGroups = [
  { value: 'browse', label: '测试 Browse 提取' },
  { value: 'detail', label: '测试 Detail 提取' },
  { value: 'search', label: '测试 Search 提取' },
  { value: 'content', label: '测试 Content 提取' },
  { value: 'categories', label: '测试 Categories 提取' },
];

const expanded = reactive({
  basic: true,
  fetch: false,
  extraction: false,
  search: false,
  pagination: false,
  script: false,
});

const contentTypes = ['Novel', 'Video', 'Comic', 'Article', 'Music'];

const form = reactive<{
  source: RuleSource;
  fetch: FetchConfig;
  extraction: ExtractionRuleSet;
  search: SearchConfig;
  pagination: PaginationConfig;
  script: ScriptConfig;
}>({
  source: { name: '', base_url: '', content_type: 'Novel', group: '', enabled: true },
  fetch: { method: 'http', user_agent: '', timeout: 30000 },
  extraction: {},
  search: { url_template: '', method: 'GET' },
  pagination: { page_param: '', max_pages: 10 },
  script: { inline: '', file: '', spider_ext: '', spider_class: '' },
});

const headersJson = ref('{}');
const codeJson = ref('');

watch(
  headersJson,
  (val) => {
    try {
      const parsed = JSON.parse(val || '{}');
      if (typeof parsed === 'object' && parsed !== null) {
        form.fetch.headers = parsed;
      }
    } catch { /* ignore */ }
  },
  { immediate: true }
);

watch(
  () => form.fetch.headers,
  (val) => { headersJson.value = JSON.stringify(val || {}, null, 2); },
  { deep: true }
);

function formToRule(): Record<string, unknown> {
  return {
    id: ruleId.value || '',
    source: { ...form.source },
    fetch: { ...form.fetch },
    extraction: JSON.parse(JSON.stringify(form.extraction)),
    search: (form.search?.url_template || form.script?.file || form.script?.inline)
      ? { ...form.search } : undefined,
    pagination: form.pagination?.page_param || form.pagination?.max_pages ? { ...form.pagination } : undefined,
    script: (form.script?.inline || form.script?.file || form.script?.spider_ext || form.script?.spider_class)
      ? { ...form.script } : undefined,
  };
}

function ruleToForm(rule: Rule) {
  form.source = { ...rule.source };
  form.fetch = { ...rule.fetch };
  form.extraction = JSON.parse(JSON.stringify(rule.extraction || {}));
  form.search = rule.search ? { ...rule.search } : { url_template: '', method: 'GET' };
  form.pagination = rule.pagination ? { ...rule.pagination } : { page_param: '', max_pages: 10 };
  form.script = rule.script ? { ...rule.script } : { inline: '', file: '', spider_ext: '', spider_class: '' };
  headersJson.value = JSON.stringify(rule.fetch?.headers || {}, null, 2);
}

function formToJson(): string {
  return JSON.stringify(formToRule(), null, 2);
}

function parseCodeToForm() {
  try {
    const parsed = JSON.parse(codeJson.value || '{}') as Record<string, unknown>;
    const rule: Rule = {
      id: (parsed.id as string) || '',
      source: (parsed.source as RuleSource) || form.source,
      fetch: (parsed.fetch as FetchConfig) || form.fetch,
      extraction: (parsed.extraction as ExtractionRuleSet) || {},
      search: parsed.search as SearchConfig | undefined,
      pagination: parsed.pagination as PaginationConfig | undefined,
      script: parsed.script as ScriptConfig | undefined,
    };
    ruleToForm(rule);
  } catch (e) {
    log(`[解析错误] ${e instanceof Error ? e.message : String(e)}`);
  }
}

function onModeChange(mode: 'form' | 'code') {
  if (mode === 'code') {
    codeJson.value = formToJson();
  } else {
    parseCodeToForm();
  }
}

function log(msg: string) {
  const ts = new Date().toLocaleTimeString();
  consoleOutput.value += `[${ts}] ${msg}\n`;
}

async function doFetchPage() {
  const url = targetUrl.value.trim();
  if (!url) {
    Notify.create({ type: 'warning', message: '请输入目标 URL' });
    return;
  }
  try { new URL(url); } catch {
    Notify.create({ type: 'negative', message: '无效的 URL' });
    return;
  }

  fetching.value = true;
  log(`[抓取] ${url} ...`);
  try {
    const result = await fetchPage(
      url,
      form.fetch.method || undefined,
      form.fetch.headers || undefined,
      form.fetch.user_agent || undefined,
      form.fetch.timeout || undefined,
    );
    fetchedSource.value = result.body;
    fetchedUrl.value = result.final_url;
    fetchedStatus.value = result.status;
    log(`[抓取完成] ${result.final_url} (${result.status}) - ${result.body.length} 字符`);
  } catch (e) {
    const msg = e instanceof Error ? e.message : String(e);
    log(`[抓取失败] ${msg}`);
    Notify.create({ type: 'negative', message: msg });
  } finally {
    fetching.value = false;
  }
}

async function doTestExtraction(group: string) {
  selectedTestGroup.value = group;

  if (!ruleId.value) {
    Notify.create({ type: 'warning', message: '请先保存规则再测试' });
    return;
  }

  const url = targetUrl.value.trim() || form.source.base_url;
  if (!url) {
    Notify.create({ type: 'warning', message: '请输入目标 URL 或设置 Base URL' });
    return;
  }

  testing.value = true;
  consoleExpanded.value = true;
  log(`[测试] ${group} 提取 (${url}) ...`);
  try {
    const ruleJson = editorMode.value === 'code' ? codeJson.value : formToJson();
    const result = await testExtraction(url, ruleJson, group);
    if (result.success) {
      const formatted = JSON.stringify(result.data, null, 2);
      log(`[测试成功] ${group} 提取结果:\n${formatted}`);
    } else {
      log(`[测试失败] ${result.error}`);
    }
  } catch (e) {
    const msg = e instanceof Error ? e.message : String(e);
    log(`[测试失败] ${msg}`);
  } finally {
    testing.value = false;
  }
}

async function copySource() {
  try {
    await copyToClipboard(fetchedSource.value);
    Notify.create({ type: 'positive', message: '已复制源码' });
  } catch {
    Notify.create({ type: 'negative', message: '复制失败' });
  }
}

async function saveRule() {
  try {
    const ruleJson = editorMode.value === 'code' ? codeJson.value : formToJson();
    const parsed = JSON.parse(ruleJson);
    if (!parsed.source?.name || !parsed.source?.base_url) {
      Notify.create({ type: 'warning', message: '请填写名称和 Base URL' });
      return;
    }
    saving.value = true;
    if (ruleId.value) {
      await updateRule(ruleId.value, ruleJson);
      Notify.create({ type: 'positive', message: '保存成功' });
    } else {
      const created = await createRule(ruleJson);
      Notify.create({ type: 'positive', message: '创建成功' });
      await router.replace({ name: 'rule-ide', params: { id: created.id } });
    }
    log('[保存成功]');
  } catch (e) {
    const msg = e instanceof Error ? e.message : '保存失败';
    Notify.create({ type: 'negative', message: msg });
    log(`[保存失败] ${msg}`);
  } finally {
    saving.value = false;
  }
}

async function loadRule() {
  const id = ruleId.value;
  if (!id) {
    ruleToForm({
      id: '',
      source: { name: '', base_url: '', content_type: 'Novel', group: '', enabled: true },
      fetch: { method: 'http', user_agent: '', timeout: 30000 },
      extraction: {},
      search: { url_template: '', method: 'GET' },
      pagination: { page_param: '', max_pages: 10 },
      script: { inline: '', file: '', spider_ext: '', spider_class: '' },
    });
    targetUrl.value = '';
    return;
  }
  try {
    const rule = await getRule(id);
    ruleToForm(rule);
    targetUrl.value = rule.source.base_url;
  } catch (e) {
    Notify.create({
      type: 'negative',
      message: e instanceof Error ? e.message : '加载规则失败',
    });
  }
}

onMounted(loadRule);
watch(ruleId, loadRule);
</script>

<style scoped>
.rule-ide-page {
  overflow: hidden;
}

.ide-toolbar {
  background: #eeeeee;
  flex-shrink: 0;
}
.body--dark .ide-toolbar {
  background: rgba(255, 255, 255, 0.08);
}

.ide-editor-header {
  background: #f5f5f5;
}
.body--dark .ide-editor-header {
  background: rgba(255, 255, 255, 0.06);
}

.rule-ide-splitter {
  flex: 1 1 0;
  min-height: 0;
  overflow: hidden;
}
.rule-ide-splitter :deep(.q-splitter__panel) {
  overflow: hidden;
}

.source-area {
  min-height: 200px;
  overflow: hidden;
  display: flex;
  flex-direction: column;
}

.source-placeholder {
  background: #f5f5f5;
}
.body--dark .source-placeholder {
  background: rgba(255, 255, 255, 0.06);
}

.source-viewer {
  display: flex;
  flex-direction: column;
  height: 100%;
  overflow: hidden;
}

.source-header {
  flex-shrink: 0;
  background: #e8e8e8;
  border-bottom: 1px solid rgba(0, 0, 0, 0.08);
}
.body--dark .source-header {
  background: rgba(255, 255, 255, 0.06);
  border-bottom-color: rgba(255, 255, 255, 0.08);
}

.source-code {
  flex: 1;
  overflow: auto;
  margin: 0;
  padding: 8px;
  font-family: 'Monaco', 'Menlo', 'Consolas', monospace;
  font-size: 12px;
  line-height: 1.5;
  white-space: pre-wrap;
  word-break: break-all;
  tab-size: 2;
}

.console-expansion {
  flex-shrink: 0;
  max-height: 260px;
}
</style>

<style>
.ide-console-header {
  background: #f5f5f5;
}
.body--dark .ide-console-header {
  background: rgba(255, 255, 255, 0.06);
}
</style>

<style scoped>
.console-output {
  max-height: 200px;
  overflow: auto;
}
.console-text {
  margin: 0;
  white-space: pre-wrap;
  word-break: break-all;
  font-family: 'Monaco', 'Menlo', 'Consolas', monospace;
  font-size: 12px;
  line-height: 1.5;
}

.editor-panel {
  min-width: 320px;
}
.editor-scroll {
  height: 100%;
}
.code-mode-container {
  display: flex;
  flex-direction: column;
  min-height: 100%;
}
.code-editor {
  flex: 1;
}
.code-editor :deep(textarea) {
  font-family: 'Monaco', 'Menlo', 'Consolas', monospace;
  font-size: 13px;
  min-height: calc(100vh - 200px);
}
.font-mono {
  font-family: 'Monaco', 'Menlo', 'Consolas', monospace;
}
</style>

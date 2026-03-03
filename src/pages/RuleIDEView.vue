<template>
  <q-page class="rule-ide-page column no-wrap">
    <!-- Toolbar -->
    <q-toolbar class="bg-grey-2 q-pa-sm">
      <q-input
        v-model="targetUrl"
        outlined
        dense
        placeholder="目标 URL"
        class="col-grow q-mr-sm"
        style="max-width: 400px"
      />
      <q-btn flat dense label="加载" icon="refresh" @click="loadPreview" />
      <q-btn flat dense label="保存" icon="save" color="primary" :loading="saving" @click="saveRule" />
      <q-btn flat dense label="测试" icon="play_arrow" @click="testExtraction" />
    </q-toolbar>

    <q-splitter v-model="splitterRatio" unit="px" :limits="[200, 800]" class="rule-ide-splitter">
      <!-- Left: Preview -->
      <template #before>
        <div class="column full-height">
          <div class="preview-area col">
            <iframe
              v-if="previewUrl"
              :src="previewUrl"
              class="full-width full-height"
              sandbox="allow-same-origin allow-scripts"
              title="Preview"
            />
            <div v-else class="preview-placeholder full-width full-height flex flex-center">
              <div class="text-center text-grey-6">
                <q-icon name="web" size="48px" class="q-mb-sm block" />
                <div class="text-body2">预览区域</div>
                <div class="text-caption q-mt-xs">
                  生产环境将使用 Tauri WebView 渲染
                </div>
                <div class="text-caption">输入 URL 后点击「加载」</div>
              </div>
            </div>
          </div>
          <q-separator />
          <q-expansion-item
            v-model="consoleExpanded"
            icon="terminal"
            label="控制台输出"
            header-class="bg-grey-1"
            class="console-expansion"
          >
            <q-card flat bordered>
              <q-card-section class="console-output">
                <pre class="text-caption">{{ consoleOutput }}</pre>
              </q-card-section>
            </q-card>
          </q-expansion-item>
        </div>
      </template>

      <!-- Right: Editor -->
      <template #after>
        <div class="editor-panel column full-height">
          <div class="q-pa-sm bg-grey-1">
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
              <!-- 基本信息 -->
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

              <!-- 采集配置 -->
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

              <!-- 提取规则 -->
              <q-expansion-item v-model="expanded.extraction" icon="filter_alt" label="提取规则">
                <q-card flat bordered class="q-pa-md">
                  <ExtractionGroupEditor
                    v-model="form.extraction.browse"
                    label="Browse"
                  />
                  <ExtractionGroupEditor
                    v-model="form.extraction.detail"
                    label="Detail"
                  />
                  <ExtractionGroupEditor
                    v-model="form.extraction.search"
                    label="Search"
                  />
                  <ExtractionGroupEditor
                    v-model="form.extraction.chapters"
                    label="Chapters"
                  />
                  <ExtractionGroupEditor
                    v-model="form.extraction.content"
                    label="Content"
                  />
                </q-card>
              </q-expansion-item>

              <!-- 搜索配置 -->
              <q-expansion-item v-model="expanded.search" icon="search" label="搜索配置">
                <q-card flat bordered class="q-pa-md">
                  <q-input v-model="form.search!.url_template" outlined dense label="URL 模板" class="q-mb-sm" />
                  <q-input v-model="form.search!.method" outlined dense label="Method" class="q-mb-sm" />
                  <q-input v-model="form.search!.body" outlined dense type="textarea" rows="2" label="Body" class="q-mb-sm" />
                </q-card>
              </q-expansion-item>

              <!-- 分页配置 -->
              <q-expansion-item v-model="expanded.pagination" icon="pages" label="分页配置">
                <q-card flat bordered class="q-pa-md">
                  <q-input v-model="form.pagination!.page_param" outlined dense label="Page Param" class="q-mb-sm" />
                  <q-input v-model.number="form.pagination!.max_pages" type="number" outlined dense label="Max Pages" class="q-mb-sm" />
                </q-card>
              </q-expansion-item>

              <!-- 脚本扩展 -->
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
                  <div class="text-caption q-mt-xs text-grey-6">生产环境将使用 CodeMirror 编辑</div>
                </q-card>
              </q-expansion-item>
            </div>

            <!-- Code mode -->
            <div v-else class="q-pa-md">
              <q-input
                v-model="codeJson"
                outlined
                type="textarea"
                class="code-editor font-mono"
                placeholder='{"source": {...}, "fetch": {...}, ...}'
                @blur="parseCodeToForm"
              />
              <div class="text-caption q-mt-xs text-grey-6">生产环境将使用 CodeMirror 编辑</div>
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
import { getRule, createRule, updateRule } from '@/services/api';
import type {
  Rule,
  RuleSource,
  FetchConfig,
  ExtractionRuleSet,
  SearchConfig,
  PaginationConfig,
  ScriptConfig,
} from '@/types/rule';
import { Notify } from 'quasar';

const route = useRoute();
const router = useRouter();
const ruleId = computed(() => route.params.id as string | undefined);

const splitterRatio = ref(400);
const targetUrl = ref('');
const previewUrl = ref('');
const consoleExpanded = ref(false);
const consoleOutput = ref('');
const editorMode = ref<'form' | 'code'>('form');
const saving = ref(false);

const expanded = reactive({
  basic: true,
  fetch: false,
  extraction: false,
  search: false,
  pagination: false,
  script: false,
});

const contentTypes = ['Novel', 'Video', 'Comic', 'Article', 'Music'];

function createDefaultRule(): Omit<Rule, 'id'> {
  return {
    source: {
      name: '',
      base_url: '',
      content_type: 'Novel',
      group: '',
      enabled: true,
    },
    fetch: {
      method: 'http',
      user_agent: '',
      timeout: 30000,
    },
    extraction: {},
    search: { url_template: '', method: 'GET' },
    pagination: { page_param: '', max_pages: 10 },
    script: { inline: '' },
  };
}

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
  script: { inline: '' },
});

const headersJson = ref('{}');
const codeJson = ref('');

// Sync headers JSON <-> form.fetch.headers
watch(
  headersJson,
  (val) => {
    try {
      const parsed = JSON.parse(val || '{}');
      if (typeof parsed === 'object' && parsed !== null) {
        form.fetch.headers = parsed;
      }
    } catch {
      // ignore invalid JSON
    }
  },
  { immediate: true }
);

watch(
  () => form.fetch.headers,
  (val) => {
    headersJson.value = JSON.stringify(val || {}, null, 2);
  },
  { deep: true }
);

function formToRule(): Omit<Rule, 'id'> & { id?: string } {
  const r: Record<string, unknown> = {
    source: { ...form.source },
    fetch: { ...form.fetch },
    extraction: JSON.parse(JSON.stringify(form.extraction)),
    search: form.search?.url_template ? { ...form.search } : undefined,
    pagination: form.pagination?.page_param || form.pagination?.max_pages ? { ...form.pagination } : undefined,
    script: form.script?.inline ? { ...form.script } : undefined,
  };
  return r as Omit<Rule, 'id'> & { id?: string };
}

function ruleToForm(rule: Rule) {
  form.source = { ...rule.source };
  form.fetch = { ...rule.fetch };
  form.extraction = JSON.parse(JSON.stringify(rule.extraction || {}));
  form.search = rule.search ? { ...rule.search } : { url_template: '', method: 'GET' };
  form.pagination = rule.pagination ? { ...rule.pagination } : { page_param: '', max_pages: 10 };
  form.script = rule.script ? { ...rule.script } : { inline: '' };
  headersJson.value = JSON.stringify(rule.fetch?.headers || {}, null, 2);
}

function formToJson(): string {
  const rule = formToRule();
  return JSON.stringify(rule, null, 2);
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
    consoleOutput.value += `[解析错误] ${e instanceof Error ? e.message : String(e)}\n`;
  }
}

function onModeChange(mode: 'form' | 'code') {
  if (mode === 'code') {
    codeJson.value = formToJson();
  } else {
    parseCodeToForm();
  }
}

function loadPreview() {
  const url = targetUrl.value.trim();
  if (!url) {
    Notify.create({ type: 'warning', message: '请输入目标 URL' });
    return;
  }
  try {
    new URL(url);
    previewUrl.value = url;
    consoleOutput.value += `[加载] ${url}\n`;
  } catch {
    Notify.create({ type: 'negative', message: '无效的 URL' });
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
  } catch (e) {
    Notify.create({
      type: 'negative',
      message: e instanceof Error ? e.message : '保存失败',
    });
  } finally {
    saving.value = false;
  }
}

function testExtraction() {
  consoleOutput.value += '[测试] 提取测试功能待实现\n';
}

async function loadRule() {
  const id = ruleId.value;
  if (!id) {
    const def = createDefaultRule();
    ruleToForm({ id: '', ...def });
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
  height: calc(100vh - 50px);
}
.rule-ide-splitter :deep(.q-splitter__panel) {
  overflow: hidden;
}
.preview-area {
  min-height: 200px;
}
.preview-placeholder {
  background: #f5f5f5;
}
.console-expansion {
  max-height: 200px;
}
.console-output {
  max-height: 150px;
  overflow: auto;
  font-family: monospace;
}
.console-output pre {
  margin: 0;
  white-space: pre-wrap;
  word-break: break-all;
}
.editor-panel {
  min-width: 320px;
}
.editor-scroll {
  height: 100%;
}
.code-editor :deep(textarea) {
  font-family: 'Monaco', 'Menlo', 'Consolas', monospace;
  font-size: 13px;
  min-height: 400px;
}
.font-mono {
  font-family: 'Monaco', 'Menlo', 'Consolas', monospace;
}
</style>

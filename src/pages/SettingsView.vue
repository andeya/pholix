<template>
  <q-page class="settings-page">
    <q-pull-to-refresh @refresh="onRefresh">
      <div class="settings-layout">
        <!-- Desktop anchor nav -->
        <nav v-if="isDesktop" class="settings-anchor-nav">
          <q-list dense>
            <q-item
              v-for="section in sections"
              :key="section.id"
              clickable
              v-ripple
              dense
              class="anchor-item"
              :class="{ 'anchor-item--active': activeAnchor === section.id }"
              @click="scrollToSection(section.id)"
            >
              <q-item-section avatar>
                <q-icon :name="section.icon" size="18px" />
              </q-item-section>
              <q-item-section>{{ section.label }}</q-item-section>
            </q-item>
          </q-list>
        </nav>

        <!-- Settings content -->
        <div class="settings-content" ref="scrollContainer">
          <!-- 外观 -->
          <section :id="'section-appearance'" class="pholix-settings-section">
            <div class="section-title">外观</div>
            <q-btn-toggle
              :model-value="settingsStore.theme"
              :options="[
                { label: '☀️ 浅色', value: 'light' },
                { label: '🌙 深色', value: 'dark' },
                { label: '💻 跟随系统', value: 'system' },
              ]"
              spread
              no-caps
              toggle-color="primary"
              @update:model-value="settingsStore.setTheme"
            />
          </section>

          <!-- 阅读偏好 -->
          <section :id="'section-reading'" class="pholix-settings-section">
            <div class="section-title">阅读偏好</div>

            <div class="section-item">
              <div class="item-label">小说字号</div>
              <div class="item-control row items-center">
                <q-slider
                  v-model="settingsStore.novelFontSize"
                  :min="14"
                  :max="28"
                  :step="2"
                  color="primary"
                  class="col"
                />
                <span class="item-value">{{ settingsStore.novelFontSize }}px</span>
              </div>
            </div>

            <div class="section-item">
              <div class="item-label">字体</div>
              <q-select
                v-model="settingsStore.readerFontFamily"
                :options="fontOptions"
                emit-value
                map-options
                dense
                outlined
              />
            </div>

            <div class="section-item">
              <div class="item-label">行高</div>
              <div class="item-control row items-center">
                <q-slider
                  v-model="settingsStore.novelLineHeight"
                  :min="1.4"
                  :max="2.4"
                  :step="0.2"
                  color="primary"
                  class="col"
                />
                <span class="item-value">{{ settingsStore.novelLineHeight.toFixed(1) }}</span>
              </div>
            </div>

            <div class="section-item">
              <div class="item-label">阅读背景</div>
              <div class="theme-dots">
                <div
                  v-for="t in readerThemeOptions"
                  :key="t.value"
                  class="theme-dot"
                  :class="{ 'theme-dot--active': settingsStore.readerTheme === t.value }"
                  :style="{ background: t.color }"
                  :title="t.label"
                  @click="settingsStore.readerTheme = t.value"
                />
              </div>
            </div>
          </section>

          <!-- 采集设置 -->
          <section :id="'section-engine'" class="pholix-settings-section">
            <div class="section-title">采集设置</div>

            <div class="section-item">
              <div class="item-label">HTTP 超时（秒）</div>
              <q-input
                v-model.number="settingsStore.httpTimeout"
                type="number"
                dense
                outlined
                suffix="秒"
                style="max-width: 120px"
              />
            </div>

            <div class="section-item">
              <div class="item-label">并发数</div>
              <div class="item-control row items-center">
                <q-slider
                  v-model="settingsStore.httpConcurrency"
                  :min="1"
                  :max="20"
                  :step="1"
                  color="primary"
                  class="col"
                />
                <span class="item-value">{{ settingsStore.httpConcurrency }}</span>
              </div>
            </div>

            <div class="section-item">
              <div class="item-label">默认采集通道</div>
              <q-select
                v-model="settingsStore.defaultChannel"
                :options="channelOptions"
                emit-value
                map-options
                dense
                outlined
              />
            </div>
          </section>

          <!-- 备份与恢复 -->
          <section :id="'section-backup'" class="pholix-settings-section">
            <div class="section-title">备份与恢复</div>

            <div class="section-item">
              <div class="item-label">本地备份</div>
              <div class="row q-gutter-sm">
                <q-btn outline color="primary" label="创建备份" icon="save_alt" :loading="backupLoading" @click="handleCreateBackup" />
                <q-btn outline color="primary" label="恢复备份" icon="restore" :loading="restoreLoading" @click="handleRestoreBackup" />
              </div>
            </div>

            <div class="section-item">
              <div class="item-label">WebDAV 云备份</div>
              <div class="webdav-status q-mb-sm">
                <q-icon
                  :name="webdavConfigured ? 'cloud_done' : 'cloud_off'"
                  :color="webdavConfigured ? 'positive' : 'grey'"
                  size="18px"
                />
                <span class="pholix-text-secondary">
                  {{ webdavConfigured ? settingsStore.webdavUrl : '未配置' }}
                </span>
              </div>
              <div class="row q-gutter-sm">
                <q-btn outline color="secondary" label="配置" icon="settings" @click="showWebdavConfig = true" />
                <q-btn outline color="primary" label="备份到云端" icon="cloud_upload" :loading="webdavBackupLoading" :disable="!webdavConfigured" @click="handleWebdavBackup" />
                <q-btn outline color="primary" label="从云端恢复" icon="cloud_download" :disable="!webdavConfigured" @click="handleWebdavRestore" />
              </div>
            </div>
          </section>

          <!-- 数据管理 -->
          <section :id="'section-data'" class="pholix-settings-section">
            <div class="section-title">数据管理</div>

            <div class="section-item">
              <div v-if="cacheStats" class="pholix-text-secondary q-mb-sm">
                缓存: {{ cacheStats.count }} 项 · {{ formatBytes(cacheStats.size_bytes) }}
              </div>
              <div class="row q-gutter-sm wrap">
                <q-btn flat label="清除内容缓存" icon="cached" :loading="clearingCache" @click="confirmAction('cache')" />
                <q-btn flat label="清除搜索历史" icon="history" :loading="clearingSearch" @click="confirmAction('search')" />
                <q-btn flat label="清除浏览历史" icon="visibility_off" :loading="clearingBrowse" @click="confirmAction('browse')" />
              </div>
            </div>
          </section>

          <!-- 导入导出 -->
          <section :id="'section-io'" class="pholix-settings-section">
            <div class="section-title">导入导出</div>
            <div class="row q-gutter-sm">
              <q-btn outline color="primary" label="导出配置" icon="download" />
              <q-btn outline color="primary" label="导入配置" icon="upload" />
            </div>
          </section>

          <!-- 关于 -->
          <section :id="'section-about'" class="pholix-settings-section">
            <div class="section-title">关于</div>
            <div class="about-content">
              <div class="about-name">Pholix</div>
              <div class="about-version pholix-text-secondary">v{{ appVersion }}</div>
              <div class="about-desc pholix-text-secondary">万能爬虫阅读器 · Vue 3 + Quasar + Tauri</div>
            </div>
          </section>
        </div>
      </div>
    </q-pull-to-refresh>

    <!-- Confirm dialogs -->
    <q-dialog v-model="showConfirmDialog" persistent>
      <q-card style="min-width: 320px">
        <q-card-section>
          <div class="text-h6">{{ confirmTitle }}</div>
          <div class="q-mt-sm text-body2">{{ confirmMessage }}</div>
        </q-card-section>
        <q-card-actions align="right">
          <q-btn flat label="取消" v-close-popup />
          <q-btn flat label="确认" color="negative" @click="executeConfirmedAction" v-close-popup />
        </q-card-actions>
      </q-card>
    </q-dialog>

    <!-- WebDAV config dialog -->
    <q-dialog v-model="showWebdavConfig" persistent>
      <q-card style="min-width: 420px">
        <q-card-section>
          <div class="text-h6">WebDAV 配置</div>
        </q-card-section>
        <q-card-section class="q-pt-none column q-gutter-sm">
          <q-input v-model="settingsStore.webdavUrl" label="服务器地址" dense outlined placeholder="https://dav.jianguoyun.com/dav/" />
          <q-input v-model="settingsStore.webdavUser" label="账户" dense outlined />
          <q-input v-model="settingsStore.webdavPass" label="应用密码" type="password" dense outlined />
          <q-input v-model="settingsStore.webdavDir" label="远程目录" dense outlined placeholder="/Pholix/backups/" />
        </q-card-section>
        <q-card-actions align="right">
          <q-btn flat label="取消" v-close-popup />
          <q-btn outline color="secondary" label="测试连接" icon="wifi" :loading="webdavTesting" @click="handleTestWebdav" />
          <q-btn unelevated color="primary" label="保存" v-close-popup />
        </q-card-actions>
      </q-card>
    </q-dialog>

    <!-- WebDAV restore list -->
    <q-dialog v-model="showWebdavRestoreDialog" persistent>
      <q-card style="min-width: 400px">
        <q-card-section><div class="text-h6">选择备份</div></q-card-section>
        <q-card-section class="q-pt-none">
          <q-list v-if="webdavFiles.length" separator>
            <q-item v-for="f in webdavFiles" :key="f.name" clickable @click="doWebdavRestore(f.name)">
              <q-item-section>
                <q-item-label>{{ f.name }}</q-item-label>
                <q-item-label caption>{{ formatBytes(f.size) }} · {{ f.modified }}</q-item-label>
              </q-item-section>
            </q-item>
          </q-list>
          <div v-else class="pholix-text-secondary text-center q-pa-md">暂无云端备份</div>
        </q-card-section>
        <q-card-actions align="right">
          <q-btn flat label="取消" v-close-popup />
        </q-card-actions>
      </q-card>
    </q-dialog>

    <!-- Restore result -->
    <q-dialog v-model="showRestoreResultDialog" persistent>
      <q-card style="min-width: 320px">
        <q-card-section>
          <div class="text-h6">恢复完成</div>
          <div class="q-mt-sm">已恢复 {{ restoreResult?.restored_rules ?? 0 }} 条规则</div>
        </q-card-section>
        <q-card-actions align="right">
          <q-btn flat label="确定" color="primary" v-close-popup />
        </q-card-actions>
      </q-card>
    </q-dialog>
  </q-page>
</template>

<script setup lang="ts">
defineOptions({ name: 'SettingsView' });

import { ref, computed, onMounted } from 'vue';
import { useQuasar } from 'quasar';
import { open, save } from '@tauri-apps/plugin-dialog';
import { registerPageRefresh } from '@/composables/usePageRefresh';
import {
  getCacheStats,
  clearContentCache,
  clearSearchHistory,
  clearBrowseHistory,
  createLocalBackup,
  restoreLocalBackup,
  webdavTestConnection,
  webdavBackup,
  webdavListBackups,
  webdavRestore,
  type CacheStats,
  type RestoreResult,
  type RemoteFile,
} from '@/services/api';
import { useSettingsStore } from '@/stores/settingsStore';
import { Notify } from 'quasar';

const $q = useQuasar();
const settingsStore = useSettingsStore();
const appVersion = ref('0.1.0');
const isDesktop = computed(() => $q.screen.width >= 1200);
const activeAnchor = ref('section-appearance');

registerPageRefresh(() => loadCacheStats());

const sections = [
  { id: 'section-appearance', label: '外观', icon: 'palette' },
  { id: 'section-reading', label: '阅读偏好', icon: 'menu_book' },
  { id: 'section-engine', label: '采集设置', icon: 'speed' },
  { id: 'section-backup', label: '备份与恢复', icon: 'backup' },
  { id: 'section-data', label: '数据管理', icon: 'storage' },
  { id: 'section-io', label: '导入导出', icon: 'swap_horiz' },
  { id: 'section-about', label: '关于', icon: 'info' },
];

const fontOptions = [
  { value: 'system', label: '系统默认' },
  { value: 'serif', label: '衬线字体 (宋体)' },
  { value: 'sans-serif', label: '无衬线字体' },
  { value: 'kai', label: '楷体' },
];

const channelOptions = [
  { value: 'http', label: 'HTTP' },
  { value: 'webview', label: 'WebView' },
  { value: 'hybrid', label: '混合' },
];

const readerThemeOptions = [
  { value: 'light' as const, label: '白纸', color: '#FFFFFF' },
  { value: 'paper' as const, label: '暖黄', color: '#F5F0E8' },
  { value: 'eye-care' as const, label: '护眼绿', color: '#E8F5E9' },
];

const scrollContainer = ref<HTMLElement | null>(null);

function scrollToSection(id: string) {
  activeAnchor.value = id;
  const el = document.getElementById(id);
  el?.scrollIntoView({ behavior: 'smooth', block: 'start' });
}

// Cache & data management
const cacheStats = ref<CacheStats | null>(null);
const clearingCache = ref(false);
const clearingSearch = ref(false);
const clearingBrowse = ref(false);

const showConfirmDialog = ref(false);
const confirmTitle = ref('');
const confirmMessage = ref('');
const confirmActionType = ref<'cache' | 'search' | 'browse'>('cache');

function confirmAction(type: 'cache' | 'search' | 'browse') {
  const map = {
    cache: { title: '清除内容缓存', message: '确定要清除所有内容缓存吗？' },
    search: { title: '清除搜索历史', message: '确定要清除所有搜索历史吗？' },
    browse: { title: '清除浏览历史', message: '确定要清除所有浏览历史吗？此操作不可恢复。' },
  };
  confirmTitle.value = map[type].title;
  confirmMessage.value = map[type].message;
  confirmActionType.value = type;
  showConfirmDialog.value = true;
}

async function executeConfirmedAction() {
  const type = confirmActionType.value;
  const loadingRef = type === 'cache' ? clearingCache : type === 'search' ? clearingSearch : clearingBrowse;
  const fn = type === 'cache' ? clearContentCache : type === 'search' ? clearSearchHistory : clearBrowseHistory;
  const msg = type === 'cache' ? '内容缓存已清除' : type === 'search' ? '搜索历史已清除' : '浏览历史已清除';

  loadingRef.value = true;
  try {
    await fn();
    if (type === 'cache') await loadCacheStats();
    Notify.create({ type: 'positive', message: msg });
  } catch (e) {
    Notify.create({ type: 'negative', message: e instanceof Error ? e.message : '操作失败' });
  } finally {
    loadingRef.value = false;
  }
}

async function loadCacheStats() {
  try { cacheStats.value = await getCacheStats(); } catch { cacheStats.value = null; }
}

function formatBytes(bytes: number): string {
  if (bytes === 0) return '0 B';
  const k = 1024;
  const sizes = ['B', 'KB', 'MB', 'GB'];
  const i = Math.floor(Math.log(bytes) / Math.log(k));
  return `${parseFloat((bytes / Math.pow(k, i)).toFixed(2))} ${sizes[i]}`;
}

// Backup
const backupLoading = ref(false);
const restoreLoading = ref(false);
const showRestoreResultDialog = ref(false);
const restoreResult = ref<RestoreResult | null>(null);

async function handleCreateBackup() {
  if (backupLoading.value) return;
  try {
    const path = await save({
      filters: [{ name: 'JSON', extensions: ['json'] }],
      defaultPath: `pholix-backup-${new Date().toISOString().slice(0, 10)}.json`,
    });
    if (path === null) return;
    backupLoading.value = true;
    const result = await createLocalBackup(path);
    Notify.create({ type: 'positive', message: `备份已创建: ${result}` });
  } catch (e) {
    Notify.create({ type: 'negative', message: e instanceof Error ? e.message : '创建备份失败' });
  } finally {
    backupLoading.value = false;
  }
}

async function handleRestoreBackup() {
  if (restoreLoading.value) return;
  try {
    const path = await open({ multiple: false, filters: [{ name: 'JSON', extensions: ['json'] }] });
    if (path === null || Array.isArray(path)) return;
    restoreLoading.value = true;
    const result = await restoreLocalBackup(path);
    restoreResult.value = result;
    showRestoreResultDialog.value = true;
  } catch (e) {
    Notify.create({ type: 'negative', message: e instanceof Error ? e.message : '恢复备份失败' });
  } finally {
    restoreLoading.value = false;
  }
}

// WebDAV
const webdavTesting = ref(false);
const webdavBackupLoading = ref(false);
const showWebdavConfig = ref(false);
const showWebdavRestoreDialog = ref(false);
const webdavFiles = ref<RemoteFile[]>([]);
const webdavConfigured = computed(() => !!settingsStore.webdavUrl && !!settingsStore.webdavUser);

async function handleTestWebdav() {
  webdavTesting.value = true;
  try {
    const ok = await webdavTestConnection(settingsStore.webdavUrl, settingsStore.webdavUser, settingsStore.webdavPass);
    Notify.create({ type: ok ? 'positive' : 'warning', message: ok ? '连接成功' : '连接失败' });
  } catch (e) {
    Notify.create({ type: 'negative', message: e instanceof Error ? e.message : '连接失败' });
  } finally {
    webdavTesting.value = false;
  }
}

async function handleWebdavBackup() {
  webdavBackupLoading.value = true;
  try {
    const name = await webdavBackup(settingsStore.webdavUrl, settingsStore.webdavUser, settingsStore.webdavPass, settingsStore.webdavDir);
    Notify.create({ type: 'positive', message: `已上传: ${name}` });
  } catch (e) {
    Notify.create({ type: 'negative', message: e instanceof Error ? e.message : '备份失败' });
  } finally {
    webdavBackupLoading.value = false;
  }
}

async function handleWebdavRestore() {
  try {
    webdavFiles.value = await webdavListBackups(settingsStore.webdavUrl, settingsStore.webdavUser, settingsStore.webdavPass, settingsStore.webdavDir);
    showWebdavRestoreDialog.value = true;
  } catch (e) {
    Notify.create({ type: 'negative', message: e instanceof Error ? e.message : '获取备份列表失败' });
  }
}

async function doWebdavRestore(fileName: string) {
  showWebdavRestoreDialog.value = false;
  try {
    const remotePath = settingsStore.webdavDir.replace(/\/$/, '') + '/' + fileName;
    const result = await webdavRestore(settingsStore.webdavUrl, settingsStore.webdavUser, settingsStore.webdavPass, remotePath);
    restoreResult.value = result;
    showRestoreResultDialog.value = true;
  } catch (e) {
    Notify.create({ type: 'negative', message: e instanceof Error ? e.message : '恢复失败' });
  }
}

async function onRefresh(done: () => void) {
  await loadCacheStats();
  done();
}

onMounted(() => { loadCacheStats(); });
</script>

<style scoped>
.settings-page {
  max-width: 960px;
  margin: 0 auto;
}

.settings-layout {
  display: flex;
  gap: var(--pholix-space-lg);
  padding: var(--pholix-space-base);
}

.settings-anchor-nav {
  position: sticky;
  top: var(--pholix-space-base);
  flex-shrink: 0;
  width: 180px;
  align-self: flex-start;
}

.anchor-item {
  border-radius: var(--pholix-radius-sm);
  min-height: 36px;
  color: var(--pholix-text-secondary);
}

.anchor-item--active {
  color: var(--q-primary);
  font-weight: 500;
}

.settings-content {
  flex: 1;
  min-width: 0;
}

/* Section items */
.section-item + .section-item {
  border-top: 1px solid var(--pholix-divider);
  padding-top: var(--pholix-space-sm);
  margin-top: var(--pholix-space-sm);
}

.item-label {
  font-size: var(--pholix-text-base);
  color: var(--pholix-text-primary);
  margin-bottom: var(--pholix-space-xs);
}

.item-control {
  gap: var(--pholix-space-sm);
}

.item-value {
  font-size: var(--pholix-text-sm);
  color: var(--pholix-text-secondary);
  min-width: 40px;
  text-align: right;
}

/* Reader theme dots */
.theme-dots {
  display: flex;
  gap: var(--pholix-space-sm);
}

.theme-dot {
  width: 32px;
  height: 32px;
  border-radius: var(--pholix-radius-full);
  border: 2px solid var(--pholix-border);
  cursor: pointer;
  transition: border-color 0.15s ease, transform 0.15s ease;
}

.theme-dot:hover {
  transform: scale(1.1);
}

.theme-dot--active {
  border-color: var(--q-primary);
  border-width: 3px;
}

/* WebDAV status */
.webdav-status {
  display: flex;
  align-items: center;
  gap: var(--pholix-space-xs);
  font-size: var(--pholix-text-sm);
}

/* About */
.about-content {
  text-align: center;
  padding: var(--pholix-space-base) 0;
}

.about-name {
  font-size: var(--pholix-text-xl);
  font-weight: 700;
  color: var(--pholix-text-primary);
}

.about-version {
  font-size: var(--pholix-text-sm);
  margin-top: 2px;
}

.about-desc {
  font-size: var(--pholix-text-sm);
  margin-top: var(--pholix-space-xs);
}
</style>

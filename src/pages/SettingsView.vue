<template>
  <q-page class="settings-page">
    <q-pull-to-refresh @refresh="onRefresh">
    <div class="q-pa-md">
      <div class="text-h5 q-mb-md">设置</div>

      <!-- 外观设置 -->
      <q-card flat bordered class="q-mb-md">
        <q-card-section>
          <div class="text-subtitle1 text-weight-medium q-mb-sm">外观设置</div>
          <q-btn-toggle
            :model-value="settingsStore.theme"
            :options="[
              { label: '浅色', value: 'light', icon: 'light_mode' },
              { label: '深色', value: 'dark', icon: 'dark_mode' },
              { label: '跟随系统', value: 'system', icon: 'brightness_auto' },
            ]"
            spread
            no-caps
            toggle-color="primary"
            @update:model-value="settingsStore.setTheme"
          />
        </q-card-section>
      </q-card>

      <!-- 浏览设置 -->
      <q-card flat bordered class="q-mb-md">
        <q-card-section>
          <div class="text-subtitle1 text-weight-medium q-mb-sm">浏览设置</div>
          <q-slider
            v-model="settingsStore.pageSize"
            :min="10"
            :max="50"
            :step="5"
            label
            :label-value="`每页 ${settingsStore.pageSize} 项`"
            color="primary"
            class="q-mb-xs"
          />
          <div class="text-caption text-grey-6">每次下滑加载的内容数量（{{ settingsStore.pageSize }}项），值越小加载越快</div>
        </q-card-section>
      </q-card>

      <!-- 数据管理 -->
      <q-card flat bordered class="q-mb-md">
        <q-card-section>
          <div class="text-subtitle1 text-weight-medium q-mb-sm">数据管理</div>
          <div v-if="cacheStats" class="text-body2 text-grey-7 q-mb-md">
            缓存: {{ cacheStats.count }} 项 · {{ formatBytes(cacheStats.size_bytes) }}
          </div>
          <div class="row q-gutter-sm">
            <q-btn
              outline
              color="grey-7"
              label="清除内容缓存"
              icon="cached"
              :loading="clearingCache"
              @click="confirmClearCache"
            />
            <q-btn
              outline
              color="grey-7"
              label="清除搜索历史"
              icon="history"
              :loading="clearingSearch"
              @click="confirmClearSearch"
            />
            <q-btn
              outline
              color="grey-7"
              label="清除浏览历史"
              icon="visibility_off"
              :loading="clearingBrowse"
              @click="confirmClearBrowse"
            />
          </div>
        </q-card-section>
      </q-card>

      <!-- 本地备份 -->
      <q-card flat bordered class="q-mb-md">
        <q-card-section>
          <div class="text-subtitle1 text-weight-medium q-mb-sm">本地备份</div>
          <div class="row q-gutter-sm">
            <q-btn
              outline
              color="primary"
              label="创建备份"
              icon="save_alt"
              :loading="backupLoading"
              @click="handleCreateBackup"
            />
            <q-btn
              outline
              color="primary"
              label="恢复备份"
              icon="restore"
              :loading="restoreLoading"
              @click="handleRestoreBackup"
            />
          </div>
        </q-card-section>
      </q-card>

      <!-- WebDAV 云备份 -->
      <q-card flat bordered class="q-mb-md">
        <q-card-section>
          <div class="text-subtitle1 text-weight-medium q-mb-sm">WebDAV 云备份</div>
          <q-input v-model="settingsStore.webdavUrl" label="服务器地址" dense outlined class="q-mb-sm"
            placeholder="https://dav.jianguoyun.com/dav/" />
          <q-input v-model="settingsStore.webdavUser" label="账户" dense outlined class="q-mb-sm" />
          <q-input v-model="settingsStore.webdavPass" label="应用密码" type="password" dense outlined class="q-mb-sm" />
          <q-input v-model="settingsStore.webdavDir" label="远程目录" dense outlined class="q-mb-md"
            placeholder="/Pholix/backups/" />
          <div class="row q-gutter-sm">
            <q-btn outline color="teal" label="测试连接" icon="wifi" :loading="webdavTesting" @click="handleTestWebdav" />
            <q-btn outline color="primary" label="云端备份" icon="cloud_upload" :loading="webdavBackupLoading" @click="handleWebdavBackup" />
            <q-btn outline color="primary" label="云端恢复" icon="cloud_download" @click="handleWebdavRestore" />
          </div>
        </q-card-section>
      </q-card>

      <!-- 关于 -->
      <q-card flat bordered>
        <q-card-section>
          <div class="text-subtitle1 text-weight-medium q-mb-sm">关于</div>
          <div class="text-body2 text-grey-7">
            <div>Pholix v{{ appVersion }}</div>
            <div class="q-mt-xs">多源内容聚合阅读器 · Vue 3 + Quasar + Tauri</div>
          </div>
        </q-card-section>
      </q-card>
    </div>

    <!-- Clear cache confirm -->
    <q-dialog v-model="showClearCacheDialog" persistent>
      <q-card style="min-width: 320px">
        <q-card-section>
          <div class="text-h6">清除内容缓存</div>
          <div class="q-mt-sm text-body2">确定要清除所有内容缓存吗？</div>
        </q-card-section>
        <q-card-actions align="right">
          <q-btn flat label="取消" color="grey" v-close-popup />
          <q-btn flat label="清除" color="negative" :loading="clearingCache" @click="doClearCache" v-close-popup />
        </q-card-actions>
      </q-card>
    </q-dialog>

    <!-- Clear search history confirm -->
    <q-dialog v-model="showClearSearchDialog" persistent>
      <q-card style="min-width: 320px">
        <q-card-section>
          <div class="text-h6">清除搜索历史</div>
          <div class="q-mt-sm text-body2">确定要清除所有搜索历史吗？</div>
        </q-card-section>
        <q-card-actions align="right">
          <q-btn flat label="取消" color="grey" v-close-popup />
          <q-btn flat label="清除" color="negative" :loading="clearingSearch" @click="doClearSearch" v-close-popup />
        </q-card-actions>
      </q-card>
    </q-dialog>

    <!-- Clear browse history confirm -->
    <q-dialog v-model="showClearBrowseDialog" persistent>
      <q-card style="min-width: 320px">
        <q-card-section>
          <div class="text-h6">清除浏览历史</div>
          <div class="q-mt-sm text-body2">确定要清除所有浏览历史吗？</div>
        </q-card-section>
        <q-card-actions align="right">
          <q-btn flat label="取消" color="grey" v-close-popup />
          <q-btn flat label="清除" color="negative" :loading="clearingBrowse" @click="doClearBrowse" v-close-popup />
        </q-card-actions>
      </q-card>
    </q-dialog>

    <!-- WebDAV restore list dialog -->
    <q-dialog v-model="showWebdavRestoreDialog" persistent>
      <q-card style="min-width: 400px">
        <q-card-section>
          <div class="text-h6">选择备份</div>
        </q-card-section>
        <q-card-section class="q-pt-none">
          <q-list v-if="webdavFiles.length" separator>
            <q-item v-for="f in webdavFiles" :key="f.name" clickable @click="doWebdavRestore(f.name)">
              <q-item-section>
                <q-item-label>{{ f.name }}</q-item-label>
                <q-item-label caption>{{ formatBytes(f.size) }} · {{ f.modified }}</q-item-label>
              </q-item-section>
            </q-item>
          </q-list>
          <div v-else class="text-grey-6 text-center q-pa-md">暂无云端备份</div>
        </q-card-section>
        <q-card-actions align="right">
          <q-btn flat label="取消" color="grey" v-close-popup />
        </q-card-actions>
      </q-card>
    </q-dialog>

    <!-- Restore result dialog -->
    <q-dialog v-model="showRestoreResultDialog" persistent>
      <q-card style="min-width: 320px">
        <q-card-section>
          <div class="text-h6">恢复完成</div>
          <div class="q-mt-sm text-body2">
            已恢复 {{ restoreResult?.restored_rules ?? 0 }} 条规则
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
defineOptions({ name: 'SettingsView' });

import { ref, onMounted } from 'vue';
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

const APP_VERSION = '0.1.0';

const settingsStore = useSettingsStore();
const appVersion = ref(APP_VERSION);

registerPageRefresh(() => loadCacheStats());

const cacheStats = ref<CacheStats | null>(null);
const clearingCache = ref(false);
const clearingSearch = ref(false);
const clearingBrowse = ref(false);
const backupLoading = ref(false);
const restoreLoading = ref(false);

const showClearCacheDialog = ref(false);
const showClearSearchDialog = ref(false);
const showClearBrowseDialog = ref(false);
const showRestoreResultDialog = ref(false);
const restoreResult = ref<RestoreResult | null>(null);

const webdavTesting = ref(false);
const webdavBackupLoading = ref(false);
const showWebdavRestoreDialog = ref(false);
const webdavFiles = ref<RemoteFile[]>([]);

function formatBytes(bytes: number): string {
  if (bytes === 0) return '0 B';
  const k = 1024;
  const sizes = ['B', 'KB', 'MB', 'GB'];
  const i = Math.floor(Math.log(bytes) / Math.log(k));
  return `${parseFloat((bytes / Math.pow(k, i)).toFixed(2))} ${sizes[i]}`;
}

async function loadCacheStats() {
  try {
    cacheStats.value = await getCacheStats();
  } catch {
    cacheStats.value = null;
  }
}

function confirmClearCache() {
  showClearCacheDialog.value = true;
}

function confirmClearSearch() {
  showClearSearchDialog.value = true;
}

function confirmClearBrowse() {
  showClearBrowseDialog.value = true;
}

async function doClearCache() {
  clearingCache.value = true;
  try {
    await clearContentCache();
    await loadCacheStats();
    Notify.create({ type: 'positive', message: '内容缓存已清除' });
  } catch (e) {
    Notify.create({
      type: 'negative',
      message: e instanceof Error ? e.message : '清除失败',
    });
  } finally {
    clearingCache.value = false;
  }
}

async function doClearSearch() {
  clearingSearch.value = true;
  try {
    await clearSearchHistory();
    Notify.create({ type: 'positive', message: '搜索历史已清除' });
  } catch (e) {
    Notify.create({
      type: 'negative',
      message: e instanceof Error ? e.message : '清除失败',
    });
  } finally {
    clearingSearch.value = false;
  }
}

async function doClearBrowse() {
  clearingBrowse.value = true;
  try {
    await clearBrowseHistory();
    Notify.create({ type: 'positive', message: '浏览历史已清除' });
  } catch (e) {
    Notify.create({
      type: 'negative',
      message: e instanceof Error ? e.message : '清除失败',
    });
  } finally {
    clearingBrowse.value = false;
  }
}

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
    Notify.create({
      type: 'negative',
      message: e instanceof Error ? e.message : '创建备份失败',
    });
  } finally {
    backupLoading.value = false;
  }
}

async function handleRestoreBackup() {
  if (restoreLoading.value) return;
  try {
    const path = await open({
      multiple: false,
      filters: [{ name: 'JSON', extensions: ['json'] }],
    });
    if (path === null || Array.isArray(path)) return;
    restoreLoading.value = true;
    const result = await restoreLocalBackup(path);
    restoreResult.value = result;
    showRestoreResultDialog.value = true;
    Notify.create({ type: 'positive', message: `已恢复 ${result.restored_rules} 条规则` });
  } catch (e) {
    Notify.create({
      type: 'negative',
      message: e instanceof Error ? e.message : '恢复备份失败',
    });
  } finally {
    restoreLoading.value = false;
  }
}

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
    Notify.create({ type: 'positive', message: `已恢复 ${result.restored_rules} 条规则` });
  } catch (e) {
    Notify.create({ type: 'negative', message: e instanceof Error ? e.message : '恢复失败' });
  }
}

async function onRefresh(done: () => void) {
  await loadCacheStats();
  done();
}

onMounted(() => {
  loadCacheStats();
});
</script>

<style scoped>
.settings-page {
  max-width: 600px;
  margin: 0 auto;
}
</style>

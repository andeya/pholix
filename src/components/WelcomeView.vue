<template>
  <div class="welcome-view">
    <div class="welcome-content">
      <!-- Logo -->
      <div class="welcome-logo">
        <q-icon name="auto_stories" size="72px" color="primary" />
      </div>
      <h1 class="welcome-title">欢迎使用 Pholix</h1>
      <p class="welcome-subtitle pholix-text-secondary">万能爬虫阅读器 — 视频、小说、漫画、文章、音乐，一个应用全搞定</p>

      <!-- Feature cards -->
      <div class="feature-cards">
        <div class="feature-card">
          <q-icon name="extension" size="36px" color="primary" />
          <div class="feature-title">多格式规则</div>
          <div class="feature-desc pholix-text-secondary">支持 TVBox、Legado 等多种规则格式，一键导入</div>
        </div>
        <div class="feature-card">
          <q-icon name="devices" size="36px" color="secondary" />
          <div class="feature-title">跨平台</div>
          <div class="feature-desc pholix-text-secondary">Windows、macOS、Linux、Android 全平台支持</div>
        </div>
        <div class="feature-card">
          <q-icon name="cloud_sync" size="36px" color="accent" />
          <div class="feature-title">云端同步</div>
          <div class="feature-desc pholix-text-secondary">通过 WebDAV 跨设备同步规则和阅读进度</div>
        </div>
      </div>

      <q-btn
        color="primary"
        label="开始使用"
        icon="arrow_forward"
        size="lg"
        unelevated
        class="welcome-btn"
        @click="completeOnboarding"
      />
    </div>
  </div>
</template>

<script setup lang="ts">
import { useSettingsStore } from '@/stores/settingsStore';
import { useRouter } from 'vue-router';

const settingsStore = useSettingsStore();
const router = useRouter();

function completeOnboarding() {
  settingsStore.onboardingCompleted = true;
  router.replace({ name: 'browse' });
}
</script>

<style scoped>
.welcome-view {
  display: flex;
  align-items: center;
  justify-content: center;
  min-height: 100vh;
  padding: var(--pholix-space-lg);
  background: var(--pholix-bg-primary);
}

.welcome-content {
  text-align: center;
  max-width: 600px;
}

.welcome-logo {
  margin-bottom: var(--pholix-space-lg);
}

.welcome-title {
  font-size: var(--pholix-text-2xl);
  font-weight: 700;
  color: var(--pholix-text-primary);
  margin: 0 0 var(--pholix-space-sm);
}

.welcome-subtitle {
  font-size: var(--pholix-text-md);
  max-width: 480px;
  margin: 0 auto var(--pholix-space-xl);
  line-height: 1.6;
}

.feature-cards {
  display: flex;
  gap: var(--pholix-space-base);
  margin-bottom: var(--pholix-space-xl);
  flex-wrap: wrap;
  justify-content: center;
}

.feature-card {
  flex: 1;
  min-width: 150px;
  max-width: 200px;
  padding: var(--pholix-space-base);
  background: var(--pholix-bg-surface);
  border-radius: var(--pholix-radius-lg);
  box-shadow: var(--pholix-shadow-1);
}

.feature-title {
  font-size: var(--pholix-text-base);
  font-weight: 600;
  color: var(--pholix-text-primary);
  margin: var(--pholix-space-sm) 0 var(--pholix-space-xs);
}

.feature-desc {
  font-size: var(--pholix-text-sm);
  line-height: 1.4;
}

.welcome-btn {
  border-radius: var(--pholix-radius-md);
  min-width: 200px;
}
</style>

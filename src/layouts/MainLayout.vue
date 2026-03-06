<template>
  <q-layout view="lHh Lpr lFf">
    <!-- Header -->
    <q-header elevated class="main-header">
      <q-toolbar>
        <q-btn
          v-if="isSubPage"
          flat dense round icon="arrow_back"
          @click="router.back()"
        />
        <q-toolbar-title class="header-title">
          {{ isSubPage ? subPageTitle : currentPageLabel }}
        </q-toolbar-title>
        <q-btn
          v-if="!isSubPage && route.name === 'browse'"
          flat dense round icon="search"
          @click="openSearch"
        />
        <q-btn
          v-if="!isSubPage && hasPageRefresh"
          flat dense round icon="refresh"
          :loading="pageRefreshing"
          @click="triggerPageRefresh"
        />
        <q-btn
          v-if="showNowPlaying"
          flat dense round icon="play_circle"
          @click="goToNowPlaying"
        >
          <q-tooltip>{{ nowPlaying?.title }} - {{ nowPlaying?.episodeTitle }}</q-tooltip>
        </q-btn>
      </q-toolbar>
    </q-header>

    <!-- Desktop / Tablet Sidebar -->
    <q-drawer
      v-if="showSidebar"
      v-model="drawerOpen"
      show-if-above
      bordered
      :width="drawerWidth"
      :mini="isMiniSidebar && !drawerHovered"
      :mini-width="72"
      class="main-drawer"
      @mouseenter="drawerHovered = true"
      @mouseleave="drawerHovered = false"
    >
      <q-list class="drawer-nav-list">
        <q-item
          v-for="nav in navItems"
          :key="nav.route"
          clickable
          v-ripple
          :to="{ name: nav.route }"
          :active="activeTab === nav.route"
          class="nav-item"
          :class="{ 'nav-item--active': activeTab === nav.route }"
        >
          <q-item-section avatar>
            <q-icon :name="nav.icon" />
          </q-item-section>
          <q-item-section>{{ nav.label }}</q-item-section>
        </q-item>
      </q-list>

      <q-space />

      <!-- Mini player in sidebar (desktop) -->
      <div
        v-if="hasNowPlaying"
        class="mini-player-sidebar"
        @click="goToNowPlaying"
      >
        <q-icon name="play_circle" size="20px" class="q-mr-sm" />
        <div v-if="!isMiniSidebar || drawerHovered" class="mini-player-text line-clamp-1">
          {{ nowPlaying?.title }}
        </div>
      </div>

      <div v-if="!isMiniSidebar || drawerHovered" class="drawer-footer">
        <div class="drawer-logo">Pholix</div>
        <div class="drawer-version">v0.1.0</div>
      </div>
    </q-drawer>

    <!-- Page Content -->
    <q-page-container>
      <router-view v-slot="{ Component, route: viewRoute }">
        <transition :name="transitionName" mode="out-in">
          <keep-alive :max="15" :exclude="['ReaderView', 'DetailView']">
            <component :is="Component" :key="viewRoute.fullPath" />
          </keep-alive>
        </transition>
      </router-view>
    </q-page-container>

    <!-- Mobile Mini Player (above footer) -->
    <div
      v-if="isMobile && hasNowPlaying"
      class="mini-player-mobile"
      @click="goToNowPlaying"
    >
      <q-icon name="play_circle" size="20px" color="primary" class="q-mr-sm" />
      <div class="mini-player-text line-clamp-1">{{ nowPlaying?.title }}</div>
      <q-space />
      <q-icon name="chevron_right" size="20px" class="pholix-text-secondary" />
    </div>

    <!-- Mobile Bottom Tab Bar -->
    <q-footer v-if="isMobile && !isSubPage" class="mobile-footer" elevated>
      <q-tabs
        v-model="activeTab"
        active-color="primary"
        indicator-color="transparent"
        class="mobile-tabs"
      >
        <q-route-tab
          v-for="nav in navItems"
          :key="nav.route"
          :name="nav.route"
          :to="{ name: nav.route }"
          exact
          :icon="nav.icon"
          :label="nav.label"
          class="mobile-tab"
        />
      </q-tabs>
    </q-footer>
  </q-layout>
</template>

<script setup lang="ts">
import { ref, computed, watch } from 'vue';
import { useRoute, useRouter } from 'vue-router';
import { useQuasar } from 'quasar';
import { hasPageRefresh, pageRefreshing, triggerPageRefresh } from '@/composables/usePageRefresh';
import { nowPlaying, hasNowPlaying } from '@/composables/useNowPlaying';
import { dynamicSubPageTitle } from '@/composables/useSubPageTitle';
import { useGlobalSearch } from '@/composables/useGlobalSearch';

const { openSearch } = useGlobalSearch();
const $q = useQuasar();

const route = useRoute();
const router = useRouter();
const drawerOpen = ref(true);
const drawerHovered = ref(false);
const prevRouteDepth = ref(0);

// Responsive breakpoints
const isMobile = computed(() => $q.screen.width < 768);
const isTablet = computed(() => $q.screen.width >= 768 && $q.screen.width < 1200);
const isDesktop = computed(() => $q.screen.width >= 1200);

const showSidebar = computed(() => !isMobile.value);
const isMiniSidebar = computed(() => isTablet.value);
const drawerWidth = computed(() => isDesktop.value ? 220 : 220);

// Navigation items
const mainRouteNames = new Set(['browse', 'bookshelf', 'history', 'rules', 'settings']);
const activeTab = ref('browse');

watch(() => route.name, (name) => {
  if (name && mainRouteNames.has(name as string)) {
    activeTab.value = name as string;
  }
}, { immediate: true });

const navItems = [
  { route: 'browse', icon: 'explore', label: '发现' },
  { route: 'bookshelf', icon: 'collections_bookmark', label: '收藏' },
  { route: 'history', icon: 'history', label: '历史' },
  { route: 'rules', icon: 'code', label: '规则' },
  { route: 'settings', icon: 'settings', label: '设置' },
];

const currentPageLabel = computed(() => {
  const nav = navItems.find(n => n.route === activeTab.value);
  return nav?.label ?? 'Pholix';
});

// Sub-page detection
const subPageMap: Record<string, string> = {
  detail: '详情',
  reader: '阅读',
  'rule-ide': '规则编辑',
};
const isSubPage = computed(() => route.name != null && route.name in subPageMap);
const subPageTitle = computed(() => dynamicSubPageTitle.value || subPageMap[route.name as string] || '');

// Page transition
const transitionName = ref('fade');

watch(() => route.name, (to, from) => {
  const toIsMain = to && mainRouteNames.has(to as string);
  const fromIsMain = from && mainRouteNames.has(from as string);

  if (toIsMain && fromIsMain) {
    transitionName.value = 'fade';
  } else if (!toIsMain && fromIsMain) {
    transitionName.value = 'slide-left';
  } else if (toIsMain && !fromIsMain) {
    transitionName.value = 'slide-right';
  } else {
    transitionName.value = 'fade';
  }
});

// Now playing
const showNowPlaying = computed(() =>
  hasNowPlaying.value && route.name !== 'detail' && route.name !== 'reader'
);

function goToNowPlaying() {
  if (nowPlaying.value) {
    router.push(nowPlaying.value.routePath);
  }
}
</script>

<style scoped>
/* Header */
.main-header {
  background-color: var(--pholix-bg-surface);
  color: var(--pholix-text-primary);
  border-bottom: 1px solid var(--pholix-divider);
}

.main-header :deep(.q-toolbar) {
  min-height: 48px;
}

.header-title {
  font-size: var(--pholix-text-md);
  font-weight: 600;
}

/* Sidebar */
.main-drawer {
  background-color: var(--pholix-bg-secondary);
  border-right: 1px solid var(--pholix-divider);
  display: flex;
  flex-direction: column;
}

.main-drawer :deep(.q-drawer__content) {
  display: flex;
  flex-direction: column;
}

.drawer-nav-list {
  padding: var(--pholix-space-sm) var(--pholix-space-sm);
}

.nav-item {
  border-radius: var(--pholix-radius-md);
  margin-bottom: 2px;
  min-height: 44px;
  color: var(--pholix-text-secondary);
  transition: background-color 0.15s ease, color 0.15s ease;
}

.nav-item:hover {
  background-color: var(--pholix-bg-surface);
}

.nav-item--active {
  background-color: var(--q-primary);
  color: #ffffff;
}

.nav-item--active :deep(.q-icon) {
  color: #ffffff;
}

.nav-item--active:hover {
  background-color: var(--q-primary);
}

.mini-player-sidebar {
  display: flex;
  align-items: center;
  padding: var(--pholix-space-sm) var(--pholix-space-base);
  margin: 0 var(--pholix-space-sm);
  border-radius: var(--pholix-radius-md);
  cursor: pointer;
  color: var(--pholix-text-secondary);
  transition: background-color 0.15s ease;
}

.mini-player-sidebar:hover {
  background-color: var(--pholix-bg-surface);
}

.mini-player-text {
  font-size: var(--pholix-text-sm);
  flex: 1;
  min-width: 0;
}

.drawer-footer {
  padding: var(--pholix-space-base);
  border-top: 1px solid var(--pholix-divider);
  text-align: center;
}

.drawer-logo {
  font-size: var(--pholix-text-md);
  font-weight: 700;
  color: var(--pholix-text-primary);
  letter-spacing: 0.5px;
}

.drawer-version {
  font-size: var(--pholix-text-xs);
  color: var(--pholix-text-disabled);
  margin-top: 2px;
}

/* Mobile Footer */
.mobile-footer {
  background-color: var(--pholix-bg-surface);
  border-top: 1px solid var(--pholix-divider);
}

.mobile-tabs {
  height: 56px;
}

.mobile-tab {
  font-size: var(--pholix-text-xs);
  text-transform: none;
}

.mobile-tab :deep(.q-tab__icon) {
  font-size: 22px;
}

/* Mobile Mini Player */
.mini-player-mobile {
  display: flex;
  align-items: center;
  padding: var(--pholix-space-sm) var(--pholix-space-base);
  background-color: var(--pholix-bg-surface);
  border-top: 1px solid var(--pholix-divider);
  cursor: pointer;
}

.mini-player-mobile:hover {
  background-color: var(--pholix-bg-secondary);
}

/* Page transitions */
.fade-enter-active,
.fade-leave-active {
  transition: opacity 0.2s ease;
}

.fade-enter-from,
.fade-leave-to {
  opacity: 0;
}

.slide-left-enter-active,
.slide-left-leave-active,
.slide-right-enter-active,
.slide-right-leave-active {
  transition: transform 0.3s ease, opacity 0.3s ease;
}

.slide-left-enter-from {
  transform: translateX(30px);
  opacity: 0;
}

.slide-left-leave-to {
  transform: translateX(-30px);
  opacity: 0;
}

.slide-right-enter-from {
  transform: translateX(-30px);
  opacity: 0;
}

.slide-right-leave-to {
  transform: translateX(30px);
  opacity: 0;
}
</style>

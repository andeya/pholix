<template>
  <q-layout view="lHh Lpr lFf">
    <q-header elevated class="bg-primary text-white">
      <q-toolbar>
        <q-btn
          v-if="$q.platform.is.desktop && isSubPage"
          flat dense round icon="arrow_back"
          @click="router.back()"
        />
        <q-btn
          v-else-if="$q.platform.is.desktop"
          flat dense round icon="menu"
          @click="toggleDrawer"
        />
        <q-toolbar-title>{{ isSubPage ? subPageTitle : 'Pholix' }}</q-toolbar-title>
        <q-btn
          v-if="!isSubPage && route.name === 'browse'"
          flat dense round icon="search"
          @click="openSearch"
        />
        <q-btn
          v-if="$q.platform.is.desktop && !isSubPage && hasPageRefresh"
          flat dense round icon="refresh"
          :loading="pageRefreshing"
          @click="triggerPageRefresh"
        />
        <q-btn
          v-if="showNowPlaying"
          flat dense round icon="ondemand_video"
          @click="goToNowPlaying"
        >
          <q-tooltip>{{ nowPlaying?.title }} - {{ nowPlaying?.episodeTitle }}</q-tooltip>
        </q-btn>
      </q-toolbar>
    </q-header>

    <q-drawer
      v-if="$q.platform.is.desktop"
      v-model="drawerOpen"
      show-if-above
      bordered
      :width="220"
    >
      <q-list>
        <q-item v-for="nav in navItems" :key="nav.route" clickable v-ripple :to="{ name: nav.route }" :active="activeTab === nav.route" active-class="text-primary">
          <q-item-section avatar>
            <q-icon :name="nav.icon" />
          </q-item-section>
          <q-item-section>{{ nav.label }}</q-item-section>
        </q-item>
      </q-list>
    </q-drawer>

    <q-page-container>
      <router-view v-slot="{ Component, route }">
        <keep-alive :max="15" :exclude="['ReaderView', 'DetailView']">
          <component :is="Component" :key="route.fullPath" />
        </keep-alive>
      </router-view>
    </q-page-container>

    <q-footer v-if="!$q.platform.is.desktop" elevated class="bg-white text-grey-8">
      <q-tabs v-model="activeTab" active-color="primary" indicator-color="primary" narrow-indicator>
        <q-route-tab v-for="nav in navItems" :key="nav.route" :name="nav.route" :to="{ name: nav.route }" exact :icon="nav.icon" :label="nav.label" />
      </q-tabs>
    </q-footer>
  </q-layout>
</template>

<script setup lang="ts">
import { ref, computed, watch } from 'vue';
import { useRoute, useRouter } from 'vue-router';
import { hasPageRefresh, pageRefreshing, triggerPageRefresh } from '@/composables/usePageRefresh';
import { nowPlaying, hasNowPlaying } from '@/composables/useNowPlaying';
import { dynamicSubPageTitle } from '@/composables/useSubPageTitle';
import { useGlobalSearch } from '@/composables/useGlobalSearch';

const { openSearch } = useGlobalSearch();

const route = useRoute();
const router = useRouter();
const drawerOpen = ref(true);

const mainRouteNames = new Set(['browse', 'bookshelf', 'history', 'rules', 'settings']);
const activeTab = ref('browse');
watch(() => route.name, (name) => {
  if (name && mainRouteNames.has(name as string)) {
    activeTab.value = name as string;
  }
}, { immediate: true });

const subPageMap: Record<string, string> = {
  detail: '详情',
  reader: '阅读',
  'rule-ide': '规则编辑',
};
const isSubPage = computed(() => route.name != null && route.name in subPageMap);
const subPageTitle = computed(() => dynamicSubPageTitle.value || subPageMap[route.name as string] || '');

const navItems = [
  { route: 'browse', icon: 'explore', label: '发现' },
  { route: 'bookshelf', icon: 'collections_bookmark', label: '收藏' },
  { route: 'history', icon: 'history', label: '历史' },
  { route: 'rules', icon: 'extension', label: '规则' },
  { route: 'settings', icon: 'settings', label: '设置' },
];

const showNowPlaying = computed(() =>
  hasNowPlaying.value && route.name !== 'detail'
);

function goToNowPlaying() {
  if (nowPlaying.value) {
    router.push(nowPlaying.value.routePath);
  }
}

function toggleDrawer() {
  drawerOpen.value = !drawerOpen.value;
}
</script>

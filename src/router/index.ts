import { createRouter, createWebHistory } from 'vue-router';

const router = createRouter({
  history: createWebHistory(),
  routes: [
    {
      path: '/',
      component: () => import('@/layouts/MainLayout.vue'),
      children: [
        { path: '', name: 'browse', component: () => import('@/pages/BrowseView.vue') },
        { path: 'search', name: 'search', component: () => import('@/pages/SearchView.vue') },
        { path: 'bookshelf', name: 'bookshelf', component: () => import('@/pages/BookshelfView.vue') },
        { path: 'history', name: 'history', component: () => import('@/pages/HistoryView.vue') },
        { path: 'settings', name: 'settings', component: () => import('@/pages/SettingsView.vue') },
        { path: 'rules', name: 'rules', component: () => import('@/pages/RuleListView.vue') },
        { path: 'rule-ide/:id?', name: 'rule-ide', component: () => import('@/pages/RuleIDEView.vue') },
        { path: 'detail/:sourceId/:url', name: 'detail', component: () => import('@/pages/DetailView.vue') },
        { path: 'reader/:type/:sourceId/:url', name: 'reader', component: () => import('@/pages/ReaderView.vue') },
      ],
    },
  ],
});

export default router;

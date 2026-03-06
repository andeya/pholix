import { createApp } from 'vue';
import { createPinia } from 'pinia';
import { Quasar, Dark, Notify, Dialog, Loading, BottomSheet } from 'quasar';
import iconSet from 'quasar/icon-set/material-icons';
import '@quasar/extras/material-icons/material-icons.css';
import 'quasar/dist/quasar.css';
import './styles/tokens.scss';
import './styles/components.scss';

import App from './App.vue';
import router from './router';

const app = createApp(App);

app.use(createPinia());
app.use(router);
app.use(Quasar, {
  plugins: { Dark, Notify, Dialog, Loading, BottomSheet },
  iconSet,
  config: {
    dark: 'auto',
    notify: {
      position: 'top',
      timeout: 3000,
    },
  },
});

app.config.errorHandler = (err, _instance, info) => {
  console.error('[Global Error]', info, err);
  Notify.create({
    type: 'negative',
    message: err instanceof Error ? err.message : String(err),
    caption: info,
  });
};

app.mount('#app');

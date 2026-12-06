import { createApp } from 'vue';
import { Button, Checkbox, Dialog, Drawer, Input, Progress, Select, Switch, Tag } from 'tdesign-vue-next';
import 'tdesign-vue-next/es/style/index.css';
import 'tdesign-vue-next/es/button/style/index.css';
import 'tdesign-vue-next/es/checkbox/style/index.css';
import 'tdesign-vue-next/es/dialog/style/index.css';
import 'tdesign-vue-next/es/drawer/style/index.css';
import 'tdesign-vue-next/es/input/style/index.css';
import 'tdesign-vue-next/es/loading/style/index.css';
import 'tdesign-vue-next/es/message/style/index.css';
import 'tdesign-vue-next/es/popup/style/index.css';
import 'tdesign-vue-next/es/progress/style/index.css';
import 'tdesign-vue-next/es/select/style/index.css';
import 'tdesign-vue-next/es/switch/style/index.css';
import 'tdesign-vue-next/es/tag/style/index.css';
import App from './App.vue';
import './styles/main.css';

document.addEventListener('contextmenu', (event) => event.preventDefault());

const app = createApp(App);
[Button, Checkbox, Dialog, Drawer, Input, Progress, Select, Switch, Tag].forEach((component) => {
  app.use(component);
});
app.mount('#app');

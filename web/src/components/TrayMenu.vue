<script setup lang="ts">
import { onMounted, onUnmounted } from 'vue';
import { DesktopIcon, PoweroffIcon } from 'tdesign-icons-vue-next';
import { api } from '@/api/bridge';

let busy = false;
let shownAt = 0;

function hide() {
  if (busy) return;
  void api.trayHide().catch(() => undefined);
}

function onBlur() {
  // 托盘菜单刚显示时 WebView 可能立即触发一次 blur，忽略这次事件，避免菜单一闪而过。
  if (Date.now() - shownAt < 400) return;
  hide();
}

async function showMain() {
  if (busy) return;
  busy = true;
  try {
    await api.trayShowMain();
  } catch {
    await api.trayHide().catch(() => undefined);
  } finally {
    busy = false;
  }
}

async function quit() {
  if (busy) return;
  busy = true;
  try {
    await api.trayQuit();
  } catch {
    busy = false;
  }
}

function onKeydown(event: KeyboardEvent) {
  if (event.key === 'Escape') hide();
}

onMounted(() => {
  shownAt = Date.now();
  document.body.classList.add('tray-mode');
  window.addEventListener('blur', onBlur);
  window.addEventListener('keydown', onKeydown);
});

onUnmounted(() => {
  document.body.classList.remove('tray-mode');
  window.removeEventListener('blur', onBlur);
  window.removeEventListener('keydown', onKeydown);
});
</script>

<template>
  <div class="tray-pop" @contextmenu.prevent>
    <button type="button" class="tray-action" @click="showMain">
      <DesktopIcon class="tray-icon" />
      <span>显示主界面</span>
    </button>
    <div class="tray-sep"></div>
    <button type="button" class="tray-action danger" @click="quit">
      <PoweroffIcon class="tray-icon" />
      <span>退出程序</span>
    </button>
  </div>
</template>

<style scoped>
.tray-pop {
  position: fixed;
  top: 4px;
  left: 4px;
  width: 130px;
  height: 108px;
  margin: 0;
  box-sizing: border-box;
  padding: 5px;
  display: flex;
  flex-direction: column;
  border: 1px solid #e4e8f0;
  border-radius: 12px;
  background: #fff;
  overflow: hidden;
  user-select: none;
}

.tray-action {
  width: 100%;
  height: 44px;
  flex: none;
  display: flex;
  align-items: center;
  gap: 10px;
  padding: 0 12px;
  border: none;
  border-radius: 8px;
  background: transparent;
  color: #1f2329;
  font-family: inherit;
  font-size: 13px;
  text-align: left;
  cursor: pointer;
  transition: background 0.15s, color 0.15s;
}

.tray-action:hover {
  background: #f2f5ff;
  color: #1d39c4;
}

.tray-action:active {
  background: #e8eeff;
}

.tray-icon {
  font-size: 17px;
  color: #2f54eb;
}

.tray-action.danger {
  color: #d54941;
}

.tray-action.danger:hover {
  background: #fff1f0;
  color: #c9352d;
}

.tray-action.danger .tray-icon {
  color: #e34d59;
}

.tray-sep {
  height: 1px;
  margin: 3px 8px;
  flex: none;
  background: #f0f2f5;
}
</style>

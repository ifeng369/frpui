<script setup lang="ts">
import { ChevronRightIcon, CloseIcon, MinusIcon, NotificationIcon } from 'tdesign-icons-vue-next';
import { getCurrentWindow } from '@tauri-apps/api/window';
import { api, isTauri, notify } from '@/api/bridge';

async function onDragStart(event: MouseEvent) {
  if (event.button !== 0) return;
  if (isTauri) {
    try {
      await getCurrentWindow().startDragging();
      return;
    } catch {
      // fall through to the bridge command
    }
  }
  notify('window.startDrag');
}

function minimize() {
  void api.windowMinimize();
}

function close() {
  void api.windowClose();
}
</script>

<template>
  <header class="titlebar" data-tauri-drag-region @mousedown.left="onDragStart" @dblclick.prevent>
    <div class="titlebar-left" data-tauri-drag-region>
      <NotificationIcon class="bell" />
      <span class="welcome">欢迎使用FrpUI客户端</span>
      <ChevronRightIcon class="chev" />
    </div>

    <div class="window-controls" @mousedown.stop @dblclick.stop>
      <button class="win-btn" title="最小化" type="button" @click="minimize">
        <MinusIcon />
      </button>
      <button class="win-btn close" title="关闭" type="button" @click="close">
        <CloseIcon />
      </button>
    </div>
  </header>
</template>

<style scoped>
.titlebar {
  height: 50px;
  flex: none;
  display: flex;
  align-items: center;
  justify-content: space-between;
  padding: 0 12px 0 18px;
  border-bottom: 1px solid #f0f2f5;
  background: #fff;
  user-select: none;
}

.titlebar-left {
  display: flex;
  align-items: center;
  gap: 7px;
  font-size: 13px;
  color: var(--text-1);
}

.bell {
  color: var(--brand);
  font-size: 16px;
}

.chev {
  color: #9db4ff;
  font-size: 14px;
}

.window-controls {
  display: flex;
  align-items: center;
  gap: 6px;
}

.win-btn {
  width: 30px;
  height: 30px;
  padding: 0;
  display: grid;
  place-items: center;
  border: none;
  border-radius: 50%;
  background: #f2f5fb;
  color: var(--brand);
  font-size: 14px;
  cursor: pointer;
  transition: background 0.15s, color 0.15s, transform 0.15s;
}

.win-btn:hover {
  background: #e4ebff;
  color: var(--brand-strong);
}

.win-btn:active {
  transform: scale(0.94);
}

.win-btn.close:hover {
  background: #ffecec;
  color: #e34d59;
}
</style>

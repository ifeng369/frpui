<script setup lang="ts">
import { state, setMode } from '@/stores/app';

function pick(mode: 'frpc' | 'frps') {
  setMode(mode);
}
</script>

<template>
  <div class="mode-tabs">
    <button class="mode-tab" :class="{ active: state.mode === 'frpc' }" @click="pick('frpc')">
      <span class="dot" :class="{ on: state.frpc.running }"></span>
      客户端 frpc
    </button>
    <button class="mode-tab" :class="{ active: state.mode === 'frps' }" @click="pick('frps')">
      <span class="dot" :class="{ on: state.frpsState.running }"></span>
      服务端 frps
    </button>
  </div>
</template>

<style scoped>
.mode-tabs {
  display: inline-flex;
  gap: 6px;
  padding: 4px;
  background: #f2f4f8;
  border-radius: 10px;
  margin-bottom: 14px;
}
.mode-tab {
  display: inline-flex;
  align-items: center;
  gap: 7px;
  border: 0;
  background: transparent;
  color: #4e5969;
  font-size: 13px;
  padding: 7px 16px;
  border-radius: 8px;
  cursor: pointer;
}
.mode-tab.active {
  background: #fff;
  color: #2f54eb;
  font-weight: 600;
  box-shadow: 0 1px 4px rgba(31, 45, 61, 0.1);
}
.dot {
  width: 7px;
  height: 7px;
  border-radius: 50%;
  background: #c5cad3;
}
.dot.on {
  background: #00a870;
}
</style>

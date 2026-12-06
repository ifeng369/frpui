<script setup lang="ts">
import { nextTick, onBeforeUnmount, ref, watch } from 'vue';
import { DeleteIcon, FolderIcon, TimeIcon } from 'tdesign-icons-vue-next';
import { api } from '@/api/bridge';
import { clearLogs, copyText, loadLogs, state } from '@/stores/app';

const bodyRef = ref<HTMLDivElement | null>(null);
const stick = ref(true);
let pollTimer: number | null = null;

function close() {
  state.logOpen = false;
}

function scrollToBottom() {
  const el = bodyRef.value;
  if (!el || !stick.value) return;
  el.scrollTop = el.scrollHeight;
}

function onScroll() {
  const el = bodyRef.value;
  if (!el) return;
  stick.value = el.scrollHeight - el.scrollTop - el.clientHeight < 28;
}

async function openLogFolder() {
  try {
    await api.openLogs();
  } catch {
    /* ignore */
  }
}

function copyPath() {
  if (state.logsPath) void copyText(state.logsPath, '日志路径已复制');
}

function startPolling() {
  stopPolling();
  pollTimer = window.setInterval(() => {
    void loadLogs(600).then(() => nextTick(scrollToBottom));
  }, 3000);
}

function stopPolling() {
  if (pollTimer !== null) {
    window.clearInterval(pollTimer);
    pollTimer = null;
  }
}

watch(
  () => state.logOpen,
  async (open) => {
    if (open) {
      stick.value = true;
      await loadLogs(600);
      await nextTick();
      scrollToBottom();
      startPolling();
    } else {
      stopPolling();
    }
  }
);

watch(
  () => state.logs.length,
  async () => {
    await nextTick();
    scrollToBottom();
  }
);

onBeforeUnmount(stopPolling);

function levelClass(level: string) {
  if (level === 'E') return 'lv-e';
  if (level === 'W') return 'lv-w';
  if (level === 'D') return 'lv-d';
  return 'lv-i';
}
</script>

<template>
  <t-drawer
    class="log-drawer"
    :visible="state.logOpen"
    size="760px"
    :footer="false"
    :header="false"
    @close="close"
    @update:visible="(value: boolean) => !value && close()"
  >
    <div class="log-layout">
      <div class="log-head">
        <div class="log-title">
          <span class="log-title-icon"><TimeIcon /></span>
          <div>
            <div class="log-title-text">运行日志</div>
            <div class="log-title-sub">{{ state.logTarget }} 实时输出</div>
          </div>
        </div>
        <div class="log-actions">
          <t-button variant="text" theme="primary" size="small" @click="openLogFolder">
            <template #icon><FolderIcon /></template>
            打开目录
          </t-button>
          <t-button variant="text" theme="danger" size="small" @click="clearLogs">
            <template #icon><DeleteIcon /></template>
            清空
          </t-button>
          <button class="log-close" type="button" title="关闭" @click="close">×</button>
        </div>
      </div>

      <div class="log-toolbar">
        <span>共 {{ state.logs.length }} 行</span>
        <label class="stick">
          <t-switch v-model="stick" size="small" />
          自动滚动
        </label>
      </div>

      <div ref="bodyRef" class="log-body" @scroll="onScroll">
        <div v-if="!state.logs.length" class="log-empty">
          暂无日志，启动 {{ state.logTarget }} 后这里会显示运行输出。
        </div>
        <div v-for="(line, index) in state.logs" :key="index" class="log-line" :class="levelClass(line.level)">
          <span class="log-time">{{ line.time }}</span>
          <span class="log-level">{{ line.level }}</span>
          <span class="log-msg">{{ line.message }}</span>
        </div>
      </div>

      <div class="log-foot">
        <span class="log-path" :title="state.logsPath">{{ state.logsPath || '日志文件未创建' }}</span>
        <t-button variant="text" theme="primary" size="small" @click="copyPath">复制路径</t-button>
      </div>
    </div>
  </t-drawer>
</template>

<style scoped>
.log-layout {
  display: flex;
  flex-direction: column;
  height: 100%;
  min-height: 0;
}

.log-head {
  display: flex;
  align-items: center;
  justify-content: space-between;
  padding: 18px 20px 12px;
  border-bottom: 1px solid #f0f2f5;
}

.log-title {
  display: flex;
  align-items: center;
  gap: 11px;
}

.log-title-icon {
  width: 34px;
  height: 34px;
  display: grid;
  place-items: center;
  border-radius: 10px;
  background: var(--brand-soft);
  color: var(--brand);
  font-size: 18px;
}

.log-title-text {
  font-size: 15px;
  font-weight: 600;
  color: var(--text-1);
}

.log-title-sub {
  margin-top: 2px;
  font-size: 11.5px;
  color: var(--text-3);
}

.log-actions {
  display: flex;
  align-items: center;
  gap: 2px;
}

.log-close {
  width: 30px;
  height: 30px;
  margin-left: 6px;
  border: none;
  border-radius: 50%;
  background: #f2f5fb;
  color: var(--brand);
  font-size: 19px;
  line-height: 1;
  cursor: pointer;
}

.log-close:hover {
  background: #ffecec;
  color: #e34d59;
}

.log-toolbar {
  display: flex;
  align-items: center;
  justify-content: space-between;
  padding: 10px 20px;
  color: var(--text-3);
  font-size: 12px;
}

.stick {
  display: inline-flex;
  align-items: center;
  gap: 7px;
  color: var(--text-2);
  font-size: 12px;
}

.log-body {
  flex: 1;
  min-height: 0;
  overflow-y: auto;
  margin: 0 20px;
  padding: 10px 14px;
  border-radius: 10px;
  background: #0f172a;
  font-family: 'Cascadia Mono', 'Consolas', 'Courier New', monospace;
  font-size: 12px;
  line-height: 1.8;
}

.log-line {
  display: flex;
  gap: 10px;
  white-space: pre-wrap;
  word-break: break-all;
  color: #cbd5e1;
}

.log-time {
  flex: none;
  color: #64748b;
}

.log-level {
  flex: none;
  width: 14px;
  font-weight: 700;
}

.lv-i .log-level {
  color: #7d9bff;
}

.lv-w .log-level,
.lv-w .log-msg {
  color: #f5b942;
}

.lv-e .log-level,
.lv-e .log-msg {
  color: #ff7b7b;
}

.lv-d {
  color: #7d8aa0;
}

.log-msg {
  flex: 1;
}

.log-empty {
  padding: 48px 0;
  text-align: center;
  color: #64748b;
}

.log-foot {
  display: flex;
  align-items: center;
  justify-content: space-between;
  gap: 12px;
  padding: 10px 20px 14px;
}

.log-path {
  flex: 1;
  overflow: hidden;
  color: var(--text-3);
  font-size: 11.5px;
  text-overflow: ellipsis;
  white-space: nowrap;
}
</style>

<style>
.log-drawer .t-drawer__body {
  padding: 0 !important;
  height: 100%;
}

.log-drawer .t-drawer__content {
  height: 100%;
}

.log-drawer .t-drawer__header {
  display: none;
}
</style>

<script setup lang="ts">
import { computed, ref } from 'vue';
import { DialogPlugin, MessagePlugin } from 'tdesign-vue-next';
import {
  AddIcon,
  CopyIcon,
  DeleteIcon,
  EditIcon,
  LinkIcon,
  PlayCircleIcon,
  SettingIcon,
  StopCircleIcon,
  TimeIcon
} from 'tdesign-icons-vue-next';
import ProxyDialog from '@/components/ProxyDialog.vue';
import { api } from '@/api/bridge';
import {
  copyText,
  openLogs,
  restartFrpc,
  startFrpc,
  state,
  stopFrpc,
  toggleProxy,
  updateProxies
} from '@/stores/app';
import type { ProxyConfig } from '@/types';
import { errorMessage } from '@/utils/format';

const dialogVisible = ref(false);
const editingProxy = ref<ProxyConfig | null>(null);
const nameChecking = ref(false);

function openNew() {
  editingProxy.value = null;
  dialogVisible.value = true;
}

function openEdit(proxy: ProxyConfig) {
  editingProxy.value = {
    ...proxy,
    customDomains: [...proxy.customDomains]
  };
  dialogVisible.value = true;
}

async function handleSaveProxy(payload: ProxyConfig): Promise<boolean> {
  const current = state.proxies.find((p) => p.id === payload.id);
  const nameChanged = !current || current.name.toLowerCase() !== payload.name.trim().toLowerCase();
  if (nameChanged) {
    nameChecking.value = true;
    try {
      const check = await api.checkProxyName({
        name: payload.name.trim(),
        serverAddr: payload.serverAddr,
        serverPort: payload.serverPort,
        token: payload.token
      });
      if (check.exists) {
        MessagePlugin.warning({ content: `服务端已存在代理名称「${payload.name.trim()}」，请更换名称`, duration: 5000 });
        return false;
      }
    } catch (error) {
      MessagePlugin.warning({ content: `无法检查服务端代理名称：${errorMessage(error)}`, duration: 5000 });
      return false;
    } finally {
      nameChecking.value = false;
    }
  }

  const exists = state.proxies.some((p) => p.id === payload.id);
  const next = exists
    ? state.proxies.map((p) => (p.id === payload.id ? payload : p))
    : [...state.proxies, payload];

  const ok = await updateProxies(next, {
    restart: true,
    toast: exists ? '代理已更新' : '代理已创建'
  });

  if (ok) dialogVisible.value = false;
  return ok;
}

function removeProxy(proxy: ProxyConfig) {
  const dialog = DialogPlugin.confirm({
    header: '删除代理',
    body: `确定要删除代理「${proxy.name}」吗？删除后 frpc 将自动重启。`,
    theme: 'warning',
    confirmBtn: '删除',
    cancelBtn: '取消',
    onConfirm: async () => {
      dialog.destroy();
      await updateProxies(
        state.proxies.filter((p) => p.id !== proxy.id),
        { restart: true, toast: '代理已删除' }
      );
    },
    onClose: () => dialog.destroy(),
    onCancel: () => dialog.destroy()
  });
}

function confirmStopFrpc() {
  const dialog = DialogPlugin.confirm({
    header: '停止 frpc',
    body: '停止后所有内网穿透代理都会中断，确定要停止吗？',
    theme: 'warning',
    confirmBtn: '停止',
    cancelBtn: '取消',
    placement: 'center',
    onConfirm: async () => {
      dialog.destroy();
      await stopFrpc();
    },
    onClose: () => dialog.destroy(),
    onCancel: () => dialog.destroy()
  });
}

function proxyOnline(proxy: ProxyConfig) {
  return proxy.enabled && !!state.frpc.connections?.[`${proxy.serverAddr}:${proxy.serverPort}`];
}

function typeClass(type: string) {
  return `type-${type}`;
}

function typeLabel(type: string) {
  return type.toUpperCase();
}

function localAddress(proxy: ProxyConfig) {
  return `${proxy.localIp}:${proxy.localPort}`;
}

function remoteAddress(proxy: ProxyConfig) {
  const actual = state.frpc.remoteAddrs?.[proxy.name];
  if (actual && (proxy.type === 'http' || proxy.type === 'https')) {
    return actual.replace(/:\d+$/, '');
  }
  if (actual && (proxy.type === 'tcp' || proxy.type === 'udp')) {
    return actual;
  }

  if (proxy.type === 'tcp' || proxy.type === 'udp') {
    if (!proxy.remotePort) return '未设置远程端口';
    return proxy.serverAddr ? `${proxy.serverAddr}:${proxy.remotePort}` : `远程端口 ${proxy.remotePort}`;
  }

  if (proxy.type === 'http' || proxy.type === 'https') {
    if (proxy.customDomains.length) return proxy.customDomains.join(', ');
    if (proxy.subdomain) return `${proxy.subdomain}.<子域名主机>`;
    return '未设置访问域名';
  }

  return proxy.secretKey ? '密钥访问' : '未设置密钥';
}

function remoteMuted(proxy: ProxyConfig) {
  if (proxy.type === 'tcp' || proxy.type === 'udp') return !proxy.remotePort;
  if (proxy.type === 'http' || proxy.type === 'https')
    return proxy.customDomains.length === 0 && !proxy.subdomain;
  return !proxy.secretKey;
}

function proxyEnabledLabel(proxy: ProxyConfig) {
  return proxy.enabled ? '停用' : '启用';
}

function isWebProxy(proxy: ProxyConfig) {
  return proxy.type === 'http' || proxy.type === 'https';
}

function remoteUrl(proxy: ProxyConfig) {
  if (!isWebProxy(proxy) || remoteMuted(proxy)) return '';
  return `${proxy.type}://${remoteAddress(proxy)}`;
}

function openRemote(proxy: ProxyConfig) {
  const url = remoteUrl(proxy);
  if (url) void api.openExternal(url);
}

const hasInstalled = computed(() => state.installed.length > 0);
const runtimeVersion = computed(() => state.frpc.version ?? state.activeVersion ?? '');
</script>

<template>
  <section class="tunnel-view">
    <div v-if="state.initError" class="init-error">
      初始化失败：{{ state.initError }}
    </div>

    <div class="card frps-card">
      <div class="card-head">
        <div class="card-title">frpc服务</div>
        <div class="head-actions">
          <span class="runtime" :class="{ on: state.frpc.running }">
            <span class="runtime-dot"></span>
            {{ state.frpc.running ? '运行中' : '未运行' }}
            <span v-if="state.frpc.running && runtimeVersion" class="runtime-ver">v{{ runtimeVersion }}</span>
          </span>
          <t-button
            v-if="state.frpc.running && state.frpc.dirty"
            variant="text"
            theme="warning"
            size="small"
            @click="restartFrpc"
          >
            重启生效
          </t-button>
          <t-button variant="text" theme="primary" size="small" @click="openLogs('frpc')">
            <template #icon><TimeIcon /></template>
            日志
          </t-button>
          <t-button
            v-if="!state.frpc.running"
            theme="primary"
            size="small"
            :loading="state.busy.start"
            @click="startFrpc"
          >
            <template #icon><PlayCircleIcon /></template>
            启动
          </t-button>
          <template v-else>
            <t-button
              variant="outline"
              size="small"
              :loading="state.busy.restart"
              @click="restartFrpc"
            >
              重启
            </t-button>
            <t-button
              theme="danger"
              variant="outline"
              size="small"
              :loading="state.busy.stop"
              @click="confirmStopFrpc"
            >
              <template #icon><StopCircleIcon /></template>
              停止
            </t-button>
          </template>
        </div>
      </div>

      <div v-if="!hasInstalled" class="install-hint">
        <span>尚未安装 frpc 核心，点击「启动」会自动下载并安装最新版本。</span>
        <t-button variant="text" theme="primary" size="small" @click="state.page = 'settings'">
          <template #icon><SettingIcon /></template>
          版本管理
        </t-button>
      </div>
    </div>

    <div class="card proxies-card">
      <div class="card-head">
        <div class="card-title">
          代理通道
          <span v-if="state.proxies.length" class="count">{{ state.proxies.length }}</span>
        </div>
        <t-button theme="primary" size="small" class="new-proxy" @click="openNew">
          <template #icon><AddIcon /></template>
          新建代理
        </t-button>
      </div>

      <div v-if="state.proxies.length" class="proxy-list">
        <div v-for="proxy in state.proxies" :key="proxy.id" class="proxy-row" :class="{ disabled: !proxy.enabled }">
          <div class="type-badge" :class="typeClass(proxy.type)">{{ typeLabel(proxy.type) }}</div>
          <div class="proxy-name" :title="proxy.name">
            <span class="name-label">代理名称</span>
            <span class="proxy-name-text">{{ proxy.name }}</span>
          </div>
          <div class="proxy-server-block" :title="`${proxy.serverAddr}:${proxy.serverPort}`">
            <span class="server-label">服务地址</span>
            <span class="proxy-server">{{ proxy.serverAddr }}:{{ proxy.serverPort }}</span>
          </div>

          <div class="addr-block local">
            <div class="addr-label">本地地址</div>
            <div class="addr-value">
              <span class="addr-text">{{ localAddress(proxy) }}</span>
              <button class="copy-btn" type="button" title="复制本地地址" @click="copyText(localAddress(proxy))">
                <CopyIcon />
              </button>
            </div>
          </div>

          <div class="addr-block remote">
            <div class="addr-label">远程地址</div>
            <div class="addr-value">
              <a
                v-if="isWebProxy(proxy) && !remoteMuted(proxy)"
                class="addr-text addr-link"
                :href="remoteUrl(proxy)"
                :title="remoteUrl(proxy)"
                @click.prevent="openRemote(proxy)"
              >{{ remoteAddress(proxy) }}</a>
              <span v-else class="addr-text" :class="{ muted: remoteMuted(proxy) }">{{ remoteAddress(proxy) }}</span>
              <button
                v-if="!remoteMuted(proxy)"
                class="copy-btn"
                type="button"
                title="复制远程地址"
                @click="copyText(remoteAddress(proxy))"
              >
                <CopyIcon />
              </button>
            </div>
          </div>

          <div class="proxy-actions">
            <t-tag
              class="status-tag"
              size="small"
              variant="light"
              :theme="proxyOnline(proxy) ? 'success' : 'default'"
            >
              {{ proxyOnline(proxy) ? '在线' : '离线' }}
            </t-tag>
            <t-switch
              size="small"
              :value="proxy.enabled"
              :title="proxyEnabledLabel(proxy)"
              @change="(value: any) => toggleProxy(proxy, !!value)"
            />
            <button class="icon-btn" type="button" title="编辑代理" @click="openEdit(proxy)">
              <EditIcon />
            </button>
            <button class="icon-btn danger" type="button" title="删除代理" @click="removeProxy(proxy)">
              <DeleteIcon />
            </button>
          </div>
        </div>
      </div>

      <div v-else class="empty-state">
        <div class="empty-icon"><LinkIcon /></div>
        <div class="empty-title">还没有代理通道</div>
        <div class="empty-desc">创建一条 TCP、HTTP 或其他类型的通道，把内网服务映射到公网。</div>
        <t-button theme="primary" variant="outline" @click="openNew">新建第一个代理</t-button>
      </div>
    </div>

    <ProxyDialog
      v-model:visible="dialogVisible"
      :proxy="editingProxy"
      :saving="state.busy.save || nameChecking"
      :used-names="state.proxies.filter((p) => p.id !== editingProxy?.id).map((p) => p.name)"
      @save="handleSaveProxy"
    />
  </section>
</template>

<style scoped>
.tunnel-view {
  display: flex;
  flex-direction: column;
  gap: 14px;
  min-height: 100%;
}

.init-error {
  padding: 10px 14px;
  border-radius: 10px;
  background: #fff1f0;
  color: #d54941;
  font-size: 13px;
}

.frps-card,
.proxies-card {
  padding: 20px;
}

.frps-card .card-head {
  margin-bottom: 0;
}

.proxies-card {
  flex: 1;
  display: flex;
  flex-direction: column;
}

.card-head {
  display: flex;
  align-items: center;
  justify-content: space-between;
  gap: 16px;
  min-height: 28px;
  margin-bottom: 15px;
}

.card-title {
  display: flex;
  align-items: center;
  gap: 8px;
  font-size: 16px;
  font-weight: 600;
  color: var(--text-1);
}

.count {
  min-width: 20px;
  height: 20px;
  padding: 0 6px;
  border-radius: 10px;
  background: var(--brand-soft);
  color: var(--brand);
  font-size: 12px;
  font-weight: 600;
  display: inline-flex;
  align-items: center;
  justify-content: center;
}

.head-actions {
  display: flex;
  align-items: center;
  gap: 8px;
}

.runtime {
  display: inline-flex;
  align-items: center;
  gap: 6px;
  color: #8a94a6;
  font-size: 12.5px;
  margin-right: 4px;
}

.runtime-dot {
  width: 7px;
  height: 7px;
  border-radius: 50%;
  background: #c2c9d6;
}

.runtime.on {
  color: #00875a;
}

.runtime.on .runtime-dot {
  background: #00a870;
  box-shadow: 0 0 0 3px rgba(0, 168, 112, 0.12);
}

.runtime-ver {
  color: #7d9bff;
  font-size: 12px;
}

.server-fields {
  display: grid;
  grid-template-columns: minmax(0, 1fr) 110px minmax(0, 1fr);
  gap: 12px;
  align-items: center;
}

@media (max-width: 720px) {
  .server-fields {
    grid-template-columns: minmax(0, 1fr);
  }
}

.field {
  display: flex;
  align-items: center;
  height: 32px;
  min-width: 0;
  border: 1px solid #e6e9f0;
  border-radius: 7px;
  background: #fff;
  overflow: hidden;
  transition: border-color 0.18s, box-shadow 0.18s;
}

.field:focus-within {
  border-color: #8fa8ff;
  box-shadow: 0 0 0 3px rgba(47, 84, 235, 0.1);
}

.field.addr,
.field.token {
  width: 100%;
  max-width: none;
}

.field.port {
  width: 110px;
}

.field-label {
  height: 100%;
  display: flex;
  align-items: center;
  padding: 0 9px;
  flex: none;
  background: #f4f6fa;
  border-right: 1px solid #edf0f5;
  color: #5b6473;
  font-size: 12px;
}

.field :deep(.t-input__wrap) {
  flex: 1 1 0;
  width: 0;
  min-width: 0;
  height: 100%;
}

.field :deep(.t-input) {
  width: 100%;
  min-width: 0;
  height: 30px;
  padding: 0 9px;
  font-size: 12.5px;
  border-color: transparent !important;
  box-shadow: none !important;
  background: transparent;
}

.field :deep(.t-input__inner) {
  color: #1f2329;
}

.field :deep(.t-input__inner::placeholder) {
  color: #a7afbd;
}

.install-hint {
  display: flex;
  align-items: center;
  justify-content: space-between;
  gap: 12px;
  margin-top: 14px;
  padding: 9px 12px;
  border-radius: 9px;
  background: #f5f8ff;
  border: 1px dashed #c9d7ff;
  color: #4e6bd9;
  font-size: 12.5px;
}

.new-proxy {
  height: 32px;
  padding: 0 15px;
  border-radius: 8px;
}

.proxy-list {
  display: flex;
  flex-direction: column;
  gap: 10px;
}

.proxy-row {
  display: grid;
  grid-template-columns: 36px minmax(0, 1fr) minmax(0, 1fr) auto;
  grid-template-areas:
    'type name server actions'
    'type local remote actions';
  column-gap: 16px;
  row-gap: 4px;
  align-items: center;
  padding: 13px 16px;
  border: 1px solid #edf0f4;
  border-radius: 12px;
  background: #fff;
  transition: border-color 0.18s, box-shadow 0.18s, opacity 0.18s;
}

.proxy-row:hover {
  border-color: #d8e1f7;
  box-shadow: 0 4px 14px rgba(32, 58, 122, 0.06);
}

.proxy-row.disabled {
  opacity: 0.62;
}

.type-badge {
  grid-area: type;
  align-self: center;
  width: 36px;
  height: 36px;
  display: grid;
  place-items: center;
  border-radius: 50%;
  font-size: 11px;
  font-weight: 700;
  letter-spacing: 0.2px;
}

.type-tcp {
  background: #eef2ff;
  color: #4762f5;
}

.type-udp {
  background: #e8f7ff;
  color: #0e87b5;
}

.type-http {
  background: #e9f8ef;
  color: #1ca45c;
}

.type-https {
  background: #fff4e6;
  color: #e08b00;
}

.type-stcp,
.type-xtcp {
  background: #f4edff;
  color: #7d48d9;
}

.type-sudp {
  background: #fdeef4;
  color: #d94b8a;
}

.proxy-name {
  grid-area: name;
  min-width: 0;
  display: flex;
  align-items: center;
  gap: 8px;
  overflow: hidden;
}

.proxy-server-block {
  grid-area: server;
  min-width: 0;
  display: flex;
  align-items: center;
  gap: 8px;
  overflow: hidden;
}

.name-label,
.server-label {
  flex: none;
  font-size: 11.5px;
  color: #9aa3b2;
}

.proxy-name-text {
  flex: 0 1 auto;
  min-width: 0;
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
  font-size: 13px;
  color: #1f2329;
}

.proxy-server {
  flex: 0 1 auto;
  min-width: 0;
  color: #1f2329;
  font-size: 13px;
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
}

.addr-block {
  min-width: 0;
  display: flex;
  align-items: center;
  gap: 6px;
}

.addr-block.local {
  grid-area: local;
}

.addr-block.remote {
  grid-area: remote;
}

.addr-label {
  flex: none;
  margin-bottom: 0;
  white-space: nowrap;
  font-size: 11.5px;
  color: #9aa3b2;
}

.addr-value {
  display: flex;
  align-items: center;
  gap: 6px;
  min-width: 0;
}

.addr-text {
  font-size: 13px;
  color: #1f2329;
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
}

.addr-text.muted {
  color: #a7afbd;
}

.addr-link {
  color: #2f54eb;
  cursor: pointer;
}

.addr-link:hover {
  text-decoration: underline;
}

.copy-btn {
  flex: none;
  display: grid;
  place-items: center;
  width: 20px;
  height: 20px;
  padding: 0;
  border: none;
  border-radius: 5px;
  background: transparent;
  color: #7d9bff;
  font-size: 13px;
  cursor: pointer;
  transition: background 0.15s, color 0.15s;
}

.copy-btn:hover {
  background: var(--brand-soft);
  color: var(--brand);
}

.proxy-actions .status-tag {
  transform: translateX(-8px);
}

.proxy-actions {
  grid-area: actions;
  align-self: center;
  justify-self: end;
  display: flex;
  align-items: center;
  gap: 10px;
  margin-left: 0;
}

.proxy-actions :deep(.t-switch) {
  margin-right: 2px;
}

.proxy-actions :deep(.t-switch.t-is-checked) {
  background: #00a870;
}

.proxy-stats {
  display: flex;
  align-items: center;
  gap: 18px;
  min-width: 0;
  font-size: 12px;
  color: #8a94a6;
  white-space: nowrap;
}

.proxy-stats b {
  font-weight: 400;
  color: #8a94a6;
}

.proxy-stats :deep(.t-tag) {
  height: 20px;
  padding: 0 7px;
  font-size: 11px;
}

.proxy-actions :deep(.t-tag) {
  height: 20px;
  padding: 0 7px;
  font-size: 11px;
}

@media (max-width: 900px) {
  .proxy-row {
    display: grid;
    grid-template-columns: auto minmax(0, 1fr) minmax(0, 1fr) auto;
    grid-template-areas:
      'type name server actions'
      'type local remote actions';
    column-gap: 10px;
    row-gap: 3px;
    padding: 10px 12px;
  }

  .type-badge {
    grid-area: type;
    align-self: center;
  }

  .proxy-name {
    grid-area: name;
  }

  .proxy-server-block {
    grid-area: server;
    gap: 4px;
  }

  .proxy-actions {
    grid-area: actions;
    align-self: center;
    margin-left: 0;
  }

  .addr-block {
    display: flex;
    align-items: center;
    gap: 4px;
    min-width: 0;
  }

  .addr-block.local {
    grid-area: local;
  }

  .addr-block.remote {
    grid-area: remote;
  }

  .addr-label {
    margin-bottom: 0;
    white-space: nowrap;
  }
}

.icon-btn {
  display: grid;
  place-items: center;
  width: 28px;
  height: 28px;
  padding: 0;
  border: none;
  border-radius: 7px;
  background: transparent;
  color: var(--brand);
  font-size: 17px;
  cursor: pointer;
  transition: background 0.15s, color 0.15s;
}

.icon-btn:hover {
  background: var(--brand-soft);
  color: var(--brand-strong);
}

.icon-btn.danger {
  color: #e34d59;
}

.icon-btn.danger:hover {
  background: #fff0f0;
  color: #cc3b47;
}

.empty-state {
  flex: 1;
  min-height: 260px;
  display: flex;
  flex-direction: column;
  align-items: center;
  justify-content: center;
  gap: 8px;
  padding: 24px;
  border: 1px dashed #e2e7f0;
  border-radius: 12px;
  background: #fcfdff;
}

.empty-icon {
  width: 52px;
  height: 52px;
  display: grid;
  place-items: center;
  border-radius: 16px;
  background: var(--brand-soft);
  color: var(--brand);
  font-size: 25px;
  margin-bottom: 4px;
}

.empty-title {
  font-size: 14.5px;
  font-weight: 600;
  color: var(--text-1);
}

.empty-desc {
  max-width: 320px;
  margin-bottom: 8px;
  text-align: center;
  font-size: 12.5px;
  line-height: 1.7;
  color: #8a94a6;
}
</style>

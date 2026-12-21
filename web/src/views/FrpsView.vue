<script setup lang="ts">
import { ref, watch } from 'vue';
import { CopyIcon, DeleteIcon, PlayCircleIcon, StopCircleIcon, TimeIcon } from 'tdesign-icons-vue-next';
import { DialogPlugin, MessagePlugin } from 'tdesign-vue-next';
import { copyText, deleteChannel, openLogs, restartFrps, saveFrps, startFrps, state, stopFrps, toggleChannel } from '@/stores/app';
import { api } from '@/api/bridge';
import { formatBytes } from '@/utils/format';
import type { FrpsChannel } from '@/types';

const detailVisible = ref(false);
const detail = ref<FrpsChannel | null>(null);
const bindPortText = ref(String(state.frps.bindPort));
const tokenText = ref(state.frps.token);
const httpPortText = ref(state.frps.vhostHttpPort ? String(state.frps.vhostHttpPort) : '');
const httpsPortText = ref(state.frps.vhostHttpsPort ? String(state.frps.vhostHttpsPort) : '');
const subdomainText = ref(state.frps.subdomainHost);

watch(
  () => state.frps.bindPort,
  (value) => (bindPortText.value = String(value))
);
watch(
  () => state.frps.token,
  (value) => (tokenText.value = value)
);
watch(
  () => state.frps.vhostHttpPort,
  (value) => (httpPortText.value = value ? String(value) : '')
);
watch(
  () => state.frps.vhostHttpsPort,
  (value) => (httpsPortText.value = value ? String(value) : '')
);
watch(
  () => state.frps.subdomainHost,
  (value) => (subdomainText.value = value)
);

function openDetail(channel: FrpsChannel) {
  detail.value = { ...channel };
  detailVisible.value = true;
}

function confirmDelete(channel: FrpsChannel) {
  const online = channel.online;
  const dialog = DialogPlugin.confirm({
    header: online ? '强制删除通道' : '删除通道',
    body: online
      ? `通道「${channel.name}」仍显示在线。若客户端已删除该代理但状态未刷新，可强制删除：将重启 frps 清理状态（所有连接会短暂中断），仍存活的代理会自动重新注册。确定强制删除吗？`
      : `确定删除离线通道「${channel.name}」吗？`,
    theme: 'warning',
    confirmBtn: online ? '强制删除' : '删除',
    cancelBtn: '取消',
    placement: 'center',
    onConfirm: async () => {
      await deleteChannel(channel.name, online);
      dialog.destroy();
    },
    onCancel: () => dialog.destroy()
  });
}

function rate(value: number) {
  return value > 0 ? `${formatBytes(value)}/s` : '-';
}

function total(channel: FrpsChannel) {
  return channel.todayIn + channel.todayOut > 0
    ? formatBytes(channel.todayIn + channel.todayOut)
    : '-';
}

function traffic(value: number) {
  return value > 0 ? formatBytes(value) : '-';
}

function remote(channel: FrpsChannel) {
  if (channel.remoteAddr) return channel.remoteAddr;
  if (channel.remotePort) return `:${channel.remotePort}`;
  return channel.customDomains?.join(', ') || channel.subdomain || '-';
}

function remoteUrl(channel: FrpsChannel) {
  if (channel.type !== 'http' && channel.type !== 'https') return '';
  const addr = remote(channel);
  if (!addr || addr === '-') return '';
  return `${channel.type}://${addr}`;
}

function openRemote(channel: FrpsChannel) {
  const url = remoteUrl(channel);
  if (url) void api.openExternal(url);
}

function commitBindPort() {
  const port = Math.floor(Number(bindPortText.value));
  if (!Number.isFinite(port) || port < 1 || port > 65535) {
    MessagePlugin.warning('服务端口需在 1-65535 之间');
    bindPortText.value = String(state.frps.bindPort);
    return;
  }
  if (port === state.frps.bindPort) return;
  state.frps.bindPort = port;
  void saveFrps(false);
}

function commitToken() {
  if (tokenText.value === state.frps.token) return;
  state.frps.token = tokenText.value;
  void saveFrps(false);
}

function commitSubdomain() {
  const value = subdomainText.value
    .trim()
    .toLowerCase()
    .replace(/^\*\./, '')
    .replace(/^\.+|\.+$/g, '');
  if (value && !/^[a-z0-9](?:[a-z0-9-]*[a-z0-9])?(?:\.[a-z0-9](?:[a-z0-9-]*[a-z0-9])?)+$/.test(value)) {
    MessagePlugin.warning('子域名根格式不正确，例如 frp.example.com');
    subdomainText.value = state.frps.subdomainHost;
    return;
  }
  if (value === state.frps.subdomainHost) {
    subdomainText.value = value;
    return;
  }
  state.frps.subdomainHost = value;
  subdomainText.value = value;
  void saveFrps(false);
}

function commitOptionalPort(kind: 'http' | 'https') {
  const text = (kind === 'http' ? httpPortText : httpsPortText).value.trim();
  const current = kind === 'http' ? state.frps.vhostHttpPort : state.frps.vhostHttpsPort;
  if (!text || Number(text) === 0) {
    if (!current) return;
    if (kind === 'http') state.frps.vhostHttpPort = null;
    else state.frps.vhostHttpsPort = null;
    void saveFrps(false);
    return;
  }
  const port = Math.floor(Number(text));
  if (!Number.isFinite(port) || port < 1 || port > 65535) {
    MessagePlugin.warning('端口需在 1-65535 之间，留空表示不启用');
    if (kind === 'http') httpPortText.value = current ? String(current) : '';
    else httpsPortText.value = current ? String(current) : '';
    return;
  }
  if (port === current) return;
  if (kind === 'http') state.frps.vhostHttpPort = port;
  else state.frps.vhostHttpsPort = port;
  void saveFrps(false);
}
</script>

<template>
  <div class="frps-view">
    <section class="card">
      <div class="card-head">
        <div class="card-title">frps服务</div>
        <div class="head-actions">
          <span class="runtime" :class="{ on: state.frpsState.running }">
            <span class="runtime-dot"></span>
            {{ state.frpsState.running ? '运行中' : '未运行' }}
            <span v-if="state.frpsState.running && (state.frpsState.version || state.activeFrpsVersion)" class="runtime-ver">
              v{{ state.frpsState.version || state.activeFrpsVersion }}
            </span>
          </span>
          <t-button
            v-if="state.frpsState.running && state.frpsState.dirty"
            variant="text"
            theme="warning"
            size="small"
            @click="restartFrps"
          >
            重启生效
          </t-button>
          <t-button variant="text" theme="primary" size="small" @click="openLogs('frps')">
            <template #icon><TimeIcon /></template>
            日志
          </t-button>
          <t-button v-if="!state.frpsState.running" theme="primary" size="small" :loading="state.busy.start" @click="startFrps">
            <template #icon><PlayCircleIcon /></template>启动
          </t-button>
          <template v-else>
            <t-button variant="outline" size="small" :loading="state.busy.restart" @click="restartFrps">重启</t-button>
            <t-button theme="danger" variant="outline" size="small" :loading="state.busy.stop" @click="stopFrps">
              <template #icon><StopCircleIcon /></template>停止
            </t-button>
          </template>
        </div>
      </div>

      <div class="frps-fields">
        <div class="frps-row">
          <div class="field">
            <span class="label">子域名根</span>
            <t-input
              v-model="subdomainText"
              size="small"
              placeholder="例如 frp.example.com（留空则不支持 subdomain）"
              @blur="commitSubdomain"
              @enter="commitSubdomain"
            />
          </div>
          <div class="field">
            <span class="label">Token</span>
            <t-input v-model="tokenText" type="password" size="small" @blur="commitToken" @enter="commitToken" />
          </div>
        </div>
        <div class="frps-row ports">
          <div class="field port">
            <span class="label" title="frps 服务端口">服务端口</span>
            <t-input v-model="bindPortText" size="small" @blur="commitBindPort" @enter="commitBindPort" />
          </div>
          <div class="field port">
            <span class="label" title="HTTP 代理端口">HTTP代理端口</span>
            <t-input v-model="httpPortText" size="small" @blur="commitOptionalPort('http')" @enter="commitOptionalPort('http')" />
          </div>
          <div class="field port">
            <span class="label" title="HTTPS 代理端口">HTTPS代理端口</span>
            <t-input v-model="httpsPortText" size="small" @blur="commitOptionalPort('https')" @enter="commitOptionalPort('https')" />
          </div>
        </div>
      </div>
      <p class="tip">HTTP/HTTPS 端口留空或 0 表示不启用；子域名根留空则代理只能使用完整自定义域名。停用通道后，新连接会被拒绝；已建立的 TCP 连接需重启 frps 才会断开。</p>
    </section>

    <section class="card">
      <div class="card-head">
        <div class="card-title channels-title">
          代理通道
          <span v-if="state.channels.length" class="count">{{ state.channels.length }}</span>
        </div>
      </div>

      <div v-if="state.channels.length === 0" class="empty">
        <TimeIcon />
        <span>暂无客户端连接。客户端注册通道后会显示在这里。</span>
      </div>

      <div v-for="channel in state.channels" :key="channel.name" class="channel-row" :class="{ disabled: channel.disabled }">
        <span class="type-badge" :class="`type-${channel.type}`">{{ channel.type.toUpperCase() }}</span>
        <div class="line-one">
          <span class="name-label">代理名称</span>
          <span class="name">{{ channel.name }}</span>
        </div>
        <div class="addr addr-client">
          <span class="addr-label">代理地址</span>
          <span class="addr-value">
            <span class="addr-text">{{ channel.clientAddr || '-' }}</span>
            <button v-if="channel.clientAddr" class="copy-btn" type="button" title="复制代理地址" @click="copyText(channel.clientAddr)">
              <CopyIcon />
            </button>
          </span>
        </div>
        <div class="addr addr-local">
          <span class="addr-label">本地地址</span>
          <span class="addr-value">
            <span class="addr-text">{{ channel.localAddr || '-' }}</span>
            <button v-if="channel.localAddr && channel.localAddr !== '-'" class="copy-btn" type="button" title="复制本地地址" @click="copyText(channel.localAddr)">
              <CopyIcon />
            </button>
          </span>
        </div>
        <div class="addr addr-remote">
          <span class="addr-label">远程地址</span>
          <span class="addr-value">
            <a
              v-if="remoteUrl(channel)"
              class="addr-text addr-link"
              :href="remoteUrl(channel)"
              :title="remoteUrl(channel)"
              @click.prevent="openRemote(channel)"
            >{{ remote(channel) }}</a>
            <span v-else class="addr-text">{{ remote(channel) }}</span>
            <button v-if="remote(channel) !== '-'" class="copy-btn" type="button" title="复制远程地址" @click="copyText(remote(channel))">
              <CopyIcon />
            </button>
          </span>
        </div>
        <div class="row-actions">
          <t-tag size="small" variant="light" :theme="channel.online ? 'success' : 'default'">{{ channel.online ? '在线' : '离线' }}</t-tag>
          <t-button variant="text" theme="primary" size="small" @click="openDetail(channel)">详情</t-button>
          <t-button variant="text" theme="danger" size="small" title="删除通道" @click="confirmDelete(channel)">
            <DeleteIcon />
          </t-button>
          <t-switch :value="!channel.disabled" @change="(value: any) => toggleChannel(channel, !!value)" />
        </div>
      </div>
    </section>

    <t-dialog v-model:visible="detailVisible" header="通道详情" width="480px" placement="center" :footer="false">
      <div v-if="detail" class="detail">
        <div class="detail-head">
          <span class="type-badge" :class="`type-${detail.type}`">{{ detail.type.toUpperCase() }}</span>
          <strong>{{ detail.name }}</strong>
          <t-tag :theme="detail.disabled ? 'default' : detail.online ? 'success' : 'warning'" size="small">
            {{ detail.disabled ? '已停用' : detail.online ? '在线' : '离线' }}
          </t-tag>
        </div>
        <div class="detail-row"><span>客户端地址</span><b>{{ detail.clientAddr || '-' }}</b></div>
        <div class="detail-row"><span>本地地址</span><b>{{ detail.localAddr || '-' }}</b></div>
        <div class="detail-row"><span>远程地址</span><b>{{ remote(detail) }}</b></div>
        <div class="detail-row"><span>当前连接</span><b>{{ detail.curConns }}</b></div>
        <div class="detail-row"><span>今日上传</span><b>{{ formatBytes(detail.todayIn) }}</b></div>
        <div class="detail-row"><span>今日下载</span><b>{{ formatBytes(detail.todayOut) }}</b></div>
        <div class="detail-row"><span>今日总计</span><b>{{ total(detail) }}</b></div>
        <div class="detail-row"><span>最近启动</span><b>{{ detail.lastStartTime || '-' }}</b></div>
        <div class="detail-row"><span>最近关闭</span><b>{{ detail.lastCloseTime || '-' }}</b></div>
        <div class="detail-actions">
          <t-button variant="outline" size="small" @click="copyText(remote(detail))">复制远程地址</t-button>
          <t-button theme="danger" variant="outline" size="small" @click="toggleChannel(detail, !detail.disabled); detailVisible = false">
            {{ detail.disabled ? '启用通道' : '停用通道' }}
          </t-button>
        </div>
      </div>
    </t-dialog>
  </div>
</template>

<style scoped>
.frps-view { display: flex; flex-direction: column; gap: 14px; }
.card { background: #fff; border: 1px solid #e8ebf1; border-radius: 14px; padding: 20px; }
.card-head { display: flex; align-items: center; justify-content: space-between; gap: 16px; min-height: 28px; margin-bottom: 15px; }
.card-title { font-size: 16px; font-weight: 600; color: #1f2329; flex-shrink: 0; }
.head-actions { display: flex; align-items: center; gap: 8px; flex-shrink: 0; }
.runtime { display: inline-flex; align-items: center; gap: 6px; font-size: 12.5px; color: #8a94a6; white-space: nowrap; margin-right: 4px; }
.runtime-dot { width: 7px; height: 7px; border-radius: 50%; background: #c2c9d6; }
.runtime.on { color: #00875a; }
.runtime.on .runtime-dot { background: #00a870; box-shadow: 0 0 0 3px rgba(0, 168, 112, 0.12); }
.runtime-ver { color: #7d9bff; font-size: 12px; }
.frps-fields { display: flex; flex-direction: column; gap: 10px; }
.frps-row { display: grid; grid-template-columns: repeat(2, minmax(0, 1fr)); gap: 12px; }
.frps-row.ports { grid-template-columns: repeat(3, minmax(0, 1fr)); }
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
.field:focus-within { border-color: #8fa8ff; box-shadow: 0 0 0 3px rgba(47, 84, 235, 0.1); }
.field.port .label {
  padding: 0 8px;
  font-size: 11.5px;
  line-height: normal;
}
.field.port :deep(.t-input__wrap) { flex: 1 1 0; width: 0; }
.field.port :deep(.t-input) { height: 30px; padding: 0 6px; font-size: 12px; }
.label {
  height: 100%;
  display: flex;
  align-items: center;
  padding: 0 9px;
  flex: none;
  margin: 0;
  background: #f4f6fa;
  border-right: 1px solid #edf0f5;
  color: #5b6473;
  font-size: 12px;
  white-space: nowrap;
}
.field :deep(.t-input__wrap) { flex: 1 1 0; width: 0; min-width: 0; height: 100%; }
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
.tip { margin: 10px 0 0; font-size: 12px; color: #8a94a6; }
.channels-title { display: flex; align-items: center; gap: 8px; }
.count { min-width: 20px; height: 20px; padding: 0 6px; border-radius: 10px; background: #eef2ff; color: #2f54eb; font-size: 12px; font-weight: 600; display: inline-flex; align-items: center; justify-content: center; }
.empty { display: flex; align-items: center; justify-content: center; gap: 8px; color: #8a94a6; font-size: 13px; padding: 26px 0; }
.channel-row {
  display: grid;
  grid-template-columns: 36px minmax(0, 1fr) minmax(0, 1fr) auto;
  grid-template-areas: 'type name local actions' 'type client remote actions';
  column-gap: 10px; row-gap: 3px;
  align-items: center;
  padding: 10px 12px;
  border: 1px solid #eef1f6;
  border-radius: 10px;
  margin-bottom: 8px;
  background: #fff;
  transition: border-color 0.18s, box-shadow 0.18s, opacity 0.18s;
}
.channel-row:hover {
  border-color: #d8e1f7;
  box-shadow: 0 4px 14px rgba(32, 58, 122, 0.06);
}
.channel-row.disabled { background: #fafbfc; }
.type-badge { grid-area: type; justify-self: center; align-self: center; width: 36px; height: 36px; display: grid; place-items: center; border-radius: 50%; font-size: 11px; font-weight: 700; letter-spacing: 0.2px; }
.type-tcp { background: #eef2ff; color: #4762f5; }
.type-udp { background: #e8f7ff; color: #0e87b5; }
.type-http { background: #e9f8ef; color: #1ca45c; }
.type-https { background: #fff4e6; color: #e08b00; }
.type-stcp, .type-xtcp { background: #f4edff; color: #7d48d9; }
.type-sudp { background: #fdeef4; color: #d94b8a; }
.line-one { grid-area: name; display: flex; align-items: center; gap: 4px; min-width: 0; }
.name-label { flex: none; font-size: 11.5px; color: #9aa3b2; }
.name { font-size: 13px; color: #1f2329; overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }
.stat { display: inline-flex; align-items: center; gap: 3px; font-size: 12px; color: #8a94a6; white-space: nowrap; }
.stat-arrow { color: #8a94a6; font-weight: 600; }
.addr-client { grid-area: client; }
.addr-local { grid-area: local; }
.addr-remote { grid-area: remote; }
.line-three { grid-area: three; display: flex; align-items: center; gap: 18px; min-width: 0; }
.line-three :deep(.t-tag) { height: 20px; padding: 0 7px; font-size: 11px; }
.addr { display: flex; align-items: center; gap: 4px; min-width: 0; }
.addr-label { flex: none; font-size: 11.5px; color: #9aa3b2; }
.addr-value { display: inline-flex; align-items: center; gap: 4px; min-width: 0; }
.addr-text { font-size: 13px; color: #1f2329; overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }
.addr-link { color: #2f54eb; cursor: pointer; }
.addr-link:hover { text-decoration: underline; }
.copy-btn { display: inline-flex; align-items: center; justify-content: center; flex: none; width: 16px; height: 16px; padding: 0; border: 0; background: transparent; color: #2f54eb; cursor: pointer; }
.copy-btn:hover { color: #1d39c4; }
.copy-btn :deep(svg) { width: 14px; height: 14px; }
.row-actions { grid-area: actions; display: flex; align-items: center; gap: 8px; }
.row-actions :deep(.t-tag) { height: 20px; padding: 0 7px; font-size: 11px; }
.detail { display: flex; flex-direction: column; gap: 9px; }
.detail-head { display: flex; align-items: center; gap: 8px; margin-bottom: 4px; }
.detail-row { display: flex; justify-content: space-between; gap: 16px; font-size: 13px; color: #8a94a6; }
.detail-row b { color: #1f2329; font-weight: 500; text-align: right; word-break: break-all; }
.detail-actions { display: flex; justify-content: flex-end; gap: 8px; margin-top: 10px; }
</style>

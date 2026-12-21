<script setup lang="ts">
import { computed, onMounted, ref, watch } from 'vue';
import { DialogPlugin, MessagePlugin } from 'tdesign-vue-next';
import {
  CloudDownloadIcon,
  CopyIcon,
  PlayCircleIcon,
  RefreshIcon,
  RollbackIcon,
  StopCircleIcon
} from 'tdesign-icons-vue-next';
import {
  activateVersion,
  cancelDownload,
  checkUpdate,
  copyText,
  downloadRelease,
  loadReleases,
  restartFrpc,
  restartFrps,
  startFrpc,
  startFrps,
  state,
  stopFrpc,
  stopFrps,
  updateSettings,
  updateModes
} from '@/stores/app';
import { api } from '@/api/bridge';
import { compareVersions, errorMessage, shortPath } from '@/utils/format';
import type { FrpcRelease, InstalledVersion } from '@/types';

const proxyMode = ref<'prefix' | 'proxy'>(state.settings.downloadMode);

function savedEndpoint(mode: 'prefix' | 'proxy') {
  return mode === 'proxy' ? state.settings.downloadProxy : state.settings.downloadPrefix;
}

const proxyText = ref(savedEndpoint(proxyMode.value));
const proxyModeOptions = [
  { label: '前缀加速', value: 'prefix' },
  { label: '代理加速', value: 'proxy' }
];

const frpcSelected = ref(state.activeVersion ?? '');
const frpsSelected = ref(state.activeFrpsVersion ?? '');

watch(
  () => state.activeVersion,
  (value) => {
    if (value) frpcSelected.value = value;
  },
  { immediate: true }
);
watch(
  () => state.activeFrpsVersion,
  (value) => {
    if (value) frpsSelected.value = value;
  },
  { immediate: true }
);
watch(
  () => state.latestRelease?.version,
  (value) => {
    if (value && !frpcSelected.value) frpcSelected.value = value;
    if (value && !frpsSelected.value) frpsSelected.value = value;
  },
  { immediate: true }
);

function buildVersionOptions(installed: InstalledVersion[], active: string | null) {
  const versions = new Set(state.releases.slice(0, 10).map((release) => release.version));
  if (active) versions.add(active);
  const installedSet = new Set(installed.map((item) => item.version));
  return [...versions]
    .sort((a, b) => compareVersions(b, a))
    .map((version) => ({
      label: `v${version}${installedSet.has(version) ? ' · 已安装' : ''}`,
      value: version
    }));
}

const frpcVersionOptions = computed(() => buildVersionOptions(state.installed, state.activeVersion));
const frpsVersionOptions = computed(() =>
  buildVersionOptions(state.installedFrps, state.activeFrpsVersion)
);

function selectedVersion(target: 'frpc' | 'frps') {
  return target === 'frps' ? frpsSelected.value : frpcSelected.value;
}

function selectedInstalled(target: 'frpc' | 'frps') {
  const version = selectedVersion(target);
  const installed = target === 'frps' ? state.installedFrps : state.installed;
  return installed.some((item) => item.version === version);
}

function selectedActive(target: 'frpc' | 'frps') {
  const version = selectedVersion(target);
  const active = target === 'frps' ? state.activeFrpsVersion : state.activeVersion;
  return !!version && !!active && compareVersions(version, active) === 0;
}

function selectedDownloading(target: 'frpc' | 'frps') {
  const progress = state.downloads[selectedVersion(target)];
  const downloadTarget = state.downloadTargets[selectedVersion(target)];
  return (
    !!progress &&
    (downloadTarget === target || downloadTarget === 'all') &&
    (progress.phase === 'downloading' || progress.phase === 'extracting')
  );
}

function coreActionLabel(target: 'frpc' | 'frps') {
  const version = selectedVersion(target);
  const progress = state.downloads[version];
  const downloadTarget = state.downloadTargets[version];
  const matches = downloadTarget === target || downloadTarget === 'all';
  if (progress && matches && progress.phase === 'downloading') return `下载中 ${progress.percent ?? 0}%`;
  if (progress && matches && progress.phase === 'extracting') return '解压中';
  if (selectedActive(target)) return '已使用';
  if (selectedInstalled(target)) return '使用';
  return '下载';
}

function selectCoreVersion(target: 'frpc' | 'frps', value: string | number) {
  if (!value) return;
  if (target === 'frps') {
    frpsSelected.value = String(value);
  } else {
    frpcSelected.value = String(value);
  }
}

async function applySelectedVersion(target: 'frpc' | 'frps') {
  const version = selectedVersion(target);
  if (!version) {
    MessagePlugin.warning('请选择版本');
    return;
  }
  const progress = state.downloads[version];
  if (progress && state.downloadTargets[version] === target && (progress.phase === 'downloading' || progress.phase === 'extracting')) {
    await cancelDownload(version);
    return;
  }
  if (selectedActive(target)) return;
  if (selectedInstalled(target)) {
    if (target === 'frps') {
      await activateFrpsVersion(version);
    } else {
      await activateVersion(version);
    }
    return;
  }
  const release = state.releases.find((item) => item.version === version);
  if (!release) {
    MessagePlugin.warning('未找到该版本的下载信息');
    return;
  }
  await downloadRelease(release, target);
}


async function activateFrpsVersion(version: string) {
  try {
    const result = await api.frpsActivate(version);
    state.installedFrps = result.installed;
    state.activeFrpsVersion = result.activeVersion;
    MessagePlugin.success(`已切换到 frps v${version}`);
  } catch (error) {
    MessagePlugin.error(errorMessage(error));
  }
}

watch(
  () => savedEndpoint(proxyMode.value),
  (value) => {
    if (value !== proxyText.value) proxyText.value = value;
  }
);

const currentVersion = computed(() => state.activeVersion);
const updateCurrentVersion = computed(
  () => state.update?.currentVersion ?? (state.mode === 'frps' ? state.activeFrpsVersion : state.activeVersion)
);
const activeEntry = computed(() => state.installed.find((v) => v.active) ?? null);
const exePath = computed(() => state.frpc.exePath ?? activeEntry.value?.path ?? '');
const frpsActiveEntry = computed(() => state.installedFrps.find((v) => v.active) ?? null);
const frpsExePath = computed(() => state.frpsState.exePath ?? frpsActiveEntry.value?.path ?? '');
const updateRelease = computed(() => state.update?.latest ?? null);
const showUpdate = computed(() => !!state.update?.hasUpdate && !!updateRelease.value);

function commitProxy() {
  const value = proxyText.value.trim();
  proxyText.value = value;
  const mode = proxyMode.value;
  if (value === savedEndpoint(mode)) return;
  void updateSettings(mode === 'proxy' ? { downloadProxy: value } : { downloadPrefix: value });
}

function commitProxyMode(value: any) {
  const mode = value === 'proxy' ? 'proxy' : 'prefix';
  proxyMode.value = mode;
  proxyText.value = savedEndpoint(mode);
  if (mode === state.settings.downloadMode) return;
  void updateSettings({ downloadMode: mode });
}

function changeMode(key: 'frpc' | 'frps', value: boolean) {
  const next = {
    frpc: key === 'frpc' ? value : state.enabledModes.frpc,
    frps: key === 'frps' ? value : state.enabledModes.frps
  };
  if (!next.frpc && !next.frps) {
    MessagePlugin.warning('客户端和服务端至少保留一个');
    return;
  }
  const running = key === 'frpc' ? state.frpc.running : state.frpsState.running;
  if (!value && running) {
    const label = key === 'frpc' ? '客户端 frpc' : '服务端 frps';
    const dialog = DialogPlugin.confirm({
      header: '关闭运行模式',
      body: `${label} 正在运行，取消勾选会停止 ${key} 并隐藏对应页面，确定继续吗？`,
      theme: 'warning',
      confirmBtn: '关闭并停止',
      cancelBtn: '取消',
      placement: 'center',
      onConfirm: async () => {
        dialog.destroy();
        await updateModes(next.frpc, next.frps);
      },
      onClose: () => dialog.destroy(),
      onCancel: () => dialog.destroy()
    });
    return;
  }
  void updateModes(next.frpc, next.frps);
}

function toggleSetting(
  key: 'autoCheckUpdate' | 'autoCheckAppUpdate' | 'autoStartApp',
  value: boolean
) {
  void updateSettings({ [key]: value } as any);
}

function toggleAutoStart(value: boolean) {
  void updateSettings({ autoStartFrpc: value, autoStartFrps: value });
}

async function handleDownload(release: FrpcRelease) {
  const target =
    state.enabledModes.frpc && state.enabledModes.frps
      ? 'all'
      : state.enabledModes.frps
        ? 'frps'
        : 'frpc';
  await downloadRelease(release, target);
}

function openDataDir() {
  void api.openDataDir();
}

function openLogFile() {
  void api.openLogs();
}

onMounted(() => {
  if (!state.releasesLoaded && !state.loadingReleases) void loadReleases(false);
  if (!state.update && state.settings.autoCheckUpdate) void checkUpdate(true, false);
});
</script>

<template>
  <section class="settings-view">
    <div class="view-head">
      <div>
        <h2>系统设置</h2>
        <p>管理 frpc / frps 核心版本、更新与启动行为</p>
      </div>
      <t-button variant="outline" size="small" :loading="state.checkingUpdate" @click="checkUpdate(false, true)">
        <template #icon><RefreshIcon /></template>
        检查更新
      </t-button>
    </div>

    <div class="card mode-card">
      <div class="mode-copy">
        <div class="mode-title">运行模式</div>
        <div class="mode-desc">可同时启用客户端与服务端；只勾选一个即为单模式</div>
      </div>
      <div class="mode-options">
        <t-checkbox
          :checked="state.enabledModes.frpc"
          @change="(value: any) => changeMode('frpc', !!value)"
        >
          客户端 frpc
        </t-checkbox>
        <t-checkbox
          :checked="state.enabledModes.frps"
          @change="(value: any) => changeMode('frps', !!value)"
        >
          服务端 frps
        </t-checkbox>
      </div>
    </div>

    <div v-if="showUpdate && updateRelease" class="update-banner">
      <div class="update-icon"><CloudDownloadIcon /></div>
      <div class="update-text">
        <div class="update-title">发现新版本 v{{ updateRelease.version }}</div>
        <div class="update-desc">
          当前版本 v{{ updateCurrentVersion }}，建议更新以获得更稳定的内网穿透体验。
        </div>
      </div>
      <t-button theme="primary" size="small" @click="handleDownload(updateRelease)">
        立即更新
      </t-button>
    </div>

    <div v-if="state.enabledModes.frpc" class="card core-card">
      <div class="core-left">
        <div class="core-logo"><CloudDownloadIcon /></div>
        <div class="core-info">
          <div class="core-name">
            <span>frpc 核心</span>
            <div class="core-status">
              <span class="status-dot" :class="{ on: state.frpc.running }"></span>
              <span>{{ state.frpc.running ? '运行中' : '未运行' }}</span>
              <span v-if="state.frpc.running && state.frpc.pid" class="core-meta">PID {{ state.frpc.pid }}</span>
              <span v-if="state.frpc.version" class="core-meta">v{{ state.frpc.version }}</span>
            </div>
          </div>
          <div class="core-version-row">
            <span class="core-version">{{ currentVersion ? `v${currentVersion}` : '未安装' }}</span>
            <t-select
              :value="frpcSelected"
              :options="frpcVersionOptions"
              size="small"
              class="core-version-select"
              :disabled="!frpcVersionOptions.length"
              @change="(value: any) => selectCoreVersion('frpc', value)"
            />
            <t-button
              variant="outline"
              size="small"
              :theme="selectedInstalled('frpc') && !selectedActive('frpc') ? 'primary' : 'default'"
              :loading="selectedDownloading('frpc')"
              :disabled="!frpcSelected || selectedActive('frpc')"
              @click="applySelectedVersion('frpc')"
            >
              <template v-if="!selectedDownloading('frpc')" #icon><CloudDownloadIcon /></template>
              {{ coreActionLabel('frpc') }}
            </t-button>
            <t-button
              v-if="!state.frpc.running"
              theme="primary"
              size="small"
              :loading="state.busy.start"
              :disabled="!currentVersion"
              @click="startFrpc"
            >
              <template #icon><PlayCircleIcon /></template>
              启动
            </t-button>
            <template v-else>
              <t-button
                theme="danger"
                variant="outline"
                size="small"
                :loading="state.busy.stop"
                @click="stopFrpc"
              >
                <template #icon><StopCircleIcon /></template>
                停止
              </t-button>
              <t-button
                variant="outline"
                size="small"
                :loading="state.busy.restart"
                @click="restartFrpc"
              >
                <template #icon><RollbackIcon /></template>
                重启
              </t-button>
            </template>
          </div>
          <div class="core-path" :title="exePath">
            <span class="core-path-text">{{ exePath || '尚未选择 frpc 可执行文件' }}</span>
            <button v-if="exePath" class="copy-btn" type="button" title="复制路径" @click="copyText(exePath, '路径已复制')">
              <CopyIcon />
            </button>
          </div>
        </div>
      </div>

    </div>

    <div v-if="state.enabledModes.frps" class="card frps-core-card">
      <div class="core-left">
        <div class="core-logo"><CloudDownloadIcon /></div>
        <div class="core-info">
          <div class="core-name">
            <span>frps 核心</span>
            <div class="core-status">
              <span class="status-dot" :class="{ on: state.frpsState.running }"></span>
              {{ state.frpsState.running ? '运行中' : '未运行' }}
              <span v-if="state.frpsState.pid" class="core-meta">PID {{ state.frpsState.pid }}</span>
              <span v-if="state.frpsState.version || state.activeFrpsVersion" class="core-meta">
                v{{ state.frpsState.version || state.activeFrpsVersion }}
              </span>
            </div>
          </div>
          <div class="core-version-row">
            <span class="core-version">{{ state.activeFrpsVersion ? `v${state.activeFrpsVersion}` : '未安装' }}</span>
            <t-select
              :value="frpsSelected"
              :options="frpsVersionOptions"
              size="small"
              class="core-version-select"
              :disabled="!frpsVersionOptions.length"
              @change="(value: any) => selectCoreVersion('frps', value)"
            />
            <t-button
              variant="outline"
              size="small"
              :theme="selectedInstalled('frps') && !selectedActive('frps') ? 'primary' : 'default'"
              :loading="selectedDownloading('frps')"
              :disabled="!frpsSelected || selectedActive('frps')"
              @click="applySelectedVersion('frps')"
            >
              <template v-if="!selectedDownloading('frps')" #icon><CloudDownloadIcon /></template>
              {{ coreActionLabel('frps') }}
            </t-button>
            <t-button
              v-if="!state.frpsState.running"
              theme="primary"
              size="small"
              :loading="state.busy.start"
              :disabled="!state.activeFrpsVersion && !frpsSelected"
              @click="startFrps"
            >
              <template #icon><PlayCircleIcon /></template>
              启动
            </t-button>
            <template v-else>
              <t-button
                theme="danger"
                variant="outline"
                size="small"
                :loading="state.busy.stop"
                @click="stopFrps"
              >
                <template #icon><StopCircleIcon /></template>
                停止
              </t-button>
              <t-button
                variant="outline"
                size="small"
                :loading="state.busy.restart"
                @click="restartFrps"
              >
                <template #icon><RollbackIcon /></template>
                重启
              </t-button>
            </template>
          </div>
          <div class="core-path" :title="frpsExePath">
            <span class="core-path-text">{{ frpsExePath || '尚未选择 frps 可执行文件' }}</span>
            <button v-if="frpsExePath" class="copy-btn" type="button" title="复制路径" @click="copyText(frpsExePath, '路径已复制')">
              <CopyIcon />
            </button>
          </div>
        </div>
      </div>
    </div>

    <div class="card preferences-card">
      <div class="card-head">
        <div class="card-title">更新与启动</div>
      </div>

      <div class="setting-row">
        <div class="setting-text">
          <div class="setting-title">自动检查 Frp 更新</div>
          <div class="setting-desc">启动应用时在后台检测当前运行模式是否有新版本</div>
        </div>
        <t-switch
          :value="state.settings.autoCheckUpdate"
          @change="(value: any) => toggleSetting('autoCheckUpdate', !!value)"
        />
      </div>

      <div class="setting-row">
        <div class="setting-text">
          <div class="setting-title">自动检查 FrpUI 更新</div>
          <div class="setting-desc">启动应用时检查客户端自身是否有新版本</div>
        </div>
        <t-switch
          :value="state.settings.autoCheckAppUpdate"
          @change="(value: any) => toggleSetting('autoCheckAppUpdate', !!value)"
        />
      </div>

      <div class="setting-row">
        <div class="setting-text">
          <div class="setting-title">启动 FrpUI 后自动启动 Frp</div>
          <div class="setting-desc">根据运行模式，自动启动已启用的 frpc / frps 内核</div>
        </div>
        <t-switch
          :value="state.settings.autoStartFrpc || state.settings.autoStartFrps"
          @change="(value: any) => toggleAutoStart(!!value)"
        />
      </div>

      <div class="setting-row">
        <div class="setting-text">
          <div class="setting-title">开机自动启动 FrpUI</div>
          <div class="setting-desc">登录 Windows 后在后台启动 FrpUI，并显示在系统托盘</div>
        </div>
        <t-switch
          :value="state.settings.autoStartApp"
          @change="(value: any) => toggleSetting('autoStartApp', !!value)"
        />
      </div>

      <div class="setting-row column">
        <div class="setting-title">下载加速</div>
        <div class="proxy-input">
          <t-select
            v-model="proxyMode"
            class="proxy-select"
            size="small"
            :options="proxyModeOptions"
            @change="commitProxyMode"
          />
          <t-input
            v-model="proxyText"
            size="small"
            :placeholder="proxyMode === 'proxy' ? 'http://127.0.0.1:7890' : 'https://gh.ifeng369.top/'"
            clearable
            @blur="commitProxy"
            @enter="commitProxy"
          />
          <t-button class="proxy-save" variant="outline" size="small" @click="commitProxy">保存</t-button>
        </div>
        <div class="setting-desc download-desc">frpc 版本、FrpUI 客户端和 NAS FPK 下载使用该加速方式；前缀模式留空时使用 GitHub 直连</div>
      </div>

      <div class="path-list">
        <div class="path-row">
          <span class="path-label">数据目录</span>
          <span class="path-value" :title="state.info?.dataDir">{{ shortPath(state.info?.dataDir ?? '') }}</span>
          <t-button variant="text" theme="primary" size="small" @click="copyText(state.info?.dataDir ?? '')">
            复制
          </t-button>
          <t-button variant="text" theme="primary" size="small" @click="openDataDir">打开</t-button>
        </div>
        <div class="path-row">
          <span class="path-label">日志文件</span>
          <span class="path-value" :title="state.info?.logPath">{{ shortPath(state.info?.logPath ?? '') }}</span>
          <t-button variant="text" theme="primary" size="small" @click="copyText(state.info?.logPath ?? '')">
            复制
          </t-button>
          <t-button variant="text" theme="primary" size="small" @click="openLogFile">打开</t-button>
        </div>
      </div>
    </div>
  </section>
</template>

<style scoped>
.settings-view {
  display: flex;
  flex-direction: column;
  gap: 14px;
  padding-bottom: 4px;
}

.mode-card {
  display: flex;
  align-items: center;
  justify-content: space-between;
  gap: 20px;
  padding: 14px 16px;
}
.mode-title { font-size: 14px; font-weight: 600; color: #1f2329; }
.mode-desc { margin-top: 3px; font-size: 12px; color: #8a94a6; }
.mode-options { display: flex; align-items: center; gap: 18px; }

.view-head {
  display: flex;
  align-items: flex-start;
  justify-content: space-between;
  padding: 2px 2px 0;
}

.view-head h2 {
  margin: 0;
  font-size: 19px;
  font-weight: 600;
  color: var(--text-1);
}

.view-head p {
  margin: 4px 0 0;
  font-size: 12.5px;
  color: var(--text-3);
}

.update-banner {
  display: flex;
  align-items: center;
  gap: 14px;
  padding: 14px 18px;
  border: 1px solid #d7e3ff;
  border-radius: 12px;
  background: linear-gradient(90deg, #f4f7ff 0%, #eef3ff 100%);
}

.update-icon {
  width: 38px;
  height: 38px;
  flex: none;
  display: grid;
  place-items: center;
  border-radius: 11px;
  background: #fff;
  color: var(--brand);
  font-size: 20px;
  box-shadow: 0 3px 10px rgba(47, 84, 235, 0.1);
}

.update-text {
  flex: 1;
  min-width: 0;
}

.update-title {
  font-size: 13.5px;
  font-weight: 600;
  color: #23387e;
}

.update-desc {
  margin-top: 3px;
  font-size: 12px;
  color: #5972b8;
}

.core-card,
.frps-core-card {
  display: flex;
  flex-direction: column;
  align-items: stretch;
  gap: 12px;
  padding: 18px 20px;
}

.core-left {
  display: flex;
  align-items: center;
  gap: 14px;
  min-width: 0;
}

.core-logo {
  width: 46px;
  height: 46px;
  flex: none;
  display: grid;
  place-items: center;
  border-radius: 13px;
  background: var(--brand-soft);
  color: var(--brand);
  font-size: 24px;
}

.core-info {
  min-width: 0;
}

.core-version-row {
  display: flex;
  align-items: center;
  gap: 8px;
  margin-top: 6px;
  flex-wrap: wrap;
}

.core-version-select {
  width: 168px;
}

.core-name {
  display: flex;
  align-items: center;
  gap: 8px;
  font-size: 15px;
  font-weight: 600;
  color: var(--text-1);
}

.core-name .core-status {
  margin-top: 0;
  font-weight: 400;
}

.core-version {
  padding: 1px 7px;
  border-radius: 6px;
  background: var(--brand-soft);
  color: var(--brand);
  font-size: 12px;
  font-weight: 500;
}

.core-status {
  display: flex;
  align-items: center;
  gap: 6px;
  margin-top: 4px;
  color: var(--text-3);
  font-size: 12px;
}

.status-dot {
  width: 7px;
  height: 7px;
  border-radius: 50%;
  background: #c2c9d6;
}

.status-dot.on {
  background: #00a870;
  box-shadow: 0 0 0 3px rgba(0, 168, 112, 0.12);
}

.core-meta {
  padding-left: 8px;
  border-left: 1px solid #e6eaf2;
  color: #8a94a6;
}

.core-path {
  display: flex;
  align-items: center;
  gap: 4px;
  max-width: 420px;
  margin-top: 4px;
  color: #9aa3b2;
  font-size: 11.5px;
}

.core-path-text {
  min-width: 0;
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
}

.copy-btn {
  display: inline-flex;
  align-items: center;
  justify-content: center;
  width: 16px;
  height: 16px;
  flex: none;
  padding: 0;
  border: none;
  background: transparent;
  color: #2f54eb;
  cursor: pointer;
}

.copy-btn:hover {
  color: #1d39c4;
}

.copy-btn svg {
  width: 14px;
  height: 14px;
}

.core-actions {
  display: flex;
  align-items: center;
  flex-wrap: wrap;
  justify-content: flex-start;
  gap: 8px;
  flex: none;
}

@media (max-width: 900px) {
  .core-card {
    flex-direction: column;
    align-items: stretch;
    gap: 12px;
    padding: 14px 16px;
  }

  .core-left {
    align-items: flex-start;
  }

  .core-info {
    flex: 1 1 0;
  }

  .core-name,
  .core-status {
    flex-wrap: wrap;
  }

  .core-path {
    max-width: 100%;
  }

  .core-actions {
    justify-content: flex-start;
  }
}

.versions-card {
  padding: 17px 20px 12px;
}

.card-head {
  display: flex;
  align-items: center;
  justify-content: space-between;
  gap: 16px;
  min-height: 28px;
  margin-bottom: 10px;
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
  gap: 4px;
}

.release-error {
  display: flex;
  align-items: center;
  justify-content: space-between;
  margin-bottom: 10px;
  padding: 9px 12px;
  border-radius: 8px;
  background: #fff1f0;
  color: #d54941;
  font-size: 12.5px;
}

.versions-loading {
  display: grid;
  place-items: center;
  min-height: 160px;
}

.version-list {
  display: flex;
  flex-direction: column;
}

.version-row {
  display: flex;
  align-items: center;
  justify-content: space-between;
  gap: 16px;
  padding: 12px 10px;
  border-bottom: 1px solid #f2f4f8;
  border-radius: 8px;
  transition: background 0.15s;
}

.version-row:hover {
  background: #fafbfe;
}

.version-row.active {
  background: #f7f9ff;
}

.version-main {
  min-width: 0;
}

.version-title {
  display: flex;
  align-items: center;
  flex-wrap: wrap;
  gap: 6px;
}

.version-num {
  font-size: 13.5px;
  font-weight: 600;
  color: var(--text-1);
}

.version-meta {
  display: flex;
  align-items: center;
  gap: 6px;
  margin-top: 4px;
  color: var(--text-3);
  font-size: 11.5px;
}

.dot {
  color: #ccd3df;
}

.version-actions {
  display: flex;
  align-items: center;
  gap: 8px;
  flex: none;
}

.download-progress {
  width: 220px;
}

.progress-head {
  display: flex;
  align-items: center;
  justify-content: space-between;
  margin-bottom: 3px;
  color: var(--text-2);
  font-size: 11.5px;
}

.cancel-download {
  border: none;
  background: transparent;
  color: var(--brand);
  font-size: 11.5px;
  cursor: pointer;
  padding: 0;
}

.download-progress :deep(.t-progress__bar) {
  border-radius: 6px;
}

.active-mark {
  display: inline-flex;
  align-items: center;
  gap: 4px;
  color: #00a870;
  font-size: 12px;
}

.delete-version {
  display: grid;
  place-items: center;
  width: 26px;
  height: 26px;
  border: none;
  border-radius: 6px;
  background: transparent;
  color: #e34d59;
  font-size: 16px;
  cursor: pointer;
}

.delete-version:hover {
  background: #fff0f0;
}

.empty-versions {
  display: flex;
  flex-direction: column;
  align-items: center;
  gap: 7px;
  padding: 32px 16px;
  color: var(--text-3);
}

.empty-versions .empty-icon {
  font-size: 34px;
  color: #9db4ff;
  margin-bottom: 4px;
}

.empty-title {
  font-size: 13.5px;
  font-weight: 600;
  color: var(--text-2);
}

.empty-desc {
  margin-bottom: 6px;
  font-size: 12px;
}

.versions-foot {
  display: flex;
  align-items: center;
  justify-content: space-between;
  padding-top: 10px;
  color: var(--text-3);
  font-size: 11.5px;
}

.versions-foot a {
  display: inline-flex;
  align-items: center;
  gap: 4px;
  color: var(--brand);
}

.preferences-card {
  padding: 17px 20px 8px;
}

.setting-row {
  display: flex;
  align-items: center;
  justify-content: space-between;
  gap: 20px;
  padding: 13px 0;
  border-bottom: 1px solid #f2f4f8;
}

.setting-row.column {
  flex-direction: column;
  align-items: stretch;
  gap: 10px;
}

.setting-row:last-of-type {
  border-bottom: none;
}

.setting-title {
  font-size: 13px;
  color: var(--text-1);
}

.setting-desc {
  margin-top: 3px;
  font-size: 11.5px;
  line-height: 1.6;
  color: var(--text-3);
}

.proxy-input {
  display: flex;
  align-items: center;
  gap: 8px;
  max-width: 410px;
}

.proxy-save {
  padding-left: 17px;
  padding-right: 17px;
}

.download-desc {
  margin-top: 0;
}

.proxy-select {
  width: 104px;
  flex: none;
}

.path-list {
  padding: 8px 0 6px;
  border-top: 1px solid #f2f4f8;
}

.path-row {
  display: flex;
  align-items: center;
  gap: 8px;
  padding: 5px 0;
}

.path-label {
  width: 68px;
  flex: none;
  color: var(--text-2);
  font-size: 12px;
}

.path-value {
  flex: 1;
  overflow: hidden;
  color: var(--text-3);
  font-size: 11.5px;
  text-overflow: ellipsis;
  white-space: nowrap;
}
</style>

<script setup lang="ts">
import { computed, onMounted, ref, watch } from 'vue';
import { DialogPlugin, MessagePlugin } from 'tdesign-vue-next';
import {
  CheckCircleIcon,
  CloudDownloadIcon,
  CopyIcon,
  DeleteIcon,
  FolderIcon,
  LogoGithubIcon,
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
  importLocalFrpc,
  isActive,
  loadReleases,
  removeVersion,
  restartFrpc,
  startFrpc,
  state,
  stopFrpc,
  updateSettings
} from '@/stores/app';
import { api } from '@/api/bridge';
import { compareVersions, formatBytes, formatDate, shortPath } from '@/utils/format';
import type { FrpcRelease, InstalledVersion } from '@/types';

interface VersionRow {
  version: string;
  release?: FrpcRelease;
  installed?: InstalledVersion;
  active: boolean;
  latest: boolean;
}

const proxyText = ref(state.settings.downloadProxy);
watch(
  () => state.settings.downloadProxy,
  (value) => {
    if (value !== proxyText.value) proxyText.value = value;
  }
);

const rows = computed<VersionRow[]>(() => {
  const map = new Map<string, VersionRow>();

  for (const release of state.releases.slice(0, 3)) {
    map.set(release.version, {
      version: release.version,
      release,
      active: isActive(release.version),
      latest: state.latestRelease?.version === release.version
    });
  }

  for (const installed of state.installed) {
    const existing = map.get(installed.version);
    if (existing) {
      existing.installed = installed;
      existing.active = isActive(installed.version);
    } else {
      map.set(installed.version, {
        version: installed.version,
        installed,
        active: isActive(installed.version),
        latest: false
      });
    }
  }

  return [...map.values()].sort((a, b) => compareVersions(b.version, a.version));
});

const currentVersion = computed(() => state.activeVersion);
const activeEntry = computed(() => state.installed.find((v) => v.active) ?? null);
const exePath = computed(() => state.frpc.exePath ?? activeEntry.value?.path ?? '');
const updateRelease = computed(() => state.update?.latest ?? null);
const showUpdate = computed(() => !!state.update?.hasUpdate && !!updateRelease.value);

const DEFAULT_DOWNLOAD_PROXY = 'https://gh.ifeng369.top/';

function commitProxy() {
  const value = proxyText.value.trim() || DEFAULT_DOWNLOAD_PROXY;
  proxyText.value = value;
  if (value === state.settings.downloadProxy) return;
  void updateSettings({ downloadProxy: value });
}

function toggleSetting(
  key: 'autoCheckUpdate' | 'autoCheckAppUpdate' | 'autoStartFrpc' | 'autoStartApp',
  value: boolean
) {
  void updateSettings({ [key]: value } as any);
}

function progressOf(version: string) {
  return state.downloads[version];
}

function isDownloading(version: string) {
  const progress = state.downloads[version];
  return !!progress && (progress.phase === 'downloading' || progress.phase === 'extracting');
}

function confirmRemove(row: VersionRow) {
  const dialog = DialogPlugin.confirm({
    header: '删除 frpc 版本',
    body: `确定删除 frpc v${row.version} 吗？本地程序文件将被移除。`,
    theme: 'warning',
    confirmBtn: '删除',
    cancelBtn: '取消',
    onConfirm: async () => {
      dialog.destroy();
      await removeVersion(row.version);
    },
    onCancel: () => dialog.destroy(),
    onClose: () => dialog.destroy()
  });
}

async function handleDownload(release: FrpcRelease) {
  await downloadRelease(release);
}

function openRepo() {
  void api.openExternal('https://github.com/fatedier/frp');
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
        <p>管理 frpc 核心版本、更新与启动行为</p>
      </div>
      <t-button variant="outline" size="small" :loading="state.checkingUpdate" @click="checkUpdate(false, true)">
        <template #icon><RefreshIcon /></template>
        检查更新
      </t-button>
    </div>

    <div v-if="showUpdate && updateRelease" class="update-banner">
      <div class="update-icon"><CloudDownloadIcon /></div>
      <div class="update-text">
        <div class="update-title">发现新版本 v{{ updateRelease.version }}</div>
        <div class="update-desc">
          当前版本 v{{ currentVersion }}，建议更新以获得更稳定的内网穿透体验。
        </div>
      </div>
      <t-button theme="primary" size="small" @click="handleDownload(updateRelease)">
        立即更新
      </t-button>
    </div>

    <div class="card core-card">
      <div class="core-left">
        <div class="core-logo"><CloudDownloadIcon /></div>
        <div class="core-info">
          <div class="core-name">
            frpc 核心
            <span class="core-version">{{ currentVersion ? `v${currentVersion}` : '未安装' }}</span>
          </div>
          <div class="core-status">
            <span class="status-dot" :class="{ on: state.frpc.running }"></span>
            <span>{{ state.frpc.running ? '运行中' : '未运行' }}</span>
            <span v-if="state.frpc.running && state.frpc.pid" class="core-meta">PID {{ state.frpc.pid }}</span>
            <span v-if="state.frpc.version" class="core-meta">v{{ state.frpc.version }}</span>
          </div>
          <div class="core-path" :title="exePath">{{ exePath || '尚未选择 frpc 可执行文件' }}</div>
        </div>
      </div>

      <div class="core-actions">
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
        <t-button
          v-else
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
          :disabled="!state.frpc.running"
          @click="restartFrpc"
        >
          <template #icon><RollbackIcon /></template>
          重启
        </t-button>
        <t-button variant="outline" size="small" @click="copyText(exePath, '路径已复制')">
          <template #icon><CopyIcon /></template>
          复制路径
        </t-button>
        <t-button variant="outline" size="small" @click="importLocalFrpc">导入本地 frpc</t-button>
      </div>
    </div>

    <div class="card versions-card">
      <div class="card-head">
        <div class="card-title">
          frpc 版本管理
          <span v-if="rows.length" class="count">{{ rows.length }}</span>
        </div>
        <div class="head-actions">
          <t-button
            variant="text"
            theme="primary"
            size="small"
            :loading="state.loadingReleases"
            @click="loadReleases(true)"
          >
            <template #icon><RefreshIcon /></template>
            刷新列表
          </t-button>
          <t-button variant="text" theme="primary" size="small" @click="importLocalFrpc">
            <template #icon><FolderIcon /></template>
            导入本地
          </t-button>
        </div>
      </div>

      <div v-if="state.releasesError" class="release-error">
        <span>{{ state.releasesError }}</span>
        <t-button variant="text" theme="primary" size="small" @click="loadReleases(true)">重试</t-button>
      </div>

      <div v-if="state.loadingReleases && !rows.length" class="versions-loading">
        正在获取版本列表...
      </div>

      <div v-else class="version-list">
        <div v-for="row in rows" :key="row.version" class="version-row" :class="{ active: row.active }">
          <div class="version-main">
            <div class="version-title">
              <span class="version-num">v{{ row.version }}</span>
              <t-tag v-if="row.latest" theme="primary" variant="light" size="small">最新</t-tag>
              <t-tag v-if="row.active" theme="success" variant="light" size="small">当前使用</t-tag>
              <t-tag v-else-if="row.installed" theme="default" variant="light" size="small">已安装</t-tag>
              <t-tag v-if="row.release?.prerelease" theme="warning" variant="light" size="small">预发布</t-tag>
            </div>
            <div class="version-meta">
              <span>{{ row.release ? formatDate(row.release.publishedAt) : '本地导入' }}</span>
              <span class="dot">·</span>
              <span>{{ formatBytes(row.release?.size ?? row.installed?.size ?? 0) }}</span>
              <span class="dot">·</span>
              <span>Windows x64</span>
            </div>
          </div>

          <div class="version-actions">
            <div v-if="isDownloading(row.version)" class="download-progress">
              <div class="progress-head">
                <span>
                  {{ progressOf(row.version)?.phase === 'extracting' ? '正在解压...' : '下载中' }}
                  {{ progressOf(row.version)?.percent ?? 0 }}%
                </span>
                <button class="cancel-download" type="button" @click="cancelDownload(row.version)">取消</button>
              </div>
              <t-progress
                :percentage="progressOf(row.version)?.percent ?? 0"
                :label="false"
                theme="line"
                :stroke-width="6"
              />
            </div>

            <template v-else>
              <t-button
                v-if="!row.installed && row.release"
                variant="outline"
                theme="primary"
                size="small"
                @click="handleDownload(row.release)"
              >
                <template #icon><CloudDownloadIcon /></template>
                下载
              </t-button>

              <t-button
                v-if="row.installed && !row.active"
                variant="text"
                theme="primary"
                size="small"
                @click="activateVersion(row.version)"
              >
                使用
              </t-button>

              <span v-if="row.active" class="active-mark"><CheckCircleIcon /> 使用中</span>

              <button
                v-if="row.installed && !row.active"
                class="delete-version"
                type="button"
                title="删除该版本"
                @click="confirmRemove(row)"
              >
                <DeleteIcon />
              </button>
            </template>
          </div>
        </div>

        <div v-if="!rows.length" class="empty-versions">
          <CloudDownloadIcon class="empty-icon" />
          <div class="empty-title">还没有可用的 frpc 版本</div>
          <div class="empty-desc">点击「刷新列表」从 GitHub 获取版本，或导入本地已下载的 frpc。</div>
          <t-button theme="primary" size="small" @click="loadReleases(true)">刷新列表</t-button>
        </div>
      </div>

      <div class="versions-foot">
        <span>版本来自 GitHub · fatedier/frp</span>
        <a @click="openRepo">
          <LogoGithubIcon />
          查看发布页
        </a>
      </div>
    </div>

    <div class="card preferences-card">
      <div class="card-head">
        <div class="card-title">更新与启动</div>
      </div>

      <div class="setting-row">
        <div class="setting-text">
          <div class="setting-title">自动检查 frpc 更新</div>
          <div class="setting-desc">启动应用时在后台检查是否发布了新版本</div>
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
          <div class="setting-title">启动 FrpUI 后自动启动 frpc</div>
          <div class="setting-desc">应用启动完成后自动连接 frps，开始内网穿透</div>
        </div>
        <t-switch
          :value="state.settings.autoStartFrpc"
          @change="(value: any) => toggleSetting('autoStartFrpc', !!value)"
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
        <div class="setting-text">
          <div class="setting-title">下载加速前缀</div>
          <div class="setting-desc">frpc 版本列表与下载、FrpUI 客户端更新都会使用该前缀</div>
        </div>
        <div class="proxy-input">
          <t-input
            v-model="proxyText"
            placeholder="https://gh.ifeng369.top/"
            clearable
            @blur="commitProxy"
            @enter="commitProxy"
          />
          <t-button variant="outline" size="small" @click="commitProxy">保存</t-button>
        </div>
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

.core-card {
  display: flex;
  align-items: center;
  justify-content: space-between;
  gap: 18px;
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

.core-name {
  display: flex;
  align-items: center;
  gap: 8px;
  font-size: 15px;
  font-weight: 600;
  color: var(--text-1);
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
  max-width: 420px;
  margin-top: 4px;
  overflow: hidden;
  color: #9aa3b2;
  font-size: 11.5px;
  text-overflow: ellipsis;
  white-space: nowrap;
}

.core-actions {
  display: flex;
  align-items: center;
  flex-wrap: wrap;
  justify-content: flex-end;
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
  max-width: 560px;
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

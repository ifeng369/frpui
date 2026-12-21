import { reactive } from 'vue';
import { DialogPlugin, MessagePlugin } from 'tdesign-vue-next';
import { api, isHttpMode, on } from '@/api/bridge';
import type {
  AppInfo,
  AppSettings,
  AppUpdateProgress,
  AppUpdateResult,
  ConfigSnapshot,
  DownloadProgress,
  FrpcRelease,
  FrpcState,
  FrpsChannel,
  FrpsConfig,
  InstalledVersion,
  LogLine,
  PageKey,
  ProxyConfig,
  ServerConfig,
  UpdateResult
} from '@/types';
import { compareVersions, errorMessage } from '@/utils/format';

const pages: PageKey[] = ['tunnel', 'settings', 'about'];

function initialPage(): PageKey {
  const hash = window.location.hash.replace(/^#\/?/, '').split('?')[0];
  return (pages.find((p) => p === hash) ?? 'tunnel') as PageKey;
}

export const state = reactive({
  ready: false,
  initError: '',
  info: null as AppInfo | null,
  page: initialPage(),
  server: { addr: '', port: 7000, token: '' } as ServerConfig,
  proxies: [] as ProxyConfig[],
  settings: {
    autoCheckUpdate: true,
    autoCheckAppUpdate: true,
    autoStartFrpc: false,
    autoStartFrps: false,
    autoStartApp: false,
    downloadPrefix: 'https://gh.ifeng369.top/',
    downloadProxy: '',
    downloadMode: 'prefix'
  } as AppSettings,
  installed: [] as InstalledVersion[],
  activeVersion: null as string | null,
  installedFrps: [] as InstalledVersion[],
  activeFrpsVersion: null as string | null,
  enabledModes: { frpc: true, frps: false },
  defaultView: 'frpc' as 'frpc' | 'frps',
  mode: 'frpc' as 'frpc' | 'frps',
  frps: {
    bindAddr: '0.0.0.0',
    bindPort: 7000,
    token: '',
    vhostHttpPort: 8080,
    vhostHttpsPort: 8443,
    subdomainHost: '',
    allowPorts: '',
    maxPortsPerClient: 0,
    logLevel: 'info'
  } as FrpsConfig,
  frpsState: {
    running: false,
    pid: null,
    startedAt: null,
    version: null,
    exePath: null,
    dirty: false
  } as FrpcState,
  channels: [] as FrpsChannel[],
  frpc: {
    running: false,
    pid: null,
    startedAt: null,
    version: null,
    exePath: null,
    dirty: false
  } as FrpcState,
  releases: [] as FrpcRelease[],
  releasesLoaded: false,
  releasesCached: false,
  releasesError: '',
  loadingReleases: false,
  checkingUpdate: false,
  update: null as UpdateResult | null,
  latestRelease: null as FrpcRelease | null,
  logs: [] as LogLine[],
  logsPath: '',
  logOpen: false,
  logTarget: 'frpc' as 'frpc' | 'frps',
  downloads: {} as Record<string, DownloadProgress>,
  downloadTargets: {} as Record<string, 'frpc' | 'frps' | 'all'>,
  busy: { start: false, stop: false, restart: false, save: false },
  appUpdate: null as AppUpdateResult | null,
  appUpdateChecking: false,
  appUpdateProgress: null as AppUpdateProgress | null,
  appUpdatePath: '',
  maximized: false
});

let initialized = false;

function applySnapshot(snapshot: ConfigSnapshot) {
  state.server = { ...snapshot.server };
  state.proxies = (snapshot.proxies ?? []).map((p) => ({
    ...p,
    customDomains: [...(p.customDomains ?? [])]
  }));
  state.settings = { ...snapshot.settings };
  state.installed = snapshot.installed ?? [];
  state.activeVersion = snapshot.activeVersion;
  state.installedFrps = snapshot.installedFrps ?? [];
  state.activeFrpsVersion = snapshot.activeFrpsVersion;
  state.frps = { ...snapshot.frps };
  state.enabledModes = { ...snapshot.enabledModes };
  state.defaultView = snapshot.defaultView === 'frps' ? 'frps' : 'frpc';
  state.mode =
    state.enabledModes.frps && !state.enabledModes.frpc
      ? 'frps'
      : state.enabledModes.frps && state.defaultView === 'frps'
        ? 'frps'
        : 'frpc';
  state.channels = snapshot.channels ?? [];
  state.frpc = snapshot.frpcState;
  state.frpsState = snapshot.frpsState;
  state.maximized = !!snapshot.window?.maximized;
}

function bindEvents() {
  on('frpc.state', (next: FrpcState) => {
    state.frpc = next;
  });

  on('frps.state', (next: FrpcState) => {
    state.frpsState = next;
  });

  on('frps.channels', (next: FrpsChannel[] | { channels?: FrpsChannel[] }) => {
    state.channels = Array.isArray(next) ? next : next?.channels ?? [];
  });

  on('frpc.log', (line: LogLine) => {
    state.logs.push(line);
    if (state.logs.length > 1000) state.logs.splice(0, state.logs.length - 1000);
  });

  on('frpc.vhostUnsupported', (payload: { proxies?: { id: string }[]; message?: string }) => {
    const ids = new Set((payload?.proxies ?? []).map((proxy) => proxy.id));
    if (ids.size > 0) {
      for (const proxy of state.proxies) {
        if (ids.has(proxy.id)) proxy.enabled = false;
      }
    }
    MessagePlugin.warning({
      content: payload?.message || 'frps 未开启 vhostHTTPPort，已自动停用 HTTP/HTTPS 代理',
      duration: 8000
    });
  });

  on('frpc.download', (progress: DownloadProgress) => {
    state.downloads[progress.version] = progress;
  });

  on('window.state', (payload: { maximized: boolean }) => {
    state.maximized = !!payload.maximized;
  });

  on('app.updateProgress', (progress: AppUpdateProgress) => {
    state.appUpdateProgress = progress;
  });

  let exitDialogOpen = false;
  on('app.exitRequest', () => {
    if (exitDialogOpen) return;
    exitDialogOpen = true;

    let settled = false;
    const dialog = DialogPlugin.confirm({
      header: '退出确认',
      body: 'frpc 正在运行，退出后内网穿透将中断。确定要退出 FrpUI 吗？',
      theme: 'warning',
      placement: 'center',
      confirmBtn: '退出',
      cancelBtn: '取消',
      onConfirm: () => finishExit(true),
      onCancel: () => finishExit(false),
      onClose: () => finishExit(false)
    });

    function finishExit(confirmed: boolean) {
      if (settled) return;
      settled = true;
      exitDialogOpen = false;
      dialog.destroy();
      void (confirmed ? api.windowConfirmClose() : api.windowCancelClose());
    }
  });
}

export async function initApp() {
  if (initialized) return;
  initialized = true;
  bindEvents();

  window.addEventListener('hashchange', () => {
    const next = window.location.hash.replace(/^#\/?/, '').split('?')[0];
    if (pages.includes(next as PageKey)) state.page = next as PageKey;
  });

  try {
    state.info = await api.info();
    state.maximized = state.info.maximized;
    applySnapshot(await api.config());
    state.ready = true;

    const ready = await api.ready();
    if (ready?.error) {
      MessagePlugin.warning({
        content: `frpc 自动启动失败：${ready.error}`,
        duration: 5000
      });
    }

    if (state.settings.autoCheckUpdate) {
      void checkUpdate(true, false);
    }
    if (state.settings.autoCheckAppUpdate) {
      void checkAppUpdate(false);
    }
  } catch (error) {
    state.initError = errorMessage(error);
    MessagePlugin.error({
      content: `初始化失败：${state.initError}`,
      duration: 6000
    });
  }
}

export function navigate(page: PageKey) {
  state.page = page;
  if (window.location.hash !== `#/${page}`) {
    window.history.replaceState(null, '', `#/${page}`);
  }
}

export async function persist(restartIfRunning = false) {
  state.busy.save = true;
  try {
    const result = await api.saveConfig({
      server: { ...state.server, port: Number(state.server.port) || 7000 },
      proxies: state.proxies.map((p) => ({ ...p, customDomains: [...p.customDomains] })),
      settings: { ...state.settings },
      restartIfRunning
    });

    if (result.state) state.frpc = result.state;
    if (result.restartError && !result.restartError.includes('请至少启用一个代理')) {
      MessagePlugin.warning({
        content: `配置已保存，但 frpc 重启失败：${result.restartError}`,
        duration: 6000
      });
    }
    return result;
  } finally {
    state.busy.save = false;
  }
}

export async function saveServer(silent = true): Promise<boolean> {
  try {
    await persist(false);
    return true;
  } catch (error) {
    if (!silent) MessagePlugin.error(errorMessage(error));
    return false;
  }
}

export async function updateProxies(
  next: ProxyConfig[],
  options: { restart?: boolean; toast?: string } = {}
): Promise<boolean> {
  const previous = state.proxies;
  state.proxies = next;

  try {
    await persist(options.restart !== false);
    if (options.toast) MessagePlugin.success(options.toast);
    return true;
  } catch (error) {
    state.proxies = previous;
    MessagePlugin.error(errorMessage(error));
    return false;
  }
}

export async function toggleProxy(proxy: ProxyConfig, enabled: boolean) {
  const next = state.proxies.map((p) => (p.id === proxy.id ? { ...p, enabled } : p));
  const saved = await updateProxies(next, { restart: true });
  // 启用代理时若 frpc 客户端未运行，则同步启动，避免只保存配置却不生效。
  if (saved && enabled && !state.frpc.running) {
    await startFrpc();
  }
}

export async function updateSettings(patch: Partial<AppSettings>) {
  const previous = { ...state.settings };
  Object.assign(state.settings, patch);
  try {
    await persist(false);
    return true;
  } catch (error) {
    state.settings = previous;
    MessagePlugin.error(errorMessage(error));
    return false;
  }
}

export function setMode(mode: 'frpc' | 'frps') {
  state.mode = mode;
  state.defaultView = mode;
  void api.saveConfig({ defaultView: mode, restartIfRunning: false }).catch(() => {});
}

export async function updateModes(frpc: boolean, frps: boolean) {
  if (!frpc && !frps) {
    MessagePlugin.warning('客户端和服务端至少启用一个');
    return false;
  }
  try {
    const result = await api.setModes(frpc, frps);
    state.enabledModes = { ...result.enabledModes };
    state.defaultView = result.defaultView;
    if (!frps && state.mode === 'frps') state.mode = 'frpc';
    if (!frpc && state.mode === 'frpc') state.mode = 'frps';
    return true;
  } catch (error) {
    MessagePlugin.error(errorMessage(error));
    return false;
  }
}

export async function saveFrps(restart = false) {
  try {
    const result = await api.saveFrps({ ...state.frps }, restart);
    if (result.frpsState) state.frpsState = result.frpsState as FrpcState;
    return true;
  } catch (error) {
    MessagePlugin.error(errorMessage(error));
    return false;
  }
}

async function ensureFrpsInstalled() {
  if (state.installedFrps.length > 0) return;
  if (!state.releasesLoaded || !state.latestRelease) await loadReleases(false);
  const latest = state.latestRelease ?? state.releases.find((r) => !r.prerelease) ?? state.releases[0];
  if (!latest) throw new Error(state.releasesError || '未找到可用的 frps 版本');
  MessagePlugin.info(`未安装 frps，正在自动下载 v${latest.version}…`);
  const result = await api.download(latest, 'frps');
  state.installedFrps = result.installedFrps ?? state.installedFrps;
  state.activeFrpsVersion = result.activeFrpsVersion ?? state.activeFrpsVersion;
  if (result.frpsState) state.frpsState = result.frpsState;
  if (result.restartError) MessagePlugin.warning(result.restartError);
  if (!state.installedFrps.length) {
    const versions = await api.frpsVersions();
    state.installedFrps = versions.installed;
    state.activeFrpsVersion = versions.activeVersion;
  }
}

export async function startFrps() {
  if (state.busy.start) return;
  state.busy.start = true;
  try {
    await saveFrps(false);
    await ensureFrpsInstalled();
    state.frpsState = await api.frpsStart();
  } catch (error) {
    MessagePlugin.error({ content: errorMessage(error), duration: 6000 });
  } finally {
    state.busy.start = false;
  }
}

export async function stopFrps() {
  if (state.busy.stop) return;
  state.busy.stop = true;
  try {
    state.frpsState = await api.frpsStop();
  } catch (error) {
    MessagePlugin.error(errorMessage(error));
  } finally {
    state.busy.stop = false;
  }
}

export async function restartFrps() {
  if (state.busy.restart) return;
  state.busy.restart = true;
  try {
    await saveFrps(false);
    state.frpsState = await api.frpsRestart();
  } catch (error) {
    MessagePlugin.error(errorMessage(error));
  } finally {
    state.busy.restart = false;
  }
}

export async function toggleChannel(channel: FrpsChannel, enabled: boolean) {
  const previous = channel.disabled;
  channel.disabled = !enabled;
  try {
    const next = await api.setChannelEnabled(channel.name, enabled);
    Object.assign(channel, next);
    MessagePlugin.success(enabled ? '通道已启用' : '通道已停用');
  } catch (error) {
    channel.disabled = previous;
    MessagePlugin.error(errorMessage(error));
  }
}

export async function deleteChannel(name: string, force = false) {
  try {
    await api.deleteChannel(name, force);
    state.channels = state.channels.filter((channel) => channel.name !== name);
    MessagePlugin.success('通道已删除');
    return true;
  } catch (error) {
    MessagePlugin.error(errorMessage(error));
    return false;
  }
}

async function ensureFrpcInstalled() {
  if (state.installed.length > 0) return;

  if (!state.releasesLoaded || !state.latestRelease) {
    await loadReleases(false);
  }
  const latest =
    state.latestRelease ??
    state.releases.find((release) => !release.prerelease) ??
    state.releases[0];
  if (!latest) {
    throw new Error(state.releasesError || '未找到可用的 frpc 版本，请检查网络后重试');
  }

  MessagePlugin.info({
    content: `未安装 frpc，正在自动下载 v${latest.version}…`,
    duration: 4000
  });
  state.downloadTargets[latest.version] = 'frpc';
  state.downloads[latest.version] = {
    version: latest.version,
    phase: 'downloading',
    received: 0,
    total: latest.size,
    percent: 0
  };

  try {
    const result = await api.download(latest, 'frpc');
    state.installed = result.installed;
    state.activeVersion = result.activeVersion;
    if (result.frpcState) state.frpc = result.frpcState;
    if (result.restartError) MessagePlugin.warning(result.restartError);
    MessagePlugin.success(`frpc v${result.version} 安装完成，正在启动…`);
  } finally {
    window.setTimeout(() => {
      delete state.downloads[latest.version];
      delete state.downloadTargets[latest.version];
    }, 1200);
  }
}

export async function startFrpc() {
  if (state.busy.start) return;
  state.busy.start = true;
  try {
    await persist(false);
    await ensureFrpcInstalled();
    state.frpc = await api.start();
  } catch (error) {
    MessagePlugin.error({ content: errorMessage(error), duration: 6000 });
  } finally {
    state.busy.start = false;
  }
}

export async function stopFrpc() {
  if (state.busy.stop) return;
  state.busy.stop = true;
  try {
    state.frpc = await api.stop();
  } catch (error) {
    MessagePlugin.error({ content: errorMessage(error), duration: 6000 });
  } finally {
    state.busy.stop = false;
  }
}

export async function restartFrpc() {
  if (state.busy.restart) return;
  state.busy.restart = true;
  try {
    await persist(false);
    state.frpc = await api.restart();
  } catch (error) {
    MessagePlugin.error({ content: errorMessage(error), duration: 6000 });
  } finally {
    state.busy.restart = false;
  }
}

export async function loadReleases(force = false) {
  if (state.loadingReleases) return;
  state.loadingReleases = true;
  state.releasesError = '';
  try {
    const result = await api.releases(force);
    state.releases = result.releases;
    state.releasesCached = result.cached;
    state.latestRelease = result.latest;
    state.releasesLoaded = true;
  } catch (error) {
    state.releasesError = errorMessage(error);
  } finally {
    state.loadingReleases = false;
  }
}

export async function checkUpdate(silent = true, force = false) {
  if (state.checkingUpdate) return;
  state.checkingUpdate = true;
  try {
    const result = await api.checkUpdate(force, state.mode);
    state.update = result;
    if (!silent) {
      if (result.hasUpdate) {
        MessagePlugin.info(`发现新版本 v${result.latestVersion}`);
      } else if (result.currentVersion) {
        MessagePlugin.success('当前已是最新版本');
      } else {
        MessagePlugin.warning('尚未安装 frp 核心，请先下载一个版本');
      }
    }
  } catch (error) {
    if (!silent) MessagePlugin.error(`检查更新失败：${errorMessage(error)}`);
  } finally {
    state.checkingUpdate = false;
  }
}

export async function checkAppUpdate(manual = false) {
  if (state.appUpdateChecking) return null;
  state.appUpdateChecking = true;
  try {
    const result = await api.checkAppUpdate();
    state.appUpdate = result;
    if (manual) {
      if (result.hasUpdate) {
        MessagePlugin.info(`发现 FrpUI 新版本 v${result.latestVersion}`);
      } else {
        MessagePlugin.success('FrpUI 当前已是最新版本');
      }
    }
    return result;
  } catch (error) {
    if (manual) MessagePlugin.error(`检查更新失败：${errorMessage(error)}`);
    return null;
  } finally {
    state.appUpdateChecking = false;
  }
}

export async function downloadAppUpdate() {
  const release = state.appUpdate?.release;
  const asset = release?.asset;
  if (!release || !asset) {
    MessagePlugin.warning('当前没有可下载的更新包');
    return;
  }
  if (state.appUpdateProgress?.phase === 'downloading') return;

  state.appUpdatePath = '';
  state.appUpdateProgress = {
    version: release.version,
    phase: 'downloading',
    received: 0,
    total: asset.size,
    percent: 0
  };

  try {
    const result = await api.downloadAppUpdate(asset, release.version);
    state.appUpdatePath = result.path;
    const dialog = DialogPlugin.confirm({
      header: '安装更新',
      body: isHttpMode
        ? `FrpUI v${release.version} 安装包已下载完成，是否立即安装？安装期间页面可能短暂断开。`
        : `FrpUI v${release.version} 已下载完成，重启后自动完成安装。是否立即重启？`,
      theme: 'info',
      placement: 'center',
      confirmBtn: isHttpMode ? '立即安装' : '立即重启',
      cancelBtn: '稍后',
      onConfirm: () => {
        dialog.destroy();
        void installAppUpdate();
      },
      onCancel: () => dialog.destroy(),
      onClose: () => dialog.destroy()
    });
  } catch (error) {
    state.appUpdateProgress = {
      version: release.version,
      phase: 'error',
      received: 0,
      total: asset.size,
      percent: 0,
      error: errorMessage(error)
    };
    MessagePlugin.error({ content: `更新下载失败：${errorMessage(error)}`, duration: 6000 });
  }
}

let appUpdateInstalling = false;

async function waitForNasUpdate(target: string) {
  const start = Date.now();
  while (Date.now() - start < 180000) {
    await new Promise((resolve) => window.setTimeout(resolve, 3000));
    try {
      const info = await api.info();
      if (!target || compareVersions(info.version, target) >= 0) {
        window.location.reload();
        return;
      }
    } catch {
      /* service is restarting */
    }
  }
  MessagePlugin.warning({ content: '更新超时，请点击「更新日志」查看原因', duration: 8000 });
}

export async function installAppUpdate() {
  if (!state.appUpdatePath) {
    MessagePlugin.warning('请先下载新版本');
    return;
  }
  if (appUpdateInstalling) return;
  appUpdateInstalling = true;
  MessagePlugin.info({
    content: isHttpMode ? '正在安装更新，页面可能短暂断开…' : '正在重启并安装更新。',
    duration: 3000
  });
  try {
    await api.installAppUpdate(state.appUpdatePath);
    if (isHttpMode) {
      const target = state.appUpdate?.latestVersion ?? '';
      MessagePlugin.info({ content: '更新程序已启动，等待服务重启…', duration: 4000 });
      void waitForNasUpdate(target).finally(() => {
        appUpdateInstalling = false;
      });
      return;
    }
  } catch (error) {
    MessagePlugin.error({ content: `安装更新失败：${errorMessage(error)}`, duration: 6000 });
  } finally {
    if (!isHttpMode) appUpdateInstalling = false;
  }
}

export async function downloadRelease(release: FrpcRelease, target: 'frpc' | 'frps' | 'all' = 'frpc') {
  if (state.downloads[release.version]?.phase === 'downloading') return;

  state.downloadTargets[release.version] = target;
  state.downloads[release.version] = {
    version: release.version,
    phase: 'downloading',
    received: 0,
    total: release.size,
    percent: 0
  };

  try {
    const result = await api.download(release, target);
    state.installed = result.installed;
    state.activeVersion = result.activeVersion;
    if (result.installedFrps) state.installedFrps = result.installedFrps;
    if (result.activeFrpsVersion) state.activeFrpsVersion = result.activeFrpsVersion;
    if (result.frpcState) state.frpc = result.frpcState;
    if (result.frpsState) state.frpsState = result.frpsState;
    if (result.restartError) {
      MessagePlugin.warning({ content: result.restartError, duration: 6000 });
    }
    MessagePlugin.success(`frp v${result.version} 安装完成`);
    void checkUpdate(true, false);
  } catch (error) {
    MessagePlugin.error({ content: `下载失败：${errorMessage(error)}`, duration: 6000 });
  } finally {
    window.setTimeout(() => {
      delete state.downloads[release.version];
      delete state.downloadTargets[release.version];
    }, 1500);
  }
}

export async function cancelDownload(version: string) {
  try {
    await api.cancelDownload(version);
  } catch {
    /* ignore */
  }
}

export async function activateVersion(version: string) {
  const wasRunning = state.frpc.running;
  try {
    const result = await api.activate(version);
    state.installed = result.installed;
    state.activeVersion = result.activeVersion;
    if (result.state) state.frpc = result.state;
    MessagePlugin.success(wasRunning ? `已切换到 frpc v${version}，frpc 已停止` : `已切换到 frpc v${version}`);
  } catch (error) {
    MessagePlugin.error(errorMessage(error));
  }
}

export async function removeVersion(version: string) {
  try {
    const result = await api.remove(version);
    state.installed = result.installed;
    state.activeVersion = result.activeVersion;
    MessagePlugin.success(`已删除 frpc v${version}`);
  } catch (error) {
    MessagePlugin.error(errorMessage(error));
  }
}

export async function importLocalFrpc() {
  try {
    const uploaded = await api.uploadImport('frpc');
    if (uploaded) {
      state.installed = uploaded.installed;
      state.activeVersion = uploaded.activeVersion;
      MessagePlugin.success(`已导入 frpc v${uploaded.version}`);
      return;
    }
    if (isHttpMode) return;

    const result = await api.importLocal();
    if (result.cancelled) return;
    state.installed = result.installed;
    state.activeVersion = result.activeVersion;
    MessagePlugin.success(`已导入 frpc v${result.version}`);
  } catch (error) {
    MessagePlugin.error({ content: `导入失败：${errorMessage(error)}`, duration: 6000 });
  }
}

export async function copyText(text: string, label = '已复制') {
  if (!text) return;
  try {
    await api.copy(text);
    MessagePlugin.success({ content: label, duration: 1500 });
  } catch {
    MessagePlugin.error('复制失败');
  }
}

export async function openLogs(target: 'frpc' | 'frps' = 'frpc') {
  state.logTarget = target === 'frps' ? 'frps' : 'frpc';
  state.logOpen = true;
  await loadLogs();
}

export async function loadLogs(tail = 400) {
  try {
    const result = await api.logs(tail, state.logTarget);
    state.logsPath = result.path;
    state.logs = result.lines;
  } catch {
    /* ignore */
  }
}

export async function clearLogs() {
  try {
    await api.clearLogs(state.logTarget);
    state.logs = [];
    MessagePlugin.success('日志已清空');
  } catch (error) {
    MessagePlugin.error(errorMessage(error));
  }
}

export function isInstalled(version: string): boolean {
  return state.installed.some((v) => compareVersions(v.version, version) === 0);
}

export function installedEntry(version: string): InstalledVersion | undefined {
  return state.installed.find((v) => compareVersions(v.version, version) === 0);
}

export function isActive(version: string): boolean {
  return !!state.activeVersion && compareVersions(state.activeVersion, version) === 0;
}

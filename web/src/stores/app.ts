import { reactive } from 'vue';
import { DialogPlugin, MessagePlugin } from 'tdesign-vue-next';
import { api, on } from '@/api/bridge';
import type {
  AppInfo,
  AppSettings,
  AppUpdateProgress,
  AppUpdateResult,
  ConfigSnapshot,
  DownloadProgress,
  FrpcRelease,
  FrpcState,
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
    autoStartApp: false,
    downloadProxy: 'https://gh.ifeng369.top/'
  } as AppSettings,
  installed: [] as InstalledVersion[],
  activeVersion: null as string | null,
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
  downloads: {} as Record<string, DownloadProgress>,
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
  state.frpc = snapshot.frpcState;
  state.maximized = !!snapshot.window?.maximized;
}

function bindEvents() {
  on('frpc.state', (next: FrpcState) => {
    state.frpc = next;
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
    if (result.restartError) {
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
  await updateProxies(next, { restart: true });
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
  state.downloads[latest.version] = {
    version: latest.version,
    phase: 'downloading',
    received: 0,
    total: latest.size,
    percent: 0
  };

  try {
    const result = await api.download(latest);
    state.installed = result.installed;
    state.activeVersion = result.activeVersion;
    MessagePlugin.success(`frpc v${result.version} 安装完成，正在启动…`);
  } finally {
    window.setTimeout(() => {
      delete state.downloads[latest.version];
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
    MessagePlugin.success('frpc 已启动');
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
    MessagePlugin.success('frpc 已停止');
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
    MessagePlugin.success('frpc 已重启');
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
    const result = await api.checkUpdate(force);
    state.update = result;
    if (!silent) {
      if (result.hasUpdate) {
        MessagePlugin.info(`发现新版本 v${result.latestVersion}`);
      } else if (result.currentVersion) {
        MessagePlugin.success('当前已是最新版本');
      } else {
        MessagePlugin.warning('尚未安装 frpc，请先下载一个版本');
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
    MessagePlugin.success(`FrpUI v${release.version} 更新包已下载`);
    const dialog = DialogPlugin.confirm({
      header: '安装更新',
      body: `FrpUI v${release.version} 已下载完成，重启后自动完成安装。是否立即重启？`,
      theme: 'info',
      placement: 'center',
      confirmBtn: '立即重启',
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

export async function installAppUpdate() {
  if (!state.appUpdatePath) {
    MessagePlugin.warning('请先下载更新包');
    return;
  }
  try {
    await api.installAppUpdate(state.appUpdatePath);
    MessagePlugin.info({ content: '正在重启并安装更新…', duration: 3000 });
  } catch (error) {
    MessagePlugin.error({ content: `安装更新失败：${errorMessage(error)}`, duration: 6000 });
  }
}

export async function downloadRelease(release: FrpcRelease) {
  if (state.downloads[release.version]?.phase === 'downloading') return;

  state.downloads[release.version] = {
    version: release.version,
    phase: 'downloading',
    received: 0,
    total: release.size,
    percent: 0
  };

  try {
    const result = await api.download(release);
    state.installed = result.installed;
    state.activeVersion = result.activeVersion;
    MessagePlugin.success(`frpc v${result.version} 安装完成`);
  } catch (error) {
    MessagePlugin.error({ content: `下载失败：${errorMessage(error)}`, duration: 6000 });
  } finally {
    window.setTimeout(() => {
      delete state.downloads[release.version];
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

export async function openLogs() {
  state.logOpen = true;
  await loadLogs();
}

export async function loadLogs(tail = 400) {
  try {
    const result = await api.logs(tail);
    state.logsPath = result.path;
    state.logs = result.lines;
  } catch {
    /* ignore */
  }
}

export async function clearLogs() {
  try {
    await api.clearLogs();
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

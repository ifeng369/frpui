import type {
  AppInfo,
  ConfigSnapshot,
  DownloadProgress,
  DownloadResult,
  FrpcRelease,
  FrpcState,
  FrpsChannel,
  FrpsConfig,
  InstalledVersion,
  LogLine,
  ProxyConfig,
  RefreshResult,
  ReleaseResult,
  SaveResult,
  UpdateResult,
  VersionsResult
} from '@/types';
import { mockCall } from './mock';
import { emit } from './events';
import { invoke } from '@tauri-apps/api/core';
import { listen } from '@tauri-apps/api/event';

const chromeWebview = (window as any).chrome?.webview;
const tauriInternals = (window as any).__TAURI_INTERNALS__;

export const isTauri = !!tauriInternals;
export const isNative = !!chromeWebview || isTauri;

if (isTauri) {
  void listen<{ name: string; data: any }>('bridge-event', (event) => {
    const payload = event.payload;
    if (payload && typeof payload.name === 'string') {
      emit(payload.name, payload.data);
    }
  });
}

const pending = new Map<
  number,
  { resolve: (value: any) => void; reject: (reason: Error) => void; timer?: number }
>();

let seq = 0;

if (chromeWebview) {
  chromeWebview.addEventListener('message', (event: MessageEvent) => {
    const message = event.data;
    if (!message || typeof message !== 'object') return;

    if (message.type === 'rpc') {
      const entry = pending.get(message.id);
      if (!entry) return;
      pending.delete(message.id);
      if (entry.timer) window.clearTimeout(entry.timer);
      if (message.ok) entry.resolve(message.result);
      else entry.reject(new Error(message.error || '操作失败'));
      return;
    }

    if (message.type === 'event') {
      emit(message.name, message.data);
    }
  });
}

export function on(name: string, handler: Handler): () => void {
  return onEvent(name, handler);
}

function tauriCall<T>(method: string, params: any, timeoutMs: number): Promise<T> {
  const request = invoke<T>('rpc', { method, params });
  if (timeoutMs <= 0) return request;

  return new Promise<T>((resolve, reject) => {
    let settled = false;
    const timer = window.setTimeout(() => {
      if (settled) return;
      settled = true;
      reject(new Error('请求超时，请重试'));
    }, timeoutMs);

    request.then(
      (value) => {
        if (settled) return;
        settled = true;
        window.clearTimeout(timer);
        resolve(value);
      },
      (error) => {
        if (settled) return;
        settled = true;
        window.clearTimeout(timer);
        reject(error instanceof Error ? error : new Error(String(error)));
      }
    );
  });
}

export function call<T = any>(method: string, params: any = {}, timeoutMs = 30000): Promise<T> {
  if (!isNative) return mockCall(method, params) as Promise<T>;
  if (isTauri) return tauriCall<T>(method, params, timeoutMs);

  const id = ++seq;
  return new Promise<T>((resolve, reject) => {
    const entry: { resolve: (value: any) => void; reject: (reason: Error) => void; timer?: number } = {
      resolve,
      reject
    };

    if (timeoutMs > 0) {
      entry.timer = window.setTimeout(() => {
        if (!pending.has(id)) return;
        pending.delete(id);
        reject(new Error('请求超时，请重试'));
      }, timeoutMs);
    }

    pending.set(id, entry);

    try {
      chromeWebview.postMessage({ id, method, params });
    } catch (error) {
      pending.delete(id);
      if (entry.timer) window.clearTimeout(entry.timer);
      reject(error instanceof Error ? error : new Error(String(error)));
    }
  });
}

/** Fire-and-forget message (window drag/resize), no pending promise is kept. */
export function notify(method: string, params: any = {}) {
  if (!isNative) return;
  if (isTauri) {
    void invoke('rpc', { method, params }).catch(() => {
      /* ignore */
    });
    return;
  }
  try {
    chromeWebview.postMessage({ id: 0, method, params });
  } catch {
    /* ignore */
  }
}

/* Typed helpers used by the store */

export const api = {
  info: () => call<AppInfo>('app.info'),
  ready: () => call<{ autoStarted: boolean; error: string | null }>('app.ready'),
  config: () => call<ConfigSnapshot>('config.get'),
  saveConfig: (payload: any) => call<SaveResult>('config.save', payload),
  setModes: (frpc: boolean, frps: boolean) =>
    call<{ ok: boolean; enabledModes: { frpc: boolean; frps: boolean }; defaultView: 'frpc' | 'frps' }>('modes.set', { frpc, frps }),
  saveFrps: (frps: FrpsConfig, restartIfRunning = false) =>
    call<SaveResult>('config.save', { frps, restartIfRunning }),
  frpsStart: () => call<FrpcState>('frps.start', {}, 60000),
  frpsStop: () => call<FrpcState>('frps.stop', {}, 60000),
  frpsRestart: () => call<FrpcState>('frps.restart', {}, 90000),
  frpsVersions: () => call<VersionsResult>('frps.versions'),
  frpsActivate: (version: string) => call<VersionsResult>('frps.activate', { version }, 60000),
  frpsRemove: (version: string) => call<VersionsResult>('frps.remove', { version }),
  frpsImport: () => call<RefreshResult>('frps.import', {}, 0),
  channels: () => call<FrpsChannel[]>('frps.channels'),
  setChannelEnabled: (name: string, enabled: boolean) =>
    call<FrpsChannel>('frps.channel.setEnabled', { name, enabled }),
  channelDetail: (name: string) => call<FrpsChannel>('frps.channel.detail', { name }),
  deleteChannel: (name: string) => call<{ ok: boolean }>('frps.channel.delete', { name }),
  forceCloseChannel: () => call<{ ok: boolean }>('frps.channel.forceClose', {}, 90000),
  start: () => call<FrpcState>('frpc.start', {}, 60000),
  stop: () => call<FrpcState>('frpc.stop', {}, 60000),
  restart: () => call<FrpcState>('frpc.restart', {}, 90000),
  state: () => call<FrpcState>('frpc.state'),
  versions: () => call<VersionsResult>('frpc.versions'),
  activate: (version: string) => call<VersionsResult>('frpc.activate', { version }, 60000),
  remove: (version: string) => call<VersionsResult>('frpc.remove', { version }),
  importLocal: () => call<RefreshResult>('frpc.import', {}, 0),
  releases: (force = false) => call<ReleaseResult>('frpc.releases', { force }, 60000),
  checkUpdate: (force = true, target: 'frpc' | 'frps' = 'frpc') =>
    call<UpdateResult>('frpc.checkUpdate', { force, target }, 60000),
  download: (release: Pick<FrpcRelease, 'version' | 'downloadUrl' | 'size'>) =>
    call<DownloadResult>(
      'frpc.download',
      { version: release.version, url: release.downloadUrl, size: release.size },
      0
    ),
  cancelDownload: (version: string) => call<{ cancelled: boolean }>('frpc.cancelDownload', { version }),
  logs: (tail = 400, target: 'frpc' | 'frps' = 'frpc') =>
    call<{ path: string; lines: LogLine[] }>('logs.read', { tail, target }),
  clearLogs: (target: 'frpc' | 'frps' = 'frpc') => call<{ ok: boolean }>('logs.clear', { target }),
  openLogs: (target: 'frpc' | 'frps' = 'frpc') => call<{ ok: boolean }>('logs.open', { target }),
  openDataDir: () => call<{ ok: boolean }>('app.openDataDir'),
  openFolder: (which: 'data' | 'frpc' | 'logs') => call<{ ok: boolean }>('app.openFolder', { which }),
  openExternal: (url: string) => call<{ ok: boolean }>('shell.open', { url }),
  copy: (text: string) => call<{ ok: boolean }>('clipboard.write', { text }),
  windowMinimize: () => call<{ ok: boolean }>('window.minimize'),
  windowClose: () => call<{ ok: boolean }>('window.close'),
  windowConfirmClose: () => call<{ ok: boolean }>('window.confirmClose'),
  windowCancelClose: () => call<{ ok: boolean }>('window.cancelClose'),
  windowState: () => call<{ maximized: boolean }>('window.state'),
  trayHide: () => call<{ ok: boolean }>('tray.hide', {}, 5000),
  trayShowMain: () => call<{ ok: boolean }>('tray.showMain', {}, 5000),
  trayQuit: () => call<{ ok: boolean }>('tray.quit', {}, 5000),
  checkAppUpdate: () => call<import('@/types').AppUpdateResult>('app.update.check', {}, 60000),
  downloadAppUpdate: (asset: import('@/types').AppUpdateAsset, version: string) =>
    call<import('@/types').AppUpdateDownloadResult>(
      'app.update.download',
      {
        version,
        name: asset.name,
        url: asset.url,
        sha256: asset.sha256,
        size: asset.size
      },
      0
    ),
  installAppUpdate: (path: string) =>
    call<{ ok: boolean; restarting: boolean }>('app.update.install', { path }, 30000)
};

import { on as onEvent } from './events';

type Handler = (data: any) => void;

/** Typed helpers used by the store */

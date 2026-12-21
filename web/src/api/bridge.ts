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
const httpBase = (() => {
  const path = window.location.pathname;
  if (path.endsWith('/')) return path;
  if (path.endsWith('/index.html')) return path.slice(0, -'index.html'.length);
  if (!path.includes('.')) return `${path}/`;
  return path.slice(0, path.lastIndexOf('/') + 1);
})();

const httpMode =
  !chromeWebview &&
  !tauriInternals &&
  /^https?:$/.test(window.location.protocol) &&
  !['5173', '4173'].includes(window.location.port);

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

if (httpMode) {
  const source = new EventSource(`${httpBase}api/events`);
  source.onmessage = (event) => {
    try {
      const payload = JSON.parse(event.data);
      if (payload && typeof payload.name === 'string') {
        emit(payload.name, payload.data);
      }
    } catch {
      /* ignore malformed events */
    }
  };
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

async function httpCall<T>(method: string, params: any, timeoutMs: number): Promise<T> {  const controller = new AbortController();
  const timer =
    timeoutMs > 0
      ? window.setTimeout(() => controller.abort(), timeoutMs)
      : undefined;
  try {
    const response = await fetch(`${httpBase}api/rpc`, {
      method: 'POST',
      headers: { 'Content-Type': 'application/json' },
      body: JSON.stringify({ id: ++seq, method, params }),
      signal: controller.signal
    });
    const payload = await response.json().catch(() => null);
    if (!response.ok) {
      throw new Error(payload?.error || `请求失败（${response.status}）`);
    }
    if (!payload || payload.ok !== true) {
      throw new Error(payload?.error || '操作失败');
    }
    return payload.result as T;
  } catch (error) {
    if (error instanceof DOMException && error.name === 'AbortError') {
      throw new Error('请求超时，请重试');
    }
    throw error instanceof Error ? error : new Error(String(error));
  } finally {
    if (timer) window.clearTimeout(timer);
  }
}

export function call<T = any>(method: string, params: any = {}, timeoutMs = 30000): Promise<T> {
  if (!isNative) {
    if (httpMode) return httpCall<T>(method, params, timeoutMs);
    return mockCall(method, params) as Promise<T>;
  }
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
  if (httpMode) {
    void httpCall(method, params, 5000).catch(() => {
      /* ignore */
    });
    return;
  }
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

export const isHttpMode = httpMode;

async function pickAndUpload(target: 'frpc' | 'frps'): Promise<RefreshResult | null> {
  if (!httpMode) return null;
  const file = await new Promise<File | null>((resolve) => {
    const input = document.createElement('input');
    input.type = 'file';
    input.accept = '.zip,.exe,.tar.gz,.tgz';
    input.style.position = 'fixed';
    input.style.left = '-9999px';
    document.body.appendChild(input);

    let settled = false;
    const finish = (value: File | null) => {
      if (settled) return;
      settled = true;
      input.remove();
      resolve(value);
    };

    input.onchange = () => finish(input.files?.[0] ?? null);
    window.addEventListener(
      'focus',
      () => window.setTimeout(() => finish(input.files?.[0] ?? null), 300),
      { once: true }
    );
    input.click();
  });
  if (!file) return null;

  const response = await fetch(
    `${httpBase}api/import?target=${encodeURIComponent(target)}&filename=${encodeURIComponent(file.name)}`,
    { method: 'POST', body: file }
  );
  const payload = await response.json().catch(() => null);
  if (!response.ok || !payload?.ok) {
    throw new Error(payload?.error || `上传失败（${response.status}）`);
  }
  return payload.result as RefreshResult;
}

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
  uploadImport: (target: 'frpc' | 'frps') => pickAndUpload(target),
  channels: () => call<FrpsChannel[]>('frps.channels'),
  setChannelEnabled: (name: string, enabled: boolean) =>
    call<FrpsChannel>('frps.channel.setEnabled', { name, enabled }),
  channelDetail: (name: string) => call<FrpsChannel>('frps.channel.detail', { name }),
  deleteChannel: (name: string, force = false) =>
    call<{ ok: boolean }>('frps.channel.delete', { name, force }, 90000),
  forceCloseChannel: () => call<{ ok: boolean }>('frps.channel.forceClose', {}, 90000),
  checkProxyName: (payload: { name: string; serverAddr: string; serverPort: number; token: string }) =>
    call<{ exists: boolean }>('frpc.checkName', payload, 15000),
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
  download: (release: Pick<FrpcRelease, 'version' | 'downloadUrl' | 'size'>, target: 'frpc' | 'frps' | 'all' = 'frpc') =>
    call<DownloadResult>(
      'frpc.download',
      { version: release.version, url: release.downloadUrl, size: release.size, target },
      0
    ),
  cancelDownload: (version: string) => call<{ cancelled: boolean }>('frpc.cancelDownload', { version }),
  logs: (tail = 400, target: 'frpc' | 'frps' = 'frpc') =>
    call<{ path: string; lines: LogLine[] }>('logs.read', { tail, target }),
  clearLogs: (target: 'frpc' | 'frps' = 'frpc') => call<{ ok: boolean }>('logs.clear', { target }),
  openLogs: (target: 'frpc' | 'frps' = 'frpc') => call<{ ok: boolean }>('logs.open', { target }),
  openDataDir: () => call<{ ok: boolean }>('app.openDataDir'),
  openFolder: (which: 'data' | 'frpc' | 'logs') => call<{ ok: boolean }>('app.openFolder', { which }),
  openExternal: (url: string) => {
    if (httpMode) {
      window.open(url, '_blank', 'noopener');
      return Promise.resolve({ ok: true });
    }
    return call<{ ok: boolean }>('shell.open', { url });
  },
  copy: (text: string) => {
    if (httpMode) {
      const fallback = () => {
        const area = document.createElement('textarea');
        area.value = text;
        area.setAttribute('readonly', '');
        area.style.position = 'fixed';
        area.style.left = '-9999px';
        area.style.top = '0';
        document.body.appendChild(area);
        area.select();
        const ok = document.execCommand('copy');
        document.body.removeChild(area);
        if (!ok) throw new Error('copy failed');
      };
      try {
        fallback();
        return Promise.resolve({ ok: true });
      } catch {
        if (navigator.clipboard?.writeText) {
          return navigator.clipboard.writeText(text).then(() => ({ ok: true }));
        }
        return Promise.reject(new Error('copy failed'));
      }
    }
    return call<{ ok: boolean }>('clipboard.write', { text });
  },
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
  appUpdateLog: () =>
    call<{ path: string; content: string }>('app.update.log', {}, 10000),
  installAppUpdate: (path: string) =>
    call<{ ok: boolean; restarting: boolean }>('app.update.install', { path }, 120000)
};

import { on as onEvent } from './events';

type Handler = (data: any) => void;

/** Typed helpers used by the store */

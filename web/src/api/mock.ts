import type {
  AppSettings,
  ConfigSnapshot,
  DownloadResult,
  FrpcRelease,
  FrpcState,
  InstalledVersion,
  LogLine,
  ProxyConfig,
  ServerConfig
} from '@/types';
import { emit } from './events';

/* A small in-memory backend so the UI can also run in a normal browser
   (vite dev/preview) for design work. Inside WebView2 the native bridge is used. */

const delay = (ms: number) => new Promise((resolve) => window.setTimeout(resolve, ms));

function release(version: string, date: string, size = 16683008, prerelease = false): FrpcRelease {
  return {
    version,
    name: `frp v${version}`,
    publishedAt: date,
    size,
    downloadUrl: `https://github.com/fatedier/frp/releases/download/v${version}/frp_${version}_windows_amd64.zip`,
    pageUrl: `https://github.com/fatedier/frp/releases/tag/v${version}`,
    prerelease,
    notes: null
  };
}

const releases: FrpcRelease[] = [
  release('0.63.0', '2026-11-18T08:00:00Z'),
  release('0.62.1', '2026-10-09T08:00:00Z'),
  release('0.62.0', '2026-09-27T08:00:00Z'),
  release('0.61.2', '2026-08-21T08:00:00Z'),
  release('0.61.1', '2026-08-06T08:00:00Z'),
  release('0.60.0', '2026-06-19T08:00:00Z'),
  release('0.59.1', '2026-05-12T08:00:00Z'),
  release('0.58.1', '2026-04-02T08:00:00Z')
];

const defaultServer: ServerConfig = { addr: '47.23.33.51', port: 7000, token: '' };

const defaultProxies: ProxyConfig[] = [
  {
    id: 'mock-tcp',
    name: 'tcp',
    type: 'tcp',
    serverAddr: '47.23.33.51',
    serverPort: 7000,
    token: '',
    localIp: '192.168.3.11',
    localPort: 3306,
    remotePort: 13307,
    customDomains: [],
    subdomain: null,
    secretKey: null,
    remark: null,
    enabled: true
  },
  {
    id: 'mock-http',
    name: 'http',
    type: 'http',
    serverAddr: '47.23.33.51',
    serverPort: 7000,
    token: '',
    localIp: '192.168.31.200',
    localPort: 8080,
    remotePort: null,
    customDomains: ['www.test.com'],
    subdomain: null,
    secretKey: null,
    remark: null,
    enabled: true
  }
];

let server: ServerConfig = { ...defaultServer };
let proxies: ProxyConfig[] = defaultProxies.map((p) => ({ ...p }));
let settings: AppSettings = {
  autoCheckUpdate: true,
  autoCheckAppUpdate: true,
  autoStartFrpc: false,
  autoStartFrps: false,
  autoStartApp: false,
  downloadPrefix: 'https://gh.ifeng369.top/',
  downloadProxy: '',
  downloadMode: 'prefix'
};
let activeVersion: string | null = '0.62.1';
let running = true;
let pid: number | null = 18432;
let startedAt: string | null = new Date(Date.now() - 92_000).toISOString();
let dirty = false;

const installed: InstalledVersion[] = [
  {
    version: '0.62.1',
    path: 'C:\\Users\\Administrator\\AppData\\Local\\FrpUI\\frpc\\0.62.1\\frpc.exe',
    size: 16683008,
    active: true
  }
];

const logs: LogLine[] = [
  { time: '09:12:01', level: 'I', message: 'frpc version 0.62.1', raw: '' },
  { time: '09:12:01', level: 'I', message: '[tcp] start proxy success', raw: '' },
  { time: '09:12:01', level: 'I', message: '[http] start proxy success', raw: '' },
  { time: '09:12:02', level: 'I', message: 'login to server success, get run id [ce7d2f0b91]', raw: '' }
];

const flag = (current: typeof installed[number]) => (current.version === activeVersion ? true : false);

function syncInstalled() {
  for (const item of installed) item.active = flag(item);
}

function mockState(): FrpcState {
  return {
    running,
    pid,
    startedAt,
    version: activeVersion,
    exePath: installed.find((v) => v.version === activeVersion)?.path ?? null,
    dirty
  };
}

function snapshot(): ConfigSnapshot {
  return {
    server: { ...server },
    proxies: proxies.map((p) => ({ ...p, customDomains: [...p.customDomains] })),
    settings: { ...settings },
    activeVersion,
    installed: installed.map((v) => ({ ...v, active: v.version === activeVersion })),
    activeFrpsVersion: activeVersion,
    installedFrps: installed.map((v) => ({ ...v, active: v.version === activeVersion })),
    frpcState: mockState(),
    frpsState: {
      ...mockState(),
      running: true,
      pid: 18433,
      exePath: 'C:\\Users\\Administrator\\AppData\\Local\\FrpUI\\frps\\0.62.1\\frps.exe'
    },
    frps: {
      bindAddr: '0.0.0.0',
      bindPort: 7001,
      token: '',
      vhostHttpPort: 8080,
      vhostHttpsPort: 8443,
      subdomainHost: '',
      allowPorts: '',
      maxPortsPerClient: 0,
      logLevel: 'info'
    },
    enabledModes: { frpc: true, frps: true },
    defaultView: 'frpc',
    channels: [
      {
        name: 'web-demo',
        type: 'tcp',
        localAddr: '127.0.0.1:80',
        remoteAddr: '47.23.33.51:13307',
        clientAddr: '192.168.31.200:52144',
        status: 'online',
        online: true,
        disabled: false,
        curConns: 2,
        todayIn: 11534336,
        todayOut: 23068672,
        speedIn: 11264,
        speedOut: 23068672,
        lastStartTime: '',
        lastCloseTime: '',
        manual: false,
        remotePort: 13307,
        customDomains: [],
        subdomain: null,
        disabledAt: null
      }
    ],
    window: { maximized: false }
  };
}

function pushLog(level: string, message: string) {
  const line: LogLine = {
    time: new Date().toLocaleTimeString('zh-CN', { hour12: false }),
    level,
    message,
    raw: ''
  };
  logs.push(line);
  if (logs.length > 800) logs.splice(0, logs.length - 800);
  emit('frpc.log', line);
}

let logTimer: number | null = null;
function scheduleLogs() {
  if (logTimer !== null) return;
  logTimer = window.setInterval(() => {
    if (!running) return;
    const samples = [
      'heartbeat to server success',
      '[tcp] proxy connection established',
      '[http] proxy request handled',
      'successfully updated proxy status'
    ];
    const message = samples[Math.floor(Math.random() * samples.length)];
    pushLog('I', message);
  }, 12_000);
}
scheduleLogs();

function sleep(ms: number) {
  return new Promise((resolve) => window.setTimeout(resolve, ms));
}

function compareVersion(a: string, b: string) {
  const pa = a.split(/[.-]/).map((n) => parseInt(n, 10) || 0);
  const pb = b.split(/[.-]/).map((n) => parseInt(n, 10) || 0);
  for (let i = 0; i < Math.max(pa.length, pb.length); i++) {
    const x = pa[i] ?? 0;
    const y = pb[i] ?? 0;
    if (x !== y) return x - y;
  }
  return 0;
}

async function download(version: string, size: number): Promise<DownloadResult> {
  const total = size || 16683008;
  const started = Date.now();
  const duration = 2600;

  while (true) {
    const percent = Math.min(100, Math.round(((Date.now() - started) / duration) * 100));
    emit('frpc.download', {
      version,
      phase: percent < 100 ? 'downloading' : 'extracting',
      received: Math.round((total * percent) / 100),
      total,
      percent
    });

    if (percent >= 100) break;
    await sleep(140);
  }

  if (!installed.some((v) => v.version === version)) {
    installed.push({
      version,
      path: `C:\\Users\\Administrator\\AppData\\Local\\FrpUI\\frpc\\${version}\\frpc.exe`,
      size: total,
      active: false
    });
  }

  if (!activeVersion) activeVersion = version;
  syncInstalled();
  emit('frpc.download', { version, phase: 'done', received: total, total, percent: 100 });
  emit('frpc.state', mockState());
  return { version, activated: activeVersion === version, activeVersion, installed: installed.map((v) => ({ ...v })) };
}

function releasePayload() {
  return {
    releases: releases.map((r) => ({ ...r })),
    cached: false,
    fetchedAt: new Date().toISOString(),
    latest: releases.find((r) => !r.prerelease) ?? null
  };
}

export async function mockCall(method: string, params: any): Promise<any> {
  await delay(90);

  switch (method) {
    case 'app.info':
      return {
        version: '1.0.0',
        dataDir: 'C:\\Users\\Administrator\\AppData\\Local\\FrpUI',
        logPath: 'C:\\Users\\Administrator\\AppData\\Local\\FrpUI\\logs\\frpc.log',
        os: 'Microsoft Windows 11',
        arch: 'x64',
        maximized: false
      };

    case 'app.ready':
      return { autoStarted: false, error: null, activeVersion, installed: installed.map((v) => ({ ...v })) };

    case 'config.get':
      return snapshot();

    case 'config.save': {
      if (params?.server) server = { ...params.server };
      if (Array.isArray(params?.proxies)) {
        proxies = params.proxies.map((p: ProxyConfig) => ({ ...p, customDomains: [...(p.customDomains ?? [])] }));
      }
      if (params?.settings) settings = { ...params.settings };

      let restarted = false;
      if (running && params?.restartIfRunning !== false) {
        restarted = true;
        dirty = false;
        startedAt = new Date().toISOString();
        emit('frpc.state', mockState());
        pushLog('I', 'configuration reloaded, proxies restarted');
      } else if (running && params?.restartIfRunning === false) {
        dirty = true;
      }

      return { saved: true, restarted, restartError: null, state: mockState() };
    }

    case 'frpc.state':
      return mockState();

    case 'frpc.start':
      if (!running) {
        running = true;
        pid = 18432 + Math.floor(Math.random() * 800);
        startedAt = new Date().toISOString();
        dirty = false;
        emit('frpc.state', mockState());
        pushLog('I', 'frpc started by user');
      }
      return mockState();

    case 'frpc.stop':
      if (running) {
        running = false;
        pid = null;
        startedAt = null;
        dirty = false;
        emit('frpc.state', mockState());
        pushLog('W', 'frpc stopped by user');
      }
      return mockState();

    case 'frpc.restart':
      running = true;
      pid = 18432 + Math.floor(Math.random() * 800);
      startedAt = new Date().toISOString();
      dirty = false;
      emit('frpc.state', mockState());
      pushLog('I', 'frpc restarted');
      return mockState();

    case 'frpc.versions':
      return { activeVersion, installed: installed.map((v) => ({ ...v, active: v.version === activeVersion })) };

    case 'frpc.activate': {
      const version = String(params?.version ?? '');
      if (!installed.some((v) => v.version === version)) throw new Error('该版本尚未安装');
      activeVersion = version;
      const wasRunning = running;
      running = false;
      pid = null;
      startedAt = null;
      syncInstalled();
      emit('frpc.state', mockState());
      return {
        activeVersion,
        installed: installed.map((v) => ({ ...v, active: v.version === activeVersion })),
        state: mockState(),
        wasRunning
      };
    }

    case 'frpc.remove': {
      const version = String(params?.version ?? '');
      const index = installed.findIndex((v) => v.version === version);
      if (index >= 0) installed.splice(index, 1);
      if (activeVersion === version) activeVersion = installed[0]?.version ?? null;
      syncInstalled();
      emit('frpc.state', mockState());
      return { activeVersion, installed: installed.map((v) => ({ ...v, active: v.version === activeVersion })) };
    }

    case 'frpc.import': {
      const version = '0.62.2';
      if (!installed.some((v) => v.version === version)) {
        installed.push({
          version,
          path: `C:\\Users\\Administrator\\AppData\\Local\\FrpUI\\frpc\\${version}\\frpc.exe`,
          size: 16650000,
          active: false
        });
      }
      if (!activeVersion) activeVersion = version;
      syncInstalled();
      return { cancelled: false, version, activeVersion, installed: installed.map((v) => ({ ...v })) };
    }

    case 'frpc.releases':
      return releasePayload();

    case 'frpc.checkName':
      return { exists: false };

    case 'frpc.checkUpdate': {
      const latest = releases.find((r) => !r.prerelease) ?? null;
      return {
        currentVersion: activeVersion,
        latestVersion: latest?.version ?? null,
        hasUpdate: !!latest && !!activeVersion && compareVersion(latest.version, activeVersion) > 0,
        latest,
        cached: false,
        fetchedAt: new Date().toISOString()
      };
    }

    case 'frpc.download':
      return download(String(params?.version ?? ''), Number(params?.size ?? 0));

    case 'frpc.cancelDownload':
      return { cancelled: false };

    case 'logs.read':
      return { path: 'C:\\Users\\Administrator\\AppData\\Local\\FrpUI\\logs\\frpc.log', lines: logs.slice(-Number(params?.tail ?? 400)) };

    case 'logs.clear':
      logs.splice(0, logs.length);
      return { ok: true };

    case 'logs.open':
    case 'app.openDataDir':
    case 'app.openFolder':
    case 'window.minimize':
    case 'window.close':
    case 'window.confirmClose':
    case 'window.cancelClose':
    case 'window.startDrag':
    case 'window.startResize':
    case 'tray.hide':
    case 'tray.showMain':
    case 'tray.quit':
      return { ok: true };

    case 'app.update.check':
      return {
        currentVersion: '1.0.0',
        latestVersion: '1.1.0',
        hasUpdate: true,
        release: {
          version: '1.1.0',
          tag: 'v1.1.0',
          notes: '• 新增托盘菜单\n• 优化高 DPI 显示\n• 修复若干已知问题',
          pageUrl: 'https://github.com/ifeng369/frpui/releases/tag/v1.1.0',
          asset: {
            name: 'FrpUI.exe',
            url: 'https://github.com/ifeng369/frpui/releases/download/v1.1.0/FrpUI.exe',
            size: 5482496,
            sha256: ''
          }
        }
      };

    case 'app.update.download':
      await new Promise((resolve) => setTimeout(resolve, 900));
      return { version: String(params?.version ?? '1.1.0'), path: 'C:\\Users\\Administrator\\AppData\\Local\\FrpUI\\tmp\\FrpUI_update.exe' };

    case 'app.update.install':
      return { ok: true, restarting: true };

    case 'app.update.log':
      return {
        path: 'C:\\Users\\Administrator\\AppData\\Local\\FrpUI\\logs\\update.log',
        content: '[2026-12-07 15:00:00] 开始安装 FPK\n[2026-12-07 15:00:01] 安装命令执行完成'
      };

    case 'window.state':
      return { maximized: false };

    case 'shell.open':
      window.open(String(params?.url ?? ''), '_blank', 'noopener');
      return { ok: true };

    case 'clipboard.write':
      try {
        await navigator.clipboard.writeText(String(params?.text ?? ''));
      } catch {
        /* ignore */
      }
      return { ok: true };

    default:
      throw new Error(`模拟后端不支持：${method}`);
  }
}

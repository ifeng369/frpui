export type ProxyType = 'tcp' | 'udp' | 'http' | 'https' | 'stcp' | 'xtcp' | 'sudp';

export type PageKey = 'tunnel' | 'settings' | 'about';

export interface ServerConfig {
  addr: string;
  port: number;
  token: string;
}

export interface ProxyConfig {
  id: string;
  name: string;
  type: ProxyType;
  serverAddr: string;
  serverPort: number;
  token: string;
  localIp: string;
  localPort: number;
  remotePort: number | null;
  customDomains: string[];
  subdomain: string | null;
  secretKey: string | null;
  remark: string | null;
  enabled: boolean;
}

export interface AppSettings {
  autoCheckUpdate: boolean;
  autoCheckAppUpdate: boolean;
  autoStartFrpc: boolean;
  autoStartFrps: boolean;
  autoStartApp: boolean;
  downloadPrefix: string;
  downloadProxy: string;
  downloadMode: 'prefix' | 'proxy';
}

export interface EnabledModes {
  frpc: boolean;
  frps: boolean;
}

export interface FrpsConfig {
  bindAddr: string;
  bindPort: number;
  token: string;
  vhostHttpPort: number | null;
  vhostHttpsPort: number | null;
  subdomainHost: string;
  allowPorts: string;
  maxPortsPerClient: number;
  logLevel: string;
}

export interface FrpsChannel {
  name: string;
  type: ProxyType;
  localAddr: string;
  remoteAddr: string;
  clientAddr: string;
  status: string;
  online: boolean;
  disabled: boolean;
  curConns: number;
  todayIn: number;
  todayOut: number;
  speedIn: number;
  speedOut: number;
  lastStartTime: string;
  lastCloseTime: string;
  manual: boolean;
  remotePort: number | null;
  customDomains: string[];
  subdomain: string | null;
  disabledAt: string | null;
}

export interface InstalledVersion {
  version: string;
  path: string;
  size: number;
  active: boolean;
}

export interface FrpcState {
  running: boolean;
  pid: number | null;
  startedAt: string | null;
  version: string | null;
  exePath: string | null;
  dirty: boolean;
  connections?: Record<string, boolean>;
  remoteAddrs?: Record<string, string>;
}

export interface FrpcRelease {
  version: string;
  name: string;
  publishedAt: string;
  size: number;
  downloadUrl: string;
  pageUrl: string;
  prerelease: boolean;
  notes?: string | null;
}

export interface DownloadProgress {
  version: string;
  phase: 'downloading' | 'extracting' | 'done' | 'error';
  received: number;
  total: number;
  percent: number;
  error?: string | null;
}

export interface LogLine {
  time: string;
  level: string;
  message: string;
  raw: string;
}

export interface AppInfo {
  version: string;
  dataDir: string;
  logPath: string;
  os: string;
  arch: string;
  maximized: boolean;
}

export interface ConfigSnapshot {
  server: ServerConfig;
  proxies: ProxyConfig[];
  settings: AppSettings;
  frps: FrpsConfig;
  enabledModes: EnabledModes;
  defaultView: 'frpc' | 'frps';
  activeVersion: string | null;
  activeFrpsVersion: string | null;
  installed: InstalledVersion[];
  installedFrps: InstalledVersion[];
  frpcState: FrpcState;
  frpsState: FrpcState;
  channels: FrpsChannel[];
  window: { maximized: boolean };
}

export interface SaveResult {
  saved: boolean;
  restarted: boolean;
  restartError: string | null;
  state: FrpcState;
  frpsState?: FrpcState;
  frpsRestarted?: boolean;
  frpsRestartError?: string | null;
}

export interface ReleaseResult {
  releases: FrpcRelease[];
  cached: boolean;
  fetchedAt: string | null;
  latest: FrpcRelease | null;
}

export interface UpdateResult {
  currentVersion: string | null;
  latestVersion: string | null;
  hasUpdate: boolean;
  latest: FrpcRelease | null;
  cached: boolean;
  fetchedAt: string | null;
}

export interface VersionsResult {
  activeVersion: string | null;
  installed: InstalledVersion[];
  state?: FrpcState;
}

export interface DownloadResult {
  version: string;
  activated: boolean;
  activeVersion: string | null;
  installed: InstalledVersion[];
  activeFrpsVersion?: string | null;
  installedFrps?: InstalledVersion[];
  frpcState?: FrpcState;
  frpsState?: FrpcState;
  restartError?: string | null;
}

export interface RefreshResult {
  cancelled?: boolean;
  version?: string;
  activeVersion: string | null;
  installed: InstalledVersion[];
}

export interface AppUpdateAsset {
  name: string;
  url: string;
  size: number;
  sha256: string;
}

export interface AppUpdateRelease {
  version: string;
  tag: string;
  notes: string;
  pageUrl: string;
  asset: AppUpdateAsset | null;
}

export interface AppUpdateResult {
  currentVersion: string;
  latestVersion: string | null;
  hasUpdate: boolean;
  release: AppUpdateRelease | null;
}

export interface AppUpdateProgress {
  version: string;
  phase: 'downloading' | 'done' | 'error';
  received: number;
  total: number;
  percent: number;
  error?: string | null;
}

export interface AppUpdateDownloadResult {
  version: string;
  path: string;
}

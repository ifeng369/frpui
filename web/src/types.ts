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
  autoStartApp: boolean;
  downloadProxy: string;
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
  activeVersion: string | null;
  installed: InstalledVersion[];
  frpcState: FrpcState;
  window: { maximized: boolean };
}

export interface SaveResult {
  saved: boolean;
  restarted: boolean;
  restartError: string | null;
  state: FrpcState;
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

use serde::{Deserialize, Serialize};
use std::collections::HashMap;

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct AppConfig {
    pub server: ServerConfig,
    pub proxies: Vec<ProxyConfig>,
    pub settings: AppSettings,
    pub active_version: Option<String>,
    pub active_frps_version: Option<String>,
    pub enabled_modes: EnabledModes,
    pub default_view: String,
    pub frps: FrpsConfig,
    pub window: WindowInfo,
}

impl Default for AppConfig {
    fn default() -> Self {
        Self {
            server: ServerConfig::default(),
            proxies: Vec::new(),
            settings: AppSettings::default(),
            active_version: None,
            active_frps_version: None,
            enabled_modes: EnabledModes::default(),
            default_view: "frpc".into(),
            frps: FrpsConfig::default(),
            window: WindowInfo::default(),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct EnabledModes {
    pub frpc: bool,
    pub frps: bool,
}

impl Default for EnabledModes {
    fn default() -> Self {
        Self {
            frpc: true,
            frps: false,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase", default)]
pub struct FrpsConfig {
    pub bind_addr: String,
    pub bind_port: u16,
    pub token: String,
    pub vhost_http_port: Option<u16>,
    pub vhost_https_port: Option<u16>,
    pub subdomain_host: String,
    pub allow_ports: String,
    pub max_ports_per_client: u32,
    pub log_level: String,
}

impl Default for FrpsConfig {
    fn default() -> Self {
        Self {
            bind_addr: "0.0.0.0".into(),
            bind_port: 7000,
            token: String::new(),
            vhost_http_port: Some(8080),
            vhost_https_port: Some(8443),
            subdomain_host: String::new(),
            allow_ports: String::new(),
            max_ports_per_client: 0,
            log_level: "info".into(),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase", default)]
pub struct ServerConfig {
    pub addr: String,
    pub port: u16,
    pub token: String,
}

impl Default for ServerConfig {
    fn default() -> Self {
        Self {
            addr: String::new(),
            port: 7000,
            token: String::new(),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase", default)]
pub struct ProxyConfig {
    pub id: String,
    pub name: String,
    #[serde(rename = "type")]
    pub proxy_type: String,
    pub server_addr: String,
    pub server_port: u16,
    pub token: String,
    pub local_ip: String,
    pub local_port: u16,
    pub remote_port: Option<u16>,
    pub custom_domains: Vec<String>,
    pub subdomain: Option<String>,
    pub secret_key: Option<String>,
    pub remark: Option<String>,
    pub enabled: bool,
}

impl Default for ProxyConfig {
    fn default() -> Self {
        Self {
            id: random_id(),
            name: String::new(),
            proxy_type: "tcp".into(),
            server_addr: String::new(),
            server_port: 7000,
            token: String::new(),
            local_ip: "127.0.0.1".into(),
            local_port: 0,
            remote_port: None,
            custom_domains: Vec::new(),
            subdomain: None,
            secret_key: None,
            remark: None,
            enabled: true,
        }
    }
}

pub const DEFAULT_DOWNLOAD_PROXY: &str = "https://gh.ifeng369.top/";

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct AppSettings {
    pub auto_check_update: bool,
    pub auto_check_app_update: bool,
    pub auto_start_frpc: bool,
    pub auto_start_frps: bool,
    pub auto_start_app: bool,
    pub download_prefix: String,
    pub download_proxy: String,
    pub download_mode: String,
}

impl AppSettings {
    pub fn download_mirror(&self) -> &str {
        if self.download_mode == "proxy" {
            ""
        } else {
            self.download_prefix.as_str()
        }
    }
}

impl Default for AppSettings {
    fn default() -> Self {
        Self {
            auto_check_update: true,
            auto_check_app_update: true,
            auto_start_frpc: false,
            auto_start_frps: false,
            auto_start_app: false,
            download_prefix: DEFAULT_DOWNLOAD_PROXY.to_string(),
            download_proxy: String::new(),
            download_mode: "prefix".into(),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct WindowInfo {
    pub width: u32,
    pub height: u32,
    pub left: Option<i32>,
    pub top: Option<i32>,
    pub maximized: bool,
    pub dpi: u32,
    #[serde(default)]
    pub size_version: u32,
}

impl Default for WindowInfo {
    fn default() -> Self {
        Self {
            width: 950,
            height: 650,
            left: None,
            top: None,
            maximized: false,
            dpi: 96,
            size_version: 0,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct InstalledVersion {
    pub version: String,
    pub path: String,
    pub size: u64,
    pub active: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct FrpcState {
    pub running: bool,
    pub pid: Option<u32>,
    pub started_at: Option<String>,
    pub version: Option<String>,
    pub exe_path: Option<String>,
    pub dirty: bool,
    pub connections: HashMap<String, bool>,
    pub remote_addrs: HashMap<String, String>,
}

impl Default for FrpcState {
    fn default() -> Self {
        Self {
            running: false,
            pid: None,
            started_at: None,
            version: None,
            exe_path: None,
            dirty: false,
            connections: HashMap::new(),
            remote_addrs: HashMap::new(),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct LogLine {
    pub time: String,
    pub level: String,
    pub message: String,
    pub raw: String,
}

impl Default for LogLine {
    fn default() -> Self {
        Self {
            time: String::new(),
            level: "I".into(),
            message: String::new(),
            raw: String::new(),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct FrpcRelease {
    pub version: String,
    pub name: String,
    pub published_at: String,
    pub size: u64,
    pub download_url: String,
    pub page_url: String,
    pub prerelease: bool,
    pub notes: Option<String>,
}

impl Default for FrpcRelease {
    fn default() -> Self {
        Self {
            version: String::new(),
            name: String::new(),
            published_at: String::new(),
            size: 0,
            download_url: String::new(),
            page_url: String::new(),
            prerelease: false,
            notes: None,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct DownloadProgress {
    pub version: String,
    pub phase: String,
    pub received: u64,
    pub total: u64,
    pub percent: u32,
    pub error: Option<String>,
}

impl Default for DownloadProgress {
    fn default() -> Self {
        Self {
            version: String::new(),
            phase: "downloading".into(),
            received: 0,
            total: 0,
            percent: 0,
            error: None,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct ReleaseCache {
    pub fetched_at: String,
    pub releases: Vec<FrpcRelease>,
}

impl Default for ReleaseCache {
    fn default() -> Self {
        Self {
            fetched_at: String::new(),
            releases: Vec::new(),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct AppUpdateAsset {
    pub name: String,
    pub url: String,
    pub size: u64,
    pub sha256: String,
}

impl Default for AppUpdateAsset {
    fn default() -> Self {
        Self {
            name: String::new(),
            url: String::new(),
            size: 0,
            sha256: String::new(),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct AppUpdateRelease {
    pub version: String,
    pub tag: String,
    pub notes: String,
    pub page_url: String,
    pub asset: Option<AppUpdateAsset>,
}

impl Default for AppUpdateRelease {
    fn default() -> Self {
        Self {
            version: String::new(),
            tag: String::new(),
            notes: String::new(),
            page_url: String::new(),
            asset: None,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct AppUpdateResult {
    pub current_version: String,
    pub latest_version: Option<String>,
    pub has_update: bool,
    pub release: Option<AppUpdateRelease>,
}

impl Default for AppUpdateResult {
    fn default() -> Self {
        Self {
            current_version: String::new(),
            latest_version: None,
            has_update: false,
            release: None,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct AppUpdateProgress {
    pub version: String,
    pub phase: String,
    pub received: u64,
    pub total: u64,
    pub percent: u32,
    pub error: Option<String>,
}

impl Default for AppUpdateProgress {
    fn default() -> Self {
        Self {
            version: String::new(),
            phase: "downloading".into(),
            received: 0,
            total: 0,
            percent: 0,
            error: None,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct FrpsChannel {
    pub name: String,
    #[serde(rename = "type")]
    pub proxy_type: String,
    pub local_addr: String,
    pub remote_addr: String,
    pub client_addr: String,
    #[serde(default, skip_serializing)]
    pub client_id: String,
    pub status: String,
    pub online: bool,
    pub disabled: bool,
    pub cur_conns: i64,
    pub today_in: i64,
    pub today_out: i64,
    pub speed_in: i64,
    pub speed_out: i64,
    pub last_start_time: String,
    pub last_close_time: String,
    pub manual: bool,
    #[serde(default)]
    pub remote_port: Option<u16>,
    #[serde(default)]
    pub custom_domains: Vec<String>,
    #[serde(default)]
    pub subdomain: Option<String>,
    pub disabled_at: Option<String>,
}

impl Default for FrpsChannel {
    fn default() -> Self {
        Self {
            name: String::new(),
            proxy_type: "tcp".into(),
            local_addr: String::new(),
            remote_addr: String::new(),
            client_addr: String::new(),
            client_id: String::new(),
            status: "offline".into(),
            online: false,
            disabled: false,
            cur_conns: 0,
            today_in: 0,
            today_out: 0,
            speed_in: 0,
            speed_out: 0,
            last_start_time: String::new(),
            last_close_time: String::new(),
            manual: false,
            remote_port: None,
            custom_domains: Vec::new(),
            subdomain: None,
            disabled_at: None,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct ChannelStore {
    pub channels: Vec<FrpsChannel>,
}

impl Default for ChannelStore {
    fn default() -> Self {
        Self {
            channels: Vec::new(),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SaveConfigPayload {
    pub server: Option<ServerConfig>,
    pub proxies: Option<Vec<ProxyConfig>>,
    pub settings: Option<AppSettings>,
    pub frps: Option<FrpsConfig>,
    pub enabled_modes: Option<EnabledModes>,
    pub default_view: Option<String>,
    #[serde(default = "default_true")]
    pub restart_if_running: bool,
}

fn default_true() -> bool {
    true
}

pub fn random_id() -> String {
    use std::time::{SystemTime, UNIX_EPOCH};
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    let pid = std::process::id();
    format!("{pid:x}{nanos:x}")
}

use crate::config;
use crate::events::{emit_event, AppHandle};
use crate::frpc::{check_proxy_name, FrpcManager};
use crate::frps::{self, FrpsManager};
use crate::models::{
    AppConfig, AppUpdateAsset, ChannelStore, EnabledModes, FrpcState, ProxyConfig, SaveConfigPayload,
};
use crate::paths::AppPaths;
use crate::release;
use serde_json::{json, Value};
use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use tokio_util::sync::CancellationToken;

pub struct Service {
    pub paths: AppPaths,
    config: Mutex<AppConfig>,
    frpc: Arc<Mutex<FrpcManager>>,
    frps: Arc<Mutex<FrpsManager>>,
    channels: Arc<Mutex<ChannelStore>>,
    client: reqwest::Client,
    downloads: Arc<Mutex<HashMap<String, CancellationToken>>>,
    ready: AtomicBool,
}

struct DownloadGuard {
    downloads: Arc<Mutex<HashMap<String, CancellationToken>>>,
    version: String,
}

impl Drop for DownloadGuard {
    fn drop(&mut self) {
        if let Ok(mut downloads) = self.downloads.lock() {
            downloads.remove(&self.version);
        }
    }
}

impl Service {
    pub fn new() -> Self {
        let paths = AppPaths::new();
        let cfg = config::load(&paths);
        let channels = frps::load_channels(&paths);
        let client = reqwest::Client::builder()
            .user_agent("FrpUI-NAS/1.0.69")
            .build()
            .unwrap_or_else(|_| reqwest::Client::new());
        Self {
            frpc: Arc::new(Mutex::new(FrpcManager::new(paths.clone()))),
            frps: Arc::new(Mutex::new(FrpsManager::new(paths.clone()))),
            channels: Arc::new(Mutex::new(channels)),
            paths,
            config: Mutex::new(cfg),
            client,
            downloads: Arc::new(Mutex::new(HashMap::new())),
            ready: AtomicBool::new(false),
        }
    }

    pub fn config(&self) -> AppConfig {
        self.config.lock().map(|c| c.clone()).unwrap_or_default()
    }

    pub fn shutdown(&self) {
        let app = AppHandle;
        if self.frpc.lock().map(|g| g.is_running()).unwrap_or(false) {
            let _ = FrpcManager::stop(&self.frpc, &app);
        }
        if self.frps.lock().map(|g| g.is_running()).unwrap_or(false) {
            let _ = FrpsManager::stop(&self.frps, &app);
        }
    }

    fn save_config(&self, cfg: &AppConfig) -> Result<(), String> {
        config::save(&self.paths, cfg)?;
        if let Ok(mut guard) = self.config.lock() {
            *guard = cfg.clone();
        }
        Ok(())
    }

    pub fn import_file(&self, target: &str, source: &std::path::Path) -> Result<Value, String> {
        if target != "frpc" && target != "frps" {
            return Err("导入目标无效".into());
        }
        let imported = release::import_local(&self.paths, source, target)?;
        let mut cfg = self.config();
        if target == "frps" {
            if cfg.active_frps_version.as_deref().unwrap_or("").is_empty() {
                cfg.active_frps_version = Some(imported.clone());
            }
        } else if cfg.active_version.as_deref().unwrap_or("").is_empty() {
            cfg.active_version = Some(imported.clone());
        }
        self.save_config(&cfg)?;
        let versions = self.versions_for(target, &cfg);
        Ok(json!({
            "cancelled": false,
            "version": imported,
            "activeVersion": versions.get("activeVersion"),
            "installed": versions.get("installed")
        }))
    }

    fn versions_for(&self, target: &str, cfg: &AppConfig) -> Value {
        if target == "frps" {
            let guard = match self.frps.lock() {
                Ok(g) => g,
                Err(_) => return json!({ "activeVersion": null, "installed": [] }),
            };
            let active = guard.active_version(cfg.active_frps_version.as_deref());
            let installed = guard.installed_versions(cfg.active_frps_version.as_deref());
            return json!({ "activeVersion": active, "installed": installed });
        }
        let guard = match self.frpc.lock() {
            Ok(g) => g,
            Err(_) => return json!({ "activeVersion": null, "installed": [] }),
        };
        let active = guard.active_version(cfg.active_version.as_deref());
        let installed = guard.installed_versions(cfg.active_version.as_deref());
        json!({ "activeVersion": active, "installed": installed })
    }

    pub fn snapshot_json(&self) -> Value {
        let cfg = self.config();
        let (active, installed, frpc_state) = match self.frpc.lock() {
            Ok(guard) => (
                guard.active_version(cfg.active_version.as_deref()),
                guard.installed_versions(cfg.active_version.as_deref()),
                guard.state(),
            ),
            Err(_) => (None, Vec::new(), FrpcState::default()),
        };
        let (active_frps, installed_frps, frps_state) = match self.frps.lock() {
            Ok(guard) => (
                guard.active_version(cfg.active_frps_version.as_deref()),
                guard.installed_versions(cfg.active_frps_version.as_deref()),
                guard.state(),
            ),
            Err(_) => (None, Vec::new(), FrpcState::default()),
        };
        let channels = self
            .channels
            .lock()
            .map(|g| g.channels.clone())
            .unwrap_or_default();
        json!({
            "server": cfg.server,
            "proxies": cfg.proxies,
            "settings": cfg.settings,
            "frps": cfg.frps,
            "enabledModes": cfg.enabled_modes,
            "defaultView": cfg.default_view,
            "activeVersion": active,
            "activeFrpsVersion": active_frps,
            "installed": installed,
            "installedFrps": installed_frps,
            "frpcState": frpc_state,
            "frpsState": frps_state,
            "channels": channels,
            "window": { "maximized": false, "width": 1000, "height": 650 }
        })
    }

    pub async fn rpc(&self, method: &str, params: Value) -> Result<Value, String> {
        let app = AppHandle;
        match method {
            "app.info" => Ok(json!({
                "version": current_version(),
                "dataDir": self.paths.root.to_string_lossy(),
                "logPath": self.paths.log_file().to_string_lossy(),
                "os": std::env::consts::OS,
                "arch": if std::env::consts::ARCH == "x86_64" { "x64" } else { std::env::consts::ARCH },
                "maximized": false
            })),
            "app.ready" => {
                if self.ready.swap(true, Ordering::SeqCst) {
                    return Ok(json!({ "autoStarted": false, "error": null }));
                }
                let cfg = self.config();
                let mut auto_started = false;
                let mut error = None;
                let running = self.frpc.lock().map(|g| g.is_running()).unwrap_or(false);
                if cfg.settings.auto_start_frpc && cfg.enabled_modes.frpc && !running {
                    match FrpcManager::start(&self.frpc, &cfg, &app) {
                        Ok(_) => auto_started = true,
                        Err(e) => error = Some(e),
                    }
                }
                let frps_running = self.frps.lock().map(|g| g.is_running()).unwrap_or(false);
                if cfg.settings.auto_start_frps && cfg.enabled_modes.frps && !frps_running {
                    match FrpsManager::start(&self.frps, &cfg, &app, self.channels.clone()) {
                        Ok(_) => auto_started = true,
                        Err(e) => {
                            if error.is_none() {
                                error = Some(e);
                            }
                        }
                    }
                }
                let versions = self.versions_for("frpc", &cfg);
                Ok(json!({
                    "autoStarted": auto_started,
                    "error": error,
                    "activeVersion": versions.get("activeVersion"),
                    "installed": versions.get("installed")
                }))
            }
            "config.get" => Ok(self.snapshot_json()),
            "config.save" => {
                let payload: SaveConfigPayload = serde_json::from_value(params)
                    .map_err(|e| format!("配置参数无效：{e}"))?;
                let mut cfg = self.config();
                let previous = cfg.clone();
                let server = payload.server.unwrap_or_else(|| cfg.server.clone());
                let proxies = payload.proxies.unwrap_or_else(|| cfg.proxies.clone());
                validate_proxies(&proxies)?;
                cfg.server = server;
                cfg.proxies = proxies;
                if let Some(settings) = payload.settings {
                    cfg.settings = settings;
                }
                if let Some(frps) = payload.frps {
                    if frps.bind_port == 0 {
                        return Err("frps 服务端口不能为 0".into());
                    }
                    cfg.frps = frps;
                }
                if let Some(modes) = payload.enabled_modes {
                    if !modes.frpc && !modes.frps {
                        return Err("客户端和服务端至少启用一个".into());
                    }
                    cfg.enabled_modes = modes;
                }
                if let Some(view) = payload.default_view {
                    cfg.default_view = if view == "frps" { "frps".into() } else { "frpc".into() };
                }
                self.save_config(&cfg)?;

                let running = self.frpc.lock().map(|g| g.is_running()).unwrap_or(false);
                let mut restarted = false;
                let mut restart_error = None;
                if running && payload.restart_if_running {
                    if cfg.proxies.iter().any(|proxy| proxy.enabled) {
                        match FrpcManager::restart(&self.frpc, &cfg, &app) {
                            Ok(_) => restarted = true,
                            Err(e) => restart_error = Some(e),
                        }
                    } else {
                        let _ = FrpcManager::stop(&self.frpc, &app);
                    }
                } else if running {
                    if let Ok(mut guard) = self.frpc.lock() {
                        let changed = cfg.server != previous.server || cfg.proxies != previous.proxies;
                        if changed {
                            if let Some(next) = guard.mark_dirty() {
                                drop(guard);
                                emit_event(&app, "frpc.state", serde_json::to_value(next).unwrap_or(Value::Null));
                            }
                        }
                    }
                }
                if !cfg.enabled_modes.frpc {
                    if self.frpc.lock().map(|g| g.is_running()).unwrap_or(false) {
                        let _ = FrpcManager::stop(&self.frpc, &app);
                    }
                }
                let frps_running = self.frps.lock().map(|g| g.is_running()).unwrap_or(false);
                let mut frps_restarted = false;
                let mut frps_restart_error = None;
                if !cfg.enabled_modes.frps {
                    if frps_running {
                        let _ = FrpsManager::stop(&self.frps, &app);
                    }
                } else if frps_running && payload.restart_if_running {
                    match FrpsManager::restart(&self.frps, &cfg, &app, self.channels.clone()) {
                        Ok(_) => frps_restarted = true,
                        Err(e) => frps_restart_error = Some(e),
                    }
                } else if frps_running {
                    if let Ok(mut guard) = self.frps.lock() {
                        if cfg.frps != previous.frps {
                            if let Some(next) = guard.mark_dirty() {
                                drop(guard);
                                emit_event(&app, "frps.state", serde_json::to_value(next).unwrap_or(Value::Null));
                            }
                        }
                    }
                }
                Ok(json!({
                    "saved": true,
                    "restarted": restarted,
                    "restartError": restart_error,
                    "frpsRestarted": frps_restarted,
                    "frpsRestartError": frps_restart_error,
                    "state": self.frpc.lock().map(|g| g.state()).unwrap_or_default(),
                    "frpsState": self.frps.lock().map(|g| g.state()).unwrap_or_default()
                }))
            }
            "modes.set" => {
                let mut cfg = self.config();
                let frpc = bool_param(&params, "frpc", cfg.enabled_modes.frpc);
                let frps = bool_param(&params, "frps", cfg.enabled_modes.frps);
                if !frpc && !frps {
                    return Err("客户端和服务端至少启用一个".into());
                }
                cfg.enabled_modes = EnabledModes { frpc, frps };
                if cfg.default_view == "frps" && !frps {
                    cfg.default_view = "frpc".into();
                }
                self.save_config(&cfg)?;
                if !frpc {
                    let _ = FrpcManager::stop(&self.frpc, &app);
                }
                if !frps {
                    let _ = FrpsManager::stop(&self.frps, &app);
                }
                Ok(json!({ "ok": true, "enabledModes": cfg.enabled_modes, "defaultView": cfg.default_view }))
            }
            "frps.state" => Ok(serde_json::to_value(self.frps.lock().map(|g| g.state()).unwrap_or_default()).unwrap_or(Value::Null)),
            "frps.start" => {
                let cfg = self.config();
                Ok(serde_json::to_value(FrpsManager::start(&self.frps, &cfg, &app, self.channels.clone())?).unwrap_or(Value::Null))
            }
            "frps.stop" => Ok(serde_json::to_value(FrpsManager::stop(&self.frps, &app)?).unwrap_or(Value::Null)),
            "frps.restart" => {
                let cfg = self.config();
                Ok(serde_json::to_value(FrpsManager::restart(&self.frps, &cfg, &app, self.channels.clone())?).unwrap_or(Value::Null))
            }
            "frps.versions" => Ok(self.versions_for("frps", &self.config())),
            "frps.activate" => {
                let version = str_param(&params, "version").ok_or_else(|| "缺少版本号".to_string())?;
                if self.frps.lock().map(|g| g.is_running()).unwrap_or(false) {
                    FrpsManager::stop(&self.frps, &app)?;
                }
                let mut cfg = self.config();
                if let Ok(mut guard) = self.frps.lock() {
                    guard.set_active_version(&mut cfg, &version)?;
                }
                self.save_config(&cfg)?;
                Ok(self.versions_for("frps", &cfg))
            }
            "frps.remove" => {
                let version = str_param(&params, "version").ok_or_else(|| "缺少版本号".to_string())?;
                let mut cfg = self.config();
                if let Ok(mut guard) = self.frps.lock() {
                    guard.remove_version(&mut cfg, &version)?;
                }
                self.save_config(&cfg)?;
                Ok(self.versions_for("frps", &cfg))
            }
            "frps.channels" => Ok(serde_json::to_value(self.channels.lock().map(|g| g.channels.clone()).unwrap_or_default()).unwrap_or(Value::Null)),
            "frps.channel.setEnabled" => {
                let name = str_param(&params, "name").ok_or_else(|| "缺少通道名称".to_string())?;
                let enabled = bool_param(&params, "enabled", true);
                let mut store = self.channels.lock().map_err(|_| "通道状态锁失败")?;
                let mut result = None;
                for channel in &mut store.channels {
                    if channel.name == name {
                        channel.disabled = !enabled;
                        channel.disabled_at = if enabled { None } else { Some(chrono::Local::now().to_rfc3339()) };
                        result = Some(channel.clone());
                    }
                }
                let channel = result.ok_or_else(|| "通道不存在".to_string())?;
                frps::save_channels(&self.paths, &store);
                drop(store);
                emit_event(&app, "frps.channels", serde_json::to_value(self.channels.lock().map(|g| g.channels.clone()).unwrap_or_default()).unwrap_or(Value::Null));
                Ok(serde_json::to_value(channel).unwrap_or(Value::Null))
            }
            "frps.channel.detail" => {
                let name = str_param(&params, "name").ok_or_else(|| "缺少通道名称".to_string())?;
                let store = self.channels.lock().map_err(|_| "通道状态锁失败")?;
                let channel = store.channels.iter().find(|c| c.name == name).cloned().ok_or_else(|| "通道不存在".to_string())?;
                Ok(serde_json::to_value(channel).unwrap_or(Value::Null))
            }
            "frps.channel.delete" => {
                let name = str_param(&params, "name").ok_or_else(|| "缺少通道名称".to_string())?;
                let force = bool_param(&params, "force", false);
                let online = {
                    let store = self.channels.lock().map_err(|_| "通道状态锁失败")?;
                    store.channels.iter().find(|c| c.name == name).ok_or_else(|| "通道不存在".to_string())?.online
                };
                if online && !force {
                    return Err("通道在线，无法删除；请先在客户端停止该代理".into());
                }
                if online && force && self.frps.lock().map(|g| g.is_running()).unwrap_or(false) {
                    // 强制删除：重启 frps 断开所有连接，清理僵尸在线状态；
                    // 仍然存活的代理会由客户端自动重连并重新注册。
                    let cfg = self.config();
                    FrpsManager::restart(&self.frps, &cfg, &app, self.channels.clone())?;
                }
                let mut store = self.channels.lock().map_err(|_| "通道状态锁失败")?;
                if let Some(index) = store.channels.iter().position(|c| c.name == name) {
                    store.channels.remove(index);
                }
                frps::save_channels(&self.paths, &store);
                drop(store);
                emit_event(&app, "frps.channels", serde_json::to_value(self.channels.lock().map(|g| g.channels.clone()).unwrap_or_default()).unwrap_or(Value::Null));
                Ok(json!({ "ok": true }))
            }
            "frps.channel.forceClose" => {
                let cfg = self.config();
                if self.frps.lock().map(|g| g.is_running()).unwrap_or(false) {
                    FrpsManager::restart(&self.frps, &cfg, &app, self.channels.clone())?;
                }
                Ok(json!({ "ok": true }))
            }
            "frpc.state" => Ok(serde_json::to_value(self.frpc.lock().map(|g| g.state()).unwrap_or_default()).unwrap_or(Value::Null)),
            "frpc.checkName" => {
                let name = str_param(&params, "name").unwrap_or_default();
                let server_addr = str_param(&params, "serverAddr").unwrap_or_default();
                let server_port = params
                    .get("serverPort")
                    .and_then(Value::as_u64)
                    .unwrap_or(7000);
                let token = str_param(&params, "token").unwrap_or_default();
                if name.trim().is_empty() {
                    return Err("代理名称不能为空".into());
                }
                if server_addr.trim().is_empty() {
                    return Err("请填写 frps 服务地址".into());
                }
                if server_port == 0 || server_port > 65535 {
                    return Err("服务端口必须在 1 - 65535 之间".into());
                }
                let cfg = self.config();
                let version = self
                    .frpc
                    .lock()
                    .ok()
                    .and_then(|guard| guard.active_version(cfg.active_version.as_deref()))
                    .ok_or_else(|| "尚未安装 frpc，请先下载一个版本".to_string())?;
                let exe = self.paths.version_exe(&version);
                if !exe.exists() {
                    return Err("尚未安装 frpc，请先下载一个版本".into());
                }
                let exists = check_proxy_name(
                    &self.paths,
                    &cfg,
                    &version,
                    &exe,
                    &name,
                    &server_addr,
                    server_port as u16,
                    &token,
                )?;
                Ok(json!({ "exists": exists }))
            }
            "frpc.start" => {
                let cfg = self.config();
                Ok(serde_json::to_value(FrpcManager::start(&self.frpc, &cfg, &app)?).unwrap_or(Value::Null))
            }
            "frpc.stop" => Ok(serde_json::to_value(FrpcManager::stop(&self.frpc, &app)?).unwrap_or(Value::Null)),
            "frpc.restart" => {
                let cfg = self.config();
                Ok(serde_json::to_value(FrpcManager::restart(&self.frpc, &cfg, &app)?).unwrap_or(Value::Null))
            }
            "frpc.versions" => Ok(self.versions_for("frpc", &self.config())),
            "frpc.activate" => {
                let version = str_param(&params, "version").ok_or_else(|| "缺少版本号".to_string())?;
                if self.frpc.lock().map(|g| g.is_running()).unwrap_or(false) {
                    FrpcManager::stop(&self.frpc, &app)?;
                }
                let mut cfg = self.config();
                if let Ok(mut guard) = self.frpc.lock() {
                    guard.set_active_version(&mut cfg, &version)?;
                }
                self.save_config(&cfg)?;
                let mut result = self.versions_for("frpc", &cfg);
                if let Some(obj) = result.as_object_mut() {
                    obj.insert("state".into(), serde_json::to_value(self.frpc.lock().map(|g| g.state()).unwrap_or_default()).unwrap_or(Value::Null));
                }
                Ok(result)
            }
            "frpc.remove" => {
                let version = str_param(&params, "version").ok_or_else(|| "缺少版本号".to_string())?;
                let mut cfg = self.config();
                if let Ok(mut guard) = self.frpc.lock() {
                    guard.remove_version(&mut cfg, &version)?;
                }
                self.save_config(&cfg)?;
                Ok(self.versions_for("frpc", &cfg))
            }
            "frpc.import" | "frps.import" => {
                let target = if method == "frps.import" { "frps" } else { "frpc" };
                let path = str_param(&params, "path").ok_or_else(|| "NAS 模式请使用上传导入".to_string())?;
                let imported = release::import_local(&self.paths, std::path::Path::new(&path), target)?;
                let mut cfg = self.config();
                if target == "frps" {
                    if cfg.active_frps_version.as_deref().unwrap_or("").is_empty() {
                        cfg.active_frps_version = Some(imported.clone());
                    }
                } else if cfg.active_version.as_deref().unwrap_or("").is_empty() {
                    cfg.active_version = Some(imported.clone());
                }
                self.save_config(&cfg)?;
                Ok(json!({ "cancelled": false, "version": imported }))
            }
            "frpc.releases" => {
                let force = bool_param(&params, "force", false);
                let cfg = self.config();
                let (releases, cached, fetched_at) = release::get_releases(&self.client, &self.paths, force, cfg.settings.download_mirror()).await?;
                let latest = releases.iter().find(|r| !r.prerelease).cloned().or_else(|| releases.first().cloned());
                Ok(json!({ "releases": releases, "cached": cached, "fetchedAt": fetched_at, "latest": latest }))
            }
            "frpc.checkUpdate" => {
                let force = bool_param(&params, "force", true);
                let target = str_param(&params, "target").unwrap_or_else(|| "frpc".into());
                let cfg = self.config();
                let (releases, cached, fetched_at) = release::get_releases(&self.client, &self.paths, force, cfg.settings.download_mirror()).await?;
                let latest = releases.iter().find(|r| !r.prerelease).cloned().or_else(|| releases.first().cloned());
                let current = if target == "frps" {
                    self.frps.lock().ok().and_then(|g| g.active_version(cfg.active_frps_version.as_deref()))
                } else {
                    self.frpc.lock().ok().and_then(|g| g.active_version(cfg.active_version.as_deref()))
                };
                let has_update = match (&current, &latest) {
                    (Some(current), Some(latest)) => crate::frpc::compare_versions(&latest.version, current) == std::cmp::Ordering::Greater,
                    (None, Some(_)) => true,
                    _ => false,
                };
                Ok(json!({
                    "currentVersion": current,
                    "latestVersion": latest.as_ref().map(|l| l.version.clone()),
                    "hasUpdate": has_update,
                    "latest": latest,
                    "cached": cached,
                    "fetchedAt": fetched_at
                }))
            }
            "frpc.download" => {
                let version = str_param(&params, "version").ok_or_else(|| "缺少版本号".to_string())?;
                let url = str_param(&params, "url").ok_or_else(|| "缺少下载地址".to_string())?;
                let size = params.get("size").and_then(Value::as_u64).unwrap_or(0);
                let target = str_param(&params, "target").unwrap_or_else(|| "frpc".into());
                let want_frpc = target == "frpc" || target == "all";
                let want_frps = target == "frps" || target == "all";
                let token = CancellationToken::new();
                {
                    let mut downloads = self.downloads.lock().map_err(|_| "下载状态锁失败")?;
                    if let Some(existing) = downloads.get(&version) {
                        if !existing.is_cancelled() {
                            return Err("该版本正在下载中".into());
                        }
                        downloads.remove(&version);
                    }
                    downloads.insert(version.clone(), token.clone());
                }
                let _guard = DownloadGuard {
                    downloads: self.downloads.clone(),
                    version: version.clone(),
                };
                let cfg = self.config();
                let result = release::download_and_install(&app, &self.paths, &self.client, &version, &url, size, cfg.settings.download_mirror(), &cfg.settings.download_mode, &cfg.settings.download_proxy, token).await;
                drop(_guard);
                let installed = result?;
                let mut cfg = self.config();
                let mut activated = false;
                if want_frpc && self.paths.version_exe(&installed).exists() {
                    cfg.active_version = Some(installed.clone());
                    activated = true;
                }
                if want_frps && self.paths.frps_version_exe(&installed).exists() {
                    cfg.active_frps_version = Some(installed.clone());
                    activated = true;
                }
                if activated {
                    self.save_config(&cfg)?;
                }

                let frpc_running = self.frpc.lock().map(|g| g.is_running()).unwrap_or(false);
                let frps_running = self.frps.lock().map(|g| g.is_running()).unwrap_or(false);
                let mut restart_error = None;
                if want_frpc && frpc_running {
                    if let Err(error) = FrpcManager::restart(&self.frpc, &cfg, &app) {
                        restart_error = Some(format!("frpc 重启失败：{error}"));
                    }
                }
                if want_frps && frps_running {
                    if let Err(error) = FrpsManager::restart(&self.frps, &cfg, &app, self.channels.clone()) {
                        restart_error = Some(format!("frps 重启失败：{error}"));
                    }
                }
                let frpc_versions = self.versions_for("frpc", &cfg);
                let frps_versions = self.versions_for("frps", &cfg);
                let frpc_state = self.frpc.lock().map(|g| g.state()).unwrap_or_default();
                let frps_state = self.frps.lock().map(|g| g.state()).unwrap_or_default();
                Ok(json!({
                    "version": installed,
                    "activated": activated,
                    "activeVersion": frpc_versions.get("activeVersion"),
                    "installed": frpc_versions.get("installed"),
                    "activeFrpsVersion": frps_versions.get("activeVersion"),
                    "installedFrps": frps_versions.get("installed"),
                    "frpcState": frpc_state,
                    "frpsState": frps_state,
                    "restartError": restart_error
                }))
            }
            "frpc.cancelDownload" => {
                let version = str_param(&params, "version").unwrap_or_default();
                let mut cancelled = false;
                if let Ok(downloads) = self.downloads.lock() {
                    if let Some(token) = downloads.get(&version) {
                        token.cancel();
                        cancelled = true;
                    }
                }
                Ok(json!({ "cancelled": cancelled }))
            }
            "logs.read" => {
                let tail = params.get("tail").and_then(Value::as_u64).unwrap_or(300) as usize;
                let target = str_param(&params, "target").unwrap_or_else(|| "frpc".into());
                let (lines, path) = if target == "frps" {
                    (self.frps.lock().map(|g| g.recent_logs(tail)).unwrap_or_default(), self.paths.frps_log_file())
                } else {
                    (self.frpc.lock().map(|g| g.recent_logs(tail)).unwrap_or_default(), self.paths.log_file())
                };
                Ok(json!({ "path": path.to_string_lossy(), "lines": lines }))
            }
            "logs.clear" => {
                let target = str_param(&params, "target").unwrap_or_else(|| "frpc".into());
                if target == "frps" {
                    if let Ok(mut guard) = self.frps.lock() {
                        guard.clear_logs();
                    }
                } else if let Ok(mut guard) = self.frpc.lock() {
                    guard.clear_logs();
                }
                Ok(json!({ "ok": true }))
            }
            "logs.open" | "app.openDataDir" | "app.openFolder" => Ok(json!({
                "ok": true,
                "path": self.paths.root.to_string_lossy(),
                "message": "NAS 模式不支持打开本地文件夹"
            })),
            "app.update.check" => {
                let cfg = self.config();
                let mut result = crate::self_update::check(
                    &self.client,
                    cfg.settings.download_mirror(),
                    &current_version(),
                    &cfg.settings.download_mode,
                    &cfg.settings.download_proxy,
                )
                .await?;
                if let Some(release) = result.release.as_mut() {
                    let name = format!("FrpUI-nas-{}-amd64.fpk", release.version);
                    let url = format!(
                        "https://github.com/{}/releases/download/{}/{}",
                        crate::self_update::APP_REPO,
                        release.tag,
                        name
                    );
                    release.asset = Some(AppUpdateAsset {
                        name,
                        url,
                        size: 0,
                        sha256: String::new(),
                    });
                }
                Ok(serde_json::to_value(result).unwrap_or(Value::Null))
            }
            "app.update.download" => {
                let version = str_param(&params, "version").ok_or_else(|| "缺少版本号".to_string())?;
                let url = str_param(&params, "url").ok_or_else(|| "缺少下载地址".to_string())?;
                let asset = AppUpdateAsset {
                    name: str_param(&params, "name").unwrap_or_else(|| format!("FrpUI-nas-{version}-amd64.fpk")),
                    url,
                    size: params.get("size").and_then(Value::as_u64).unwrap_or(0),
                    sha256: str_param(&params, "sha256").unwrap_or_default(),
                };
                let cfg = self.config();
                let path = crate::self_update::download(
                    &app,
                    &self.paths,
                    &self.client,
                    &asset,
                    cfg.settings.download_mirror(),
                    &cfg.settings.download_mode,
                    &cfg.settings.download_proxy,
                )
                .await?;
                Ok(json!({ "version": version, "path": path }))
            }
            "app.update.install" => {
                let path = str_param(&params, "path").ok_or_else(|| "缺少安装包路径".to_string())?;
                install_fpk(&self.paths, std::path::Path::new(&path))?;
                Ok(json!({ "ok": true, "restarting": true }))
            }
            "app.update.log" => {
                let path = update_log_path(&self.paths);
                let content = std::fs::read_to_string(&path).unwrap_or_default();
                Ok(json!({
                    "path": path.to_string_lossy(),
                    "content": content
                }))
            }
            "window.minimize" | "window.show" | "window.close" | "window.confirmClose" | "window.cancelClose"
            | "window.startDrag" | "window.startResize" | "tray.hide" | "tray.showMain" | "tray.quit"
            | "shell.open" | "clipboard.write" => Ok(json!({ "ok": true })),
            "window.state" => Ok(json!({ "maximized": false })),
            _ => Err(format!("NAS 模式不支持方法：{method}")),
        }
    }
}

fn bool_param(params: &Value, key: &str, default: bool) -> bool {
    params.get(key).and_then(Value::as_bool).unwrap_or(default)
}

fn str_param(params: &Value, key: &str) -> Option<String> {
    params.get(key).and_then(Value::as_str).map(|v| v.to_string())
}

fn validate_proxies(proxies: &[ProxyConfig]) -> Result<(), String> {
    let name_re = regex::Regex::new(r"^[A-Za-z0-9_.-]+$").unwrap();
    let allowed = ["tcp", "udp", "http", "https", "stcp", "xtcp", "sudp"];
    let mut names = std::collections::HashSet::new();
    for proxy in proxies {
        if proxy.name.trim().is_empty() {
            return Err("代理名称不能为空".into());
        }
        if !name_re.is_match(&proxy.name) {
            return Err(format!("代理名称「{}」只能包含字母、数字、下划线、点和短横线", proxy.name));
        }
        if !names.insert(proxy.name.to_lowercase()) {
            return Err(format!("代理名称「{}」重复", proxy.name));
        }
        if !allowed.contains(&proxy.proxy_type.as_str()) {
            return Err(format!("不支持的代理类型：{}", proxy.proxy_type));
        }
        if proxy.enabled && proxy.server_addr.trim().is_empty() {
            return Err(format!("代理「{}」需要填写服务地址", proxy.name));
        }
        if proxy.enabled && proxy.server_port == 0 {
            return Err(format!("代理「{}」的服务端口无效", proxy.name));
        }
        if proxy.local_port == 0 {
            return Err(format!("代理「{}」的本地端口无效", proxy.name));
        }
        if matches!(proxy.proxy_type.as_str(), "http" | "https")
            && proxy.custom_domains.is_empty()
            && proxy.subdomain.as_deref().map(str::trim).unwrap_or("").is_empty()
        {
            return Err(format!("代理「{}」需要填写自定义域名或子域名", proxy.name));
        }
    }
    Ok(())
}

fn current_version() -> String {
    if let Ok(value) = std::env::var("FRPUI_VERSION") {
        let value = value.trim();
        if !value.is_empty() {
            return value.to_string();
        }
    }
    if let Ok(exe) = std::env::current_exe() {
        if let Some(dir) = exe.parent() {
            if let Ok(value) = std::fs::read_to_string(dir.join("version")) {
                let value = value.trim();
                if !value.is_empty() {
                    return value.to_string();
                }
            }
        }
    }
    env!("CARGO_PKG_VERSION").to_string()
}

fn update_log_path(paths: &AppPaths) -> std::path::PathBuf {
    paths.logs_dir().join("update.log")
}

fn append_update_log(paths: &AppPaths, text: &str) {
    let stamp = chrono::Local::now().format("%Y-%m-%d %H:%M:%S");
    let mut block = String::new();
    for part in text.lines() {
        block.push_str(&format!("[{stamp}] {part}\n"));
    }
    if block.is_empty() {
        return;
    }
    use std::io::Write;
    let path = update_log_path(paths);
    if let Some(parent) = path.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    if let Ok(mut file) = std::fs::OpenOptions::new().create(true).append(true).open(&path) {
        let _ = file.write_all(block.as_bytes());
    }
    #[cfg(unix)]
    {
        if let Ok(mut file) = std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open("/var/log/frpui-update.log")
        {
            let _ = file.write_all(block.as_bytes());
        }
        let _ = std::process::Command::new("logger")
            .arg("-t")
            .arg("frpui-update")
            .arg(text)
            .status();
    }
}

fn install_fpk(paths: &AppPaths, path: &std::path::Path) -> Result<(), String> {
    let log_path = update_log_path(paths);
    if let Some(parent) = log_path.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    let _ = std::fs::write(&log_path, "");
    #[cfg(unix)]
    let _ = std::fs::write("/var/log/frpui-update.log", "");
    if !path.exists() {
        let message = format!("安装包不存在：{}", path.display());
        append_update_log(paths, &message);
        return Err(message);
    }
    let size = std::fs::metadata(path).map(|m| m.len()).unwrap_or(0);
    append_update_log(
        paths,
        &format!(
            "开始安装 FPK\n当前版本：{}\n安装包：{}（{} 字节）",
            current_version(),
            path.display(),
            size
        ),
    );
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        use std::process::{Command, Stdio};

        let candidates = [
            "/usr/bin/appcenter-cli",
            "/usr/local/bin/appcenter-cli",
            "/usr/sbin/appcenter-cli",
            "/usr/local/sbin/appcenter-cli",
        ];
        let cli = candidates
            .iter()
            .find(|candidate| std::path::Path::new(candidate).exists())
            .copied()
            .unwrap_or("appcenter-cli");
        let stamp = chrono::Local::now().format("%Y%m%d%H%M%S");
        let script_path = std::env::temp_dir().join(format!("frpui-update-{stamp}.sh"));
        let backup_path = std::env::temp_dir().join(format!("frpui-config-{stamp}.json"));
        let data_backup = std::env::temp_dir().join(format!("frpui-data-{stamp}"));
        let fpk_copy = std::env::temp_dir().join(format!("frpui-update-{stamp}.fpk"));
        std::fs::copy(path, &fpk_copy).map_err(|e| format!("复制安装包失败：{e}"))?;
        let data_dir = paths.root.to_string_lossy().to_string();
        let data_log = update_log_path(paths).to_string_lossy().to_string();
        let fpk = fpk_copy.to_string_lossy().to_string();
        let script = format!(
            r#"#!/bin/sh
LOG="/var/log/frpui-update.log"
DATA_LOG="{data_log}"
DATA="{data_dir}"
FPK="{fpk}"
CLI="{cli}"
BACKUP="{backup_path}"
DATA_BACKUP="{data_backup}"
mkdir -p "$(dirname "$DATA_LOG")" 2>/dev/null
log() {{ echo "[$(date '+%Y-%m-%d %H:%M:%S')] $*" >> "$LOG" 2>/dev/null; echo "[$(date '+%Y-%m-%d %H:%M:%S')] $*" >> "$DATA_LOG" 2>/dev/null; }}
log "===== update helper start pid $$ ====="
log "fpk: $FPK"
log "data: $DATA"
if [ -d "$DATA" ]; then
  cp -a "$DATA" "$DATA_BACKUP" 2>/dev/null && log "data backup ok"
fi
if [ -f "$DATA/config.json" ]; then cp "$DATA/config.json" "$BACKUP" 2>/dev/null && log "config backup ok"; fi
"$CLI" stop frpui >> "$LOG" 2>&1; log "stop exit=$?"
"$CLI" uninstall frpui >> "$LOG" 2>&1; log "uninstall exit=$?"
pkill -f "frpui-server" >> "$LOG" 2>&1 || true
pkill -f "$DATA/frpc" >> "$LOG" 2>&1 || true
pkill -f "$DATA/frps" >> "$LOG" 2>&1 || true
rm -f "$DATA/health.port" "$DATA/frpui.pid"
for i in $(seq 1 20); do
  if ! pgrep -f "frpui-server" >/dev/null 2>&1; then break; fi
  sleep 0.5
done
UNINSTALL_STATUS="$("$CLI" check frpui 2>&1 || true)"
echo "$UNINSTALL_STATUS" >> "$LOG"
if [ "$UNINSTALL_STATUS" = "Installed" ]; then
  log "uninstall failed: app is still installed"
  "$CLI" start frpui >> "$LOG" 2>&1 || true
  rm -f "$FPK"
  exit 1
fi
if [ -d "$DATA_BACKUP" ]; then
  mkdir -p "$DATA"
  cp -a "$DATA_BACKUP/." "$DATA/" 2>/dev/null && log "data restored"
  rm -rf "$DATA_BACKUP"
fi
if [ ! -f "$DATA/config.json" ] && [ -f "$BACKUP" ]; then
  mkdir -p "$DATA"
  cp "$BACKUP" "$DATA/config.json" 2>/dev/null && log "config restored"
fi
rm -f "$BACKUP" "$DATA/health.port" "$DATA/frpui.pid"
"$CLI" install-fpk "$FPK" >> "$LOG" 2>&1; log "install-fpk exit=$?"
if [ -f /var/apps/frpui/manifest ]; then
  log "installed version=$(grep '^version' /var/apps/frpui/manifest | head -n 1 | cut -d= -f2)"
fi
STARTED=0
sleep 5
for attempt in $(seq 1 6); do
  HEALTH_PORT="$(cat "$DATA/health.port" 2>/dev/null || true)"
  if [ -n "$HEALTH_PORT" ] && curl -fsS --max-time 2 "http://127.0.0.1:$HEALTH_PORT/api/health" >/dev/null 2>&1; then
    log "auto-start healthy"
    STARTED=1
    break
  fi
  "$CLI" start frpui >> "$LOG" 2>&1; log "start attempt=$attempt exit=$?"
  for i in $(seq 1 30); do
    HEALTH_PORT="$(cat "$DATA/health.port" 2>/dev/null || true)"
    if [ -n "$HEALTH_PORT" ] && curl -fsS --max-time 2 "http://127.0.0.1:$HEALTH_PORT/api/health" >/dev/null 2>&1; then
      log "service healthy on attempt $attempt"
      STARTED=1
      break
    fi
    sleep 1
  done
  if [ "$STARTED" = "1" ]; then break; fi
  sleep 3
done
if [ "$STARTED" = "0" ]; then log "service did not become healthy after retries"; fi
rm -f "$FPK"
log "===== update helper done ====="
"#,
            data_log = data_log,
            data_dir = data_dir,
            fpk = fpk,
            cli = cli,
            backup_path = backup_path.display(),
            data_backup = data_backup.display(),
        );
        std::fs::write(&script_path, script).map_err(|e| format!("写入更新脚本失败：{e}"))?;
        let _ = std::fs::set_permissions(&script_path, std::fs::Permissions::from_mode(0o700));
        append_update_log(
            paths,
            &format!(
                "更新方式：卸载旧版本后重新安装（保留数据目录）\n脚本：{}\n命令：{} uninstall frpui && {} install-fpk {}",
                script_path.display(),
                cli,
                cli,
                path.display()
            ),
        );
        let child = Command::new("setsid")
            .arg("/bin/sh")
            .arg(&script_path)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn();
        match child {
            Ok(child) => {
                append_update_log(paths, &format!("更新脚本已启动：PID {}", child.id()));
                Ok(())
            }
            Err(e) => {
                let message = format!("启动更新脚本失败：{e}");
                append_update_log(paths, &message);
                Err(message)
            }
        }
    }
    #[cfg(not(unix))]
    {
        let message = "NAS 安装仅支持 Linux".to_string();
        append_update_log(paths, &message);
        Err(message)
    }
}

mod config;
mod events;
mod frpc;
mod frps;
mod models;
mod paths;
mod process;
mod release;
mod self_update;

use crate::events::emit_event;
use crate::frpc::{compare_versions, FrpcManager};
use crate::frps::FrpsManager;
use crate::models::{
    AppConfig, AppUpdateAsset, ChannelStore, EnabledModes, FrpcState, ProxyConfig,
    SaveConfigPayload,
};
use crate::paths::AppPaths;
use serde::Deserialize;
use serde_json::{json, Value};
use std::cmp::Ordering;
use std::collections::HashMap;
use std::process::Command;
use std::sync::atomic::{AtomicBool, Ordering as AtomicOrdering};
use std::sync::{Arc, Mutex};
use tauri::tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent};
use tauri::{AppHandle, Manager, State, WebviewWindow, WindowEvent};
use tokio_util::sync::CancellationToken;

fn append_update_log(paths: &AppPaths, text: &str) {
    let dir = paths.logs_dir();
    let _ = std::fs::create_dir_all(&dir);
    let path = dir.join("update.log");
    if let Ok(mut file) = std::fs::OpenOptions::new().create(true).append(true).open(path) {
        use std::io::Write;
        let _ = writeln!(
            file,
            "[{}] {}",
            chrono::Local::now().format("%Y-%m-%d %H:%M:%S"),
            text
        );
    }
}

fn update_log_value(paths: &AppPaths) -> Value {
    let path = paths.logs_dir().join("update.log");
    let mut content = std::fs::read_to_string(&path).unwrap_or_default();
    if content.trim().is_empty() {
        content = "暂无更新日志".to_string();
    }
    json!({
        "path": path.to_string_lossy(),
        "content": content,
    })
}

pub struct AppState {
    paths: AppPaths,
    config: Mutex<AppConfig>,
    frpc: Arc<Mutex<FrpcManager>>,
    frps: Arc<Mutex<FrpsManager>>,
    channels: Arc<Mutex<ChannelStore>>,
    client: reqwest::Client,
    downloads: Mutex<HashMap<String, CancellationToken>>,
    ready_called: AtomicBool,
    startup_shown: AtomicBool,
    exit_prompt: AtomicBool,
    allow_close: AtomicBool,
    tray: Mutex<Option<tauri::tray::TrayIcon<tauri::Wry>>>,
}

impl AppState {
    fn new() -> Self {
        let paths = AppPaths::new();
        let cfg = config::load(&paths);
        let channels = frps::load_channels(&paths);
        let client = reqwest::Client::builder()
            .user_agent("FrpUI/1.0.0")
            .build()
            .unwrap_or_else(|_| reqwest::Client::new());
        Self {
            frpc: Arc::new(Mutex::new(FrpcManager::new(paths.clone()))),
            frps: Arc::new(Mutex::new(FrpsManager::new(paths.clone()))),
            channels: Arc::new(Mutex::new(channels)),
            paths,
            config: Mutex::new(cfg),
            client,
            downloads: Mutex::new(HashMap::new()),
            ready_called: AtomicBool::new(false),
            startup_shown: AtomicBool::new(false),
            exit_prompt: AtomicBool::new(false),
            allow_close: AtomicBool::new(false),
            tray: Mutex::new(None),
        }
    }

    fn config(&self) -> AppConfig {
        self.config.lock().map(|c| c.clone()).unwrap_or_default()
    }

    fn save_config(&self, cfg: &AppConfig) -> Result<(), String> {
        config::save(&self.paths, cfg)?;
        if let Ok(mut guard) = self.config.lock() {
            *guard = cfg.clone();
        }
        Ok(())
    }

    fn versions_json(&self) -> Value {
        let cfg = self.config();
        self.versions_for("frpc", &cfg)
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

    fn snapshot_json(&self, window: &WebviewWindow) -> Value {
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
            "window": { "maximized": window.is_maximized().unwrap_or(false) }
        })
    }
}

#[derive(Debug, Deserialize)]
struct DownloadParams {
    version: String,
    url: String,
    #[serde(default)]
    size: u64,
    #[serde(default)]
    target: String,
}

#[derive(Debug, Deserialize)]
struct AppUpdateDownloadParams {
    version: String,
    url: String,
    #[serde(default)]
    name: String,
    #[serde(default)]
    sha256: String,
    #[serde(default)]
    size: u64,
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
            return Err(format!(
                "代理名称「{}」只能包含字母、数字、下划线、点和短横线",
                proxy.name
            ));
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
            && proxy
                .subdomain
                .as_deref()
                .map(str::trim)
                .unwrap_or("")
                .is_empty()
        {
            return Err(format!("代理「{}」需要填写自定义域名或子域名", proxy.name));
        }
    }
    Ok(())
}

fn open_path(path: &std::path::Path, select: bool) -> Result<(), String> {
    let mut command = Command::new("explorer");
    if select {
        command.arg(format!("/select,{}", path.display()));
    } else {
        command.arg(path);
    }
    command.spawn().map_err(|e| format!("打开目录失败：{e}"))?;
    Ok(())
}

fn open_url(url: &str) -> Result<(), String> {
    let lower = url.to_lowercase();
    if !(lower.starts_with("http://")
        || lower.starts_with("https://")
        || lower.starts_with("mailto:"))
    {
        return Err("仅支持打开 http、https 或 mailto 链接".into());
    }
    open::that(url).map_err(|e| format!("打开链接失败：{e}"))?;
    Ok(())
}

fn resize_direction(edge: &str) -> Option<tauri_runtime::ResizeDirection> {
    use tauri_runtime::ResizeDirection;
    Some(match edge {
        "left" => ResizeDirection::West,
        "right" => ResizeDirection::East,
        "top" => ResizeDirection::North,
        "topleft" => ResizeDirection::NorthWest,
        "topright" => ResizeDirection::NorthEast,
        "bottom" => ResizeDirection::South,
        "bottomleft" => ResizeDirection::SouthWest,
        "bottomright" => ResizeDirection::SouthEast,
        _ => return None,
    })
}

fn save_window_state(window: &tauri::Window, state: &AppState) {
    let Ok(size) = window.outer_size() else {
        return;
    };
    let scale = window.scale_factor().unwrap_or(1.0);
    let mut cfg = state.config();
    cfg.window.width = (size.width as f64 / scale).round().max(320.0) as u32;
    cfg.window.height = (size.height as f64 / scale).round().max(240.0) as u32;
    cfg.window.maximized = window.is_maximized().unwrap_or(false);
    let _ = state.save_config(&cfg);
}

#[tauri::command]
async fn rpc(
    method: String,
    params: Option<Value>,
    app: AppHandle,
    state: State<'_, AppState>,
    window: WebviewWindow,
) -> Result<Value, String> {
    let params = params.unwrap_or_else(|| json!({}));
    match method.as_str() {
        "app.info" => Ok(json!({
            "version": env!("CARGO_PKG_VERSION"),
            "dataDir": state.paths.root.to_string_lossy(),
            "logPath": state.paths.log_file().to_string_lossy(),
            "os": std::env::consts::OS,
            "arch": if std::env::consts::ARCH == "x86_64" { "x64" } else { std::env::consts::ARCH },
            "maximized": window.is_maximized().unwrap_or(false)
        })),
        "app.ready" => {
            if state.ready_called.swap(true, AtomicOrdering::SeqCst) {
                return Ok(json!({ "autoStarted": false, "error": null }));
            }
            let cfg = state.config();
            let mut auto_started = false;
            let mut error = None;
            let running = state.frpc.lock().map(|g| g.is_running()).unwrap_or(false);
            if cfg.settings.auto_start_frpc && cfg.enabled_modes.frpc && !running {
                match FrpcManager::start(&state.frpc, &cfg, &app) {
                    Ok(_) => auto_started = true,
                    Err(e) => error = Some(e),
                }
            }
            let frps_running = state.frps.lock().map(|g| g.is_running()).unwrap_or(false);
            if cfg.settings.auto_start_frps && cfg.enabled_modes.frps && !frps_running {
                match FrpsManager::start(&state.frps, &cfg, &app, state.channels.clone()) {
                    Ok(_) => auto_started = true,
                    Err(e) => {
                        if error.is_none() {
                            error = Some(e);
                        }
                    }
                }
            }
            let versions = state.versions_json();
            Ok(json!({
                "autoStarted": auto_started,
                "error": error,
                "activeVersion": versions.get("activeVersion"),
                "installed": versions.get("installed")
            }))
        }
        "config.get" => Ok(state.snapshot_json(&window)),
        "config.save" => {
            let payload: SaveConfigPayload = serde_json::from_value(params)
                .map_err(|e| format!("配置参数无效：{e}"))?;
            let mut cfg = state.config();
            let previous = cfg.clone();
            let server = payload.server.unwrap_or_else(|| cfg.server.clone());
            let proxies = payload.proxies.unwrap_or_else(|| cfg.proxies.clone());
            validate_proxies(&proxies)?;
            cfg.server = server;
            cfg.proxies = proxies;
            if let Some(settings) = payload.settings {
                if settings.auto_start_app != cfg.settings.auto_start_app {
                    apply_autostart(settings.auto_start_app)?;
                }
                cfg.settings = settings;
            }
            if let Some(frps) = payload.frps {
                if frps.bind_port == 0 {
                    return Err("frps 服务端口不能为空".into());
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
            state.save_config(&cfg)?;

            let running = state.frpc.lock().map(|g| g.is_running()).unwrap_or(false);
            let mut restarted = false;
            let mut restart_error = None;
            if running {
                if payload.restart_if_running {
                    if cfg.proxies.iter().any(|proxy| proxy.enabled) {
                        match FrpcManager::restart(&state.frpc, &cfg, &app) {
                            Ok(_) => restarted = true,
                            Err(e) => restart_error = Some(e),
                        }
                    } else {
                        // 没有启用任何代理时直接停止 frpc，不把“无代理可启动”当成重启失败。
                        let _ = FrpcManager::stop(&state.frpc, &app);
                    }
                } else if let Ok(mut guard) = state.frpc.lock() {
                    let frpc_changed = cfg.server != previous.server || cfg.proxies != previous.proxies;
                    if frpc_changed {
                        if let Some(next) = guard.mark_dirty() {
                            drop(guard);
                            emit_event(&app, "frpc.state", serde_json::to_value(next).unwrap_or(Value::Null));
                        }
                    }
                }
            }
            if !cfg.enabled_modes.frpc {
                if state.frpc.lock().map(|g| g.is_running()).unwrap_or(false) {
                    let _ = FrpcManager::stop(&state.frpc, &app);
                }
            }
            let frps_running = state.frps.lock().map(|g| g.is_running()).unwrap_or(false);
            let mut frps_restarted = false;
            let mut frps_restart_error = None;
            if !cfg.enabled_modes.frps {
                if frps_running {
                    let _ = FrpsManager::stop(&state.frps, &app);
                }
            } else if frps_running {
                if payload.restart_if_running {
                    match FrpsManager::restart(
                        &state.frps,
                        &cfg,
                        &app,
                        state.channels.clone(),
                    ) {
                        Ok(_) => frps_restarted = true,
                        Err(e) => frps_restart_error = Some(e),
                    }
                } else if let Ok(mut guard) = state.frps.lock() {
                    let frps_changed = cfg.frps != previous.frps;
                    if frps_changed {
                        if let Some(next) = guard.mark_dirty() {
                            drop(guard);
                            emit_event(
                                &app,
                                "frps.state",
                                serde_json::to_value(next).unwrap_or(Value::Null),
                            );
                        }
                    }
                }
            }
            let frps_state = state.frps.lock().map(|g| g.state()).unwrap_or_default();
            let frpc_state = state.frpc.lock().map(|g| g.state()).unwrap_or_default();
            Ok(json!({
                "saved": true,
                "restarted": restarted,
                "restartError": restart_error,
                "frpsRestarted": frps_restarted,
                "frpsRestartError": frps_restart_error,
                "state": frpc_state,
                "frpsState": frps_state
            }))
        }
        "app.update.check" => {
            let cfg = state.config();
            let result = self_update::check(
                &state.client,
                cfg.settings.download_mirror(),
                env!("CARGO_PKG_VERSION"),
                &cfg.settings.download_mode,
                &cfg.settings.download_proxy,
            )
            .await?;
            Ok(serde_json::to_value(result).unwrap_or(Value::Null))
        }
        "app.update.download" => {
            let payload: AppUpdateDownloadParams = serde_json::from_value(params)
                .map_err(|e| format!("更新参数无效：{e}"))?;
            let cfg = state.config();
            let asset = AppUpdateAsset {
                name: if payload.name.is_empty() {
                    "FrpUI.exe".into()
                } else {
                    payload.name
                },
                url: payload.url,
                size: payload.size,
                sha256: payload.sha256,
            };
            append_update_log(
                &state.paths,
                &format!("开始下载 FrpUI {}（{} 字节）", payload.version, asset.size),
            );
            let path = match self_update::download(
                &app,
                &state.paths,
                &state.client,
                &asset,
                cfg.settings.download_mirror(),
                &cfg.settings.download_mode,
                &cfg.settings.download_proxy,
            )
            .await
            {
                Ok(path) => path,
                Err(error) => {
                    append_update_log(&state.paths, &format!("下载失败：{error}"));
                    return Err(error);
                }
            };
            append_update_log(
                &state.paths,
                &format!("下载完成：{}", path.to_string_lossy()),
            );
            Ok(json!({
                "version": payload.version,
                "path": path.to_string_lossy()
            }))
        }
        "app.update.log" => Ok(update_log_value(&state.paths)),
        "app.update.install" => {
            let path = str_param(&params, "path").ok_or_else(|| "缺少更新包路径".to_string())?;
            append_update_log(
                &state.paths,
                &format!("开始安装更新包：{path}"),
            );
            if let Err(error) = self_update::install(&app, &state.paths, std::path::Path::new(&path)) {
                append_update_log(&state.paths, &format!("安装失败：{error}"));
                return Err(error);
            }
            append_update_log(&state.paths, "安装脚本已启动，准备退出应用");
            let _ = FrpcManager::stop(&state.frpc, &app);
            let _ = FrpsManager::stop(&state.frps, &app);
            state.allow_close.store(true, AtomicOrdering::SeqCst);
            let handle = app.clone();
            std::thread::spawn(move || {
                std::thread::sleep(std::time::Duration::from_millis(700));
                handle.exit(0);
            });
            Ok(json!({ "ok": true, "restarting": true }))
        }
        "modes.set" => {
            let mut cfg = state.config();
            let frpc = bool_param(&params, "frpc", cfg.enabled_modes.frpc);
            let frps = bool_param(&params, "frps", cfg.enabled_modes.frps);
            if !frpc && !frps {
                return Err("客户端和服务端至少启用一个".into());
            }
            cfg.enabled_modes = EnabledModes { frpc, frps };
            cfg.default_view = if cfg.default_view == "frps" && !frps { "frpc".into() } else { cfg.default_view.clone() };
            state.save_config(&cfg)?;
            if !frpc && state.frpc.lock().map(|g| g.is_running()).unwrap_or(false) {
                let _ = FrpcManager::stop(&state.frpc, &app);
            }
            if !frps && state.frps.lock().map(|g| g.is_running()).unwrap_or(false) {
                let _ = FrpsManager::stop(&state.frps, &app);
            }
            Ok(json!({ "ok": true, "enabledModes": cfg.enabled_modes, "defaultView": cfg.default_view }))
        }
        "frps.state" => Ok(serde_json::to_value(
            state.frps.lock().map(|g| g.state()).unwrap_or_default(),
        )
        .unwrap_or(Value::Null)),
        "frps.start" => {
            let cfg = state.config();
            let result = FrpsManager::start(&state.frps, &cfg, &app, state.channels.clone())?;
            Ok(serde_json::to_value(result).unwrap_or(Value::Null))
        }
        "frps.stop" => {
            let result = FrpsManager::stop(&state.frps, &app)?;
            Ok(serde_json::to_value(result).unwrap_or(Value::Null))
        }
        "frps.restart" => {
            let cfg = state.config();
            let result = FrpsManager::restart(&state.frps, &cfg, &app, state.channels.clone())?;
            Ok(serde_json::to_value(result).unwrap_or(Value::Null))
        }
        "frps.versions" => {
            let cfg = state.config();
            Ok(state.versions_for("frps", &cfg))
        }
        "frps.activate" => {
            let version = str_param(&params, "version").ok_or_else(|| "缺少版本号".to_string())?;
            if state.frps.lock().map(|g| g.is_running()).unwrap_or(false) {
                FrpsManager::stop(&state.frps, &app)?;
            }
            let mut cfg = state.config();
            if let Ok(mut guard) = state.frps.lock() {
                guard.set_active_version(&mut cfg, &version)?;
            }
            state.save_config(&cfg)?;
            Ok(state.versions_for("frps", &cfg))
        }
        "frps.remove" => {
            let version = str_param(&params, "version").ok_or_else(|| "缺少版本号".to_string())?;
            let mut cfg = state.config();
            if let Ok(mut guard) = state.frps.lock() {
                guard.remove_version(&mut cfg, &version)?;
            }
            state.save_config(&cfg)?;
            Ok(state.versions_for("frps", &cfg))
        }
        "frps.import" => {
            let paths = state.paths.clone();
            let file = tokio::task::spawn_blocking(|| {
                rfd::FileDialog::new()
                    .set_title("选择 frps.exe 或 frp 发布包")
                    .add_filter("frps 程序", &["exe"])
                    .add_filter("压缩包", &["zip"])
                    .add_filter("所有文件", &["*"])
                    .pick_file()
            })
            .await
            .map_err(|e| format!("打开文件选择器失败：{e}"))?;
            let Some(file) = file else {
                return Ok(json!({ "cancelled": true }));
            };
            let imported = tokio::task::spawn_blocking(move || {
                release::import_local(&paths, &file, "frps")
            })
            .await
            .map_err(|e| format!("导入失败：{e}"))??;
            let mut cfg = state.config();
            let active = state
                .frps
                .lock()
                .ok()
                .and_then(|g| g.active_version(cfg.active_frps_version.as_deref()));
            if cfg.active_frps_version.as_deref().unwrap_or("").is_empty() || active.is_none() {
                cfg.active_frps_version = Some(imported.clone());
                state.save_config(&cfg)?;
            }
            Ok(json!({ "cancelled": false, "version": imported }))
        }
        "frps.channels" => Ok(serde_json::to_value(
            state.channels.lock().map(|g| g.channels.clone()).unwrap_or_default(),
        )
        .unwrap_or(Value::Null)),
        "frps.channel.setEnabled" => {
            let name = str_param(&params, "name").ok_or_else(|| "缺少通道名称".to_string())?;
            let enabled = bool_param(&params, "enabled", true);
            let mut store = state.channels.lock().map_err(|_| "通道状态锁失败")?;
            let mut result = None;
            for channel in &mut store.channels {
                if channel.name == name {
                    channel.disabled = !enabled;
                    channel.disabled_at = if enabled {
                        None
                    } else {
                        Some(chrono::Local::now().to_rfc3339())
                    };
                    result = Some(channel.clone());
                }
            }
            let channel = result.ok_or_else(|| "通道不存在".to_string())?;
            frps::save_channels(&state.paths, &store);
            drop(store);
            emit_event(
                &app,
                "frps.channels",
                serde_json::to_value(
                    state.channels.lock().map(|g| g.channels.clone()).unwrap_or_default(),
                )
                .unwrap_or(Value::Null),
            );
            Ok(serde_json::to_value(channel).unwrap_or(Value::Null))
        }
        "frps.channel.detail" => {
            let name = str_param(&params, "name").ok_or_else(|| "缺少通道名称".to_string())?;
            let store = state.channels.lock().map_err(|_| "通道状态锁失败")?;
            let channel = store
                .channels
                .iter()
                .find(|c| c.name == name)
                .cloned()
                .ok_or_else(|| "通道不存在".to_string())?;
            Ok(serde_json::to_value(channel).unwrap_or(Value::Null))
        }
        "frps.channel.delete" => {
            let name = str_param(&params, "name").ok_or_else(|| "缺少通道名称".to_string())?;
            let force = bool_param(&params, "force", false);
            let online = {
                let store = state.channels.lock().map_err(|_| "通道状态锁失败")?;
                store
                    .channels
                    .iter()
                    .find(|c| c.name == name)
                    .ok_or_else(|| "通道不存在".to_string())?
                    .online
            };
            if online && !force {
                return Err("通道在线，无法删除；请先在客户端停止该代理".into());
            }
            if online && force && state.frps.lock().map(|g| g.is_running()).unwrap_or(false) {
                // 强制删除：重启 frps 断开所有连接，清理僵尸在线状态；
                // 仍然存活的代理会由客户端自动重连并重新注册。
                let cfg = state.config();
                FrpsManager::restart(&state.frps, &cfg, &app, state.channels.clone())?;
            }
            let mut store = state.channels.lock().map_err(|_| "通道状态锁失败")?;
            if let Some(index) = store.channels.iter().position(|c| c.name == name) {
                store.channels.remove(index);
            }
            frps::save_channels(&state.paths, &store);
            drop(store);
            emit_event(
                &app,
                "frps.channels",
                serde_json::to_value(
                    state.channels.lock().map(|g| g.channels.clone()).unwrap_or_default(),
                )
                .unwrap_or(Value::Null),
            );
            Ok(json!({ "ok": true }))
        }
        "frps.channel.forceClose" => {
            let cfg = state.config();
            if state.frps.lock().map(|g| g.is_running()).unwrap_or(false) {
                FrpsManager::restart(&state.frps, &cfg, &app, state.channels.clone())?;
            }
            Ok(json!({ "ok": true }))
        }
        "frpc.state" => Ok(serde_json::to_value(
            state.frpc.lock().map(|g| g.state()).unwrap_or_default(),
        )
        .unwrap_or(Value::Null)),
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
            let cfg = state.config();
            let version = state
                .frpc
                .lock()
                .ok()
                .and_then(|guard| guard.active_version(cfg.active_version.as_deref()))
                .ok_or_else(|| "尚未安装 frpc，请先下载一个版本".to_string())?;
            let exe = state.paths.version_exe(&version);
            if !exe.exists() {
                return Err("尚未安装 frpc，请先下载一个版本".into());
            }
            let exists = crate::frpc::check_proxy_name(
                &state.paths,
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
            let cfg = state.config();
            let result = FrpcManager::start(&state.frpc, &cfg, &app)?;
            Ok(serde_json::to_value(result).unwrap_or(Value::Null))
        }
        "frpc.stop" => {
            let result = FrpcManager::stop(&state.frpc, &app)?;
            Ok(serde_json::to_value(result).unwrap_or(Value::Null))
        }
        "frpc.restart" => {
            let cfg = state.config();
            let result = FrpcManager::restart(&state.frpc, &cfg, &app)?;
            Ok(serde_json::to_value(result).unwrap_or(Value::Null))
        }
        "frpc.versions" => Ok(state.versions_json()),
        "frpc.activate" => {
            let version = str_param(&params, "version").ok_or_else(|| "缺少版本号".to_string())?;
            let running = state.frpc.lock().map(|g| g.is_running()).unwrap_or(false);
            if running {
                FrpcManager::stop(&state.frpc, &app)?;
            }
            let mut cfg = state.config();
            if let Ok(mut guard) = state.frpc.lock() {
                guard.set_active_version(&mut cfg, &version)?;
            }
            state.save_config(&cfg)?;
            let mut result = state.versions_json();
            if let Some(obj) = result.as_object_mut() {
                obj.insert(
                    "state".into(),
                    serde_json::to_value(
                        state.frpc.lock().map(|g| g.state()).unwrap_or_default(),
                    )
                    .unwrap_or(Value::Null),
                );
            }
            Ok(result)
        }
        "frpc.remove" => {
            let version = str_param(&params, "version").ok_or_else(|| "缺少版本号".to_string())?;
            let mut cfg = state.config();
            if let Ok(mut guard) = state.frpc.lock() {
                guard.remove_version(&mut cfg, &version)?;
            }
            state.save_config(&cfg)?;
            Ok(state.versions_json())
        }
        "frpc.import" => {
            let paths = state.paths.clone();
            let file = tokio::task::spawn_blocking(|| {
                rfd::FileDialog::new()
                    .set_title("选择 frpc.exe 或 frp 发布包")
                    .add_filter("frpc 程序", &["exe"])
                    .add_filter("压缩包", &["zip"])
                    .add_filter("所有文件", &["*"])
                    .pick_file()
            })
            .await
            .map_err(|e| format!("打开文件选择器失败：{e}"))?;
            let Some(file) = file else {
                return Ok(json!({ "cancelled": true }));
            };
            let imported = tokio::task::spawn_blocking(move || release::import_local(&paths, &file, "frpc"))
                .await
                .map_err(|e| format!("导入失败：{e}"))??;
            let mut cfg = state.config();
            let active = state
                .frpc
                .lock()
                .ok()
                .and_then(|g| g.active_version(cfg.active_version.as_deref()));
            if cfg.active_version.as_deref().unwrap_or("").is_empty() || active.is_none() {
                cfg.active_version = Some(imported.clone());
                state.save_config(&cfg)?;
            }
            let versions = state.versions_json();
            Ok(json!({
                "cancelled": false,
                "version": imported,
                "activeVersion": versions.get("activeVersion"),
                "installed": versions.get("installed")
            }))
        }
        "frpc.releases" => {
            let force = bool_param(&params, "force", false);
            let cfg = state.config();
            let (releases, cached, fetched_at) = release::get_releases(
                &state.client,
                &state.paths,
                force,
                &cfg.settings.download_mirror(),
            )
            .await?;
            let latest = releases
                .iter()
                .find(|r| !r.prerelease)
                .cloned()
                .or_else(|| releases.first().cloned());
            Ok(json!({
                "releases": releases,
                "cached": cached,
                "fetchedAt": fetched_at,
                "latest": latest
            }))
        }
        "frpc.checkUpdate" => {
            let force = bool_param(&params, "force", true);
            let target = str_param(&params, "target").unwrap_or_else(|| "frpc".into());
            let cfg = state.config();
            let (releases, cached, fetched_at) = release::get_releases(
                &state.client,
                &state.paths,
                force,
                &cfg.settings.download_mirror(),
            )
            .await?;
            let latest = releases
                .iter()
                .find(|r| !r.prerelease)
                .cloned()
                .or_else(|| releases.first().cloned());
            let current = if target == "frps" {
                state
                    .frps
                    .lock()
                    .ok()
                    .and_then(|g| g.active_version(cfg.active_frps_version.as_deref()))
            } else {
                state
                    .frpc
                    .lock()
                    .ok()
                    .and_then(|g| g.active_version(cfg.active_version.as_deref()))
            };
            let has_update = latest
                .as_ref()
                .map(|l| {
                    current
                        .as_deref()
                        .map(|c| compare_versions(&l.version, c) == Ordering::Greater)
                        .unwrap_or(false)
                })
                .unwrap_or(false);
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
            let download: DownloadParams = serde_json::from_value(params)
                .map_err(|e| format!("下载参数无效：{e}"))?;
            let version = download.version.clone();
            let token = CancellationToken::new();
            {
                let mut downloads = state.downloads.lock().map_err(|_| "下载状态锁失败")?;
                if downloads.contains_key(&version) {
                    return Err("该版本正在下载中".into());
                }
                downloads.insert(version.clone(), token.clone());
            }
            let cfg = state.config();
            let result = release::download_and_install(
                &app,
                &state.paths,
                &state.client,
                &version,
                &download.url,
                download.size,
                cfg.settings.download_mirror(),
                &cfg.settings.download_mode,
                &cfg.settings.download_proxy,
                token,
            )
            .await;
            if let Ok(mut downloads) = state.downloads.lock() {
                downloads.remove(&version);
            }
            let installed_version = result?;
            let target = if download.target.is_empty() {
                "frpc".to_string()
            } else {
                download.target.clone()
            };
            let want_frpc = target == "frpc" || target == "all";
            let want_frps = target == "frps" || target == "all";

            let mut cfg = state.config();
            let mut activated = false;
            if want_frpc && state.paths.version_exe(&installed_version).exists() {
                cfg.active_version = Some(installed_version.clone());
                activated = true;
            }
            if want_frps && state.paths.frps_version_exe(&installed_version).exists() {
                cfg.active_frps_version = Some(installed_version.clone());
                activated = true;
            }
            if activated {
                state.save_config(&cfg)?;
            }

            let frpc_running = state.frpc.lock().map(|g| g.is_running()).unwrap_or(false);
            let frps_running = state.frps.lock().map(|g| g.is_running()).unwrap_or(false);
            let mut restart_error = None;
            if want_frpc && frpc_running {
                if let Err(error) = FrpcManager::restart(&state.frpc, &cfg, &app) {
                    restart_error = Some(format!("frpc 重启失败：{error}"));
                }
            }
            if want_frps && frps_running {
                if let Err(error) = FrpsManager::restart(&state.frps, &cfg, &app, state.channels.clone()) {
                    restart_error = Some(format!("frps 重启失败：{error}"));
                }
            }
            let versions = state.versions_json();
            let frps_versions = state.versions_for("frps", &cfg);
            let frpc_state = state.frpc.lock().map(|g| g.state()).unwrap_or_default();
            let frps_state = state.frps.lock().map(|g| g.state()).unwrap_or_default();
            Ok(json!({
                "version": installed_version,
                "activated": activated,
                "activeVersion": versions.get("activeVersion"),
                "installed": versions.get("installed"),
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
            if let Ok(downloads) = state.downloads.lock() {
                if let Some(token) = downloads.get(&version) {
                    token.cancel();
                    cancelled = true;
                }
            }
            Ok(json!({ "cancelled": cancelled }))
        }
        "logs.read" => {
            let tail = params
                .get("tail")
                .and_then(Value::as_u64)
                .unwrap_or(300) as usize;
            let target = str_param(&params, "target").unwrap_or_else(|| "frpc".into());
            let (lines, path) = if target == "frps" {
                (
                    state.frps.lock().map(|g| g.recent_logs(tail)).unwrap_or_default(),
                    state.paths.frps_log_file(),
                )
            } else {
                (
                    state.frpc.lock().map(|g| g.recent_logs(tail)).unwrap_or_default(),
                    state.paths.log_file(),
                )
            };
            Ok(json!({
                "path": path.to_string_lossy(),
                "lines": lines
            }))
        }
        "logs.clear" => {
            let target = str_param(&params, "target").unwrap_or_else(|| "frpc".into());
            if target == "frps" {
                if let Ok(mut guard) = state.frps.lock() {
                    guard.clear_logs();
                }
            } else if let Ok(mut guard) = state.frpc.lock() {
                guard.clear_logs();
            }
            Ok(json!({ "ok": true }))
        }
        "logs.open" => {
            let target = str_param(&params, "target").unwrap_or_else(|| "frpc".into());
            let path = if target == "frps" {
                state.paths.frps_log_file()
            } else {
                state.paths.log_file()
            };
            open_path(&path, true)?;
            Ok(json!({ "ok": true }))
        }
        "app.openDataDir" => {
            open_path(&state.paths.root, false)?;
            Ok(json!({ "ok": true }))
        }
        "app.openFolder" => {
            let which = str_param(&params, "which").unwrap_or_else(|| "data".into());
            let path = match which.as_str() {
                "frpc" => state.paths.versions_dir(),
                "frps" => state.paths.frps_versions_dir(),
                "logs" => state.paths.logs_dir(),
                _ => state.paths.root.clone(),
            };
            open_path(&path, false)?;
            Ok(json!({ "ok": true }))
        }
        "window.minimize" => {
            window.minimize().map_err(|e| e.to_string())?;
            Ok(json!({ "ok": true }))
        }
        "window.show" => {
            state.startup_shown.store(true, AtomicOrdering::SeqCst);
            if !std::env::args().any(|arg| arg == "--autostart") {
                show_main_window(&app);
            }
            Ok(json!({ "ok": true }))
        }
        "window.close" => {
            save_window_state(&window.as_ref().window(), &state);
            window.hide().map_err(|e| e.to_string())?;
            Ok(json!({ "ok": true }))
        }
        "window.confirmClose" => {
            let _ = FrpcManager::stop(&state.frpc, &app);
            let _ = FrpsManager::stop(&state.frps, &app);
            state.allow_close.store(true, AtomicOrdering::SeqCst);
            state.exit_prompt.store(false, AtomicOrdering::SeqCst);
            save_window_state(&window.as_ref().window(), &state);
            window.close().map_err(|e| e.to_string())?;
            Ok(json!({ "ok": true }))
        }
        "window.cancelClose" => {
            state.exit_prompt.store(false, AtomicOrdering::SeqCst);
            Ok(json!({ "ok": true }))
        }
        "window.startDrag" => {
            window.start_dragging().map_err(|e| e.to_string())?;
            Ok(json!({ "ok": true }))
        }
        "window.startResize" => {
            let edge = str_param(&params, "edge").unwrap_or_default();
            if let Some(direction) = resize_direction(&edge) {
                window
                    .as_ref()
                    .window()
                    .start_resize_dragging(direction)
                    .map_err(|e| e.to_string())?;
            }
            Ok(json!({ "ok": true }))
        }
        "window.state" => Ok(json!({ "maximized": window.is_maximized().unwrap_or(false) })),
        "shell.open" => {
            let url = str_param(&params, "url").ok_or_else(|| "缺少链接".to_string())?;
            open_url(&url)?;
            Ok(json!({ "ok": true }))
        }
        "clipboard.write" => {
            let text = str_param(&params, "text").unwrap_or_default();
            tokio::task::spawn_blocking(move || {
                let mut clipboard = arboard::Clipboard::new().map_err(|e| format!("剪贴板不可用：{e}"))?;
                clipboard.set_text(text).map_err(|e| format!("复制失败：{e}"))?;
                Ok::<(), String>(())
            })
            .await
            .map_err(|e| format!("复制失败：{e}"))??;
            Ok(json!({ "ok": true }))
        }
        "tray.hide" => {
            hide_tray_menu(&app);
            Ok(json!({ "ok": true }))
        }
        "tray.showMain" => {
            hide_tray_menu(&app);
            show_main_window(&app);
            Ok(json!({ "ok": true }))
        }
        "tray.quit" => {
            let _ = FrpcManager::stop(&state.frpc, &app);
            let _ = FrpsManager::stop(&state.frps, &app);
            state.allow_close.store(true, AtomicOrdering::SeqCst);
            app.exit(0);
            Ok(json!({ "ok": true }))
        }
        other => Err(format!("未知操作：{other}")),
    }
}

fn center_main_window_on_cursor(app: &AppHandle, window: &WebviewWindow) {
    let Ok(cursor) = app.cursor_position() else {
        return;
    };
    let Ok(Some(monitor)) = app.monitor_from_point(cursor.x, cursor.y) else {
        return;
    };

    let state = app.state::<AppState>();
    let cfg = state.config();
    let scale = monitor.scale_factor();
    let monitor_pos = monitor.position();
    let monitor_size = monitor.size();

    let mut width = (cfg.window.width as f64 * scale).round() as u32;
    let mut height = (cfg.window.height as f64 * scale).round() as u32;
    width = width.clamp(320, monitor_size.width.max(320));
    height = height.clamp(240, monitor_size.height.max(240));

    let x = monitor_pos.x as f64 + ((monitor_size.width as f64 - width as f64) / 2.0).max(0.0);
    let y = monitor_pos.y as f64 + ((monitor_size.height as f64 - height as f64) / 2.0).max(0.0);

    let _ = window.set_size(tauri::PhysicalSize::new(width, height));
    let _ = window.set_position(tauri::PhysicalPosition::new(x.round() as i32, y.round() as i32));
}

fn show_main_window(app: &AppHandle) {
    if let Some(window) = app.get_webview_window("main") {
        // 已运行实例再次唤起时保留窗口最后一次所在显示器和位置，不重新居中。
        let _ = window.show();
        let _ = window.unminimize();
        let _ = window.set_focus();
    }
}

fn hide_tray_menu(app: &AppHandle) {
    if let Some(window) = app.get_webview_window("tray-menu") {
        let _ = window.hide();
    }
}

fn show_tray_menu(app: &AppHandle, rect: tauri::Rect) {
    let Some(window) = app.get_webview_window("tray-menu") else {
        return;
    };
    if window.is_visible().unwrap_or(false) {
        let _ = window.hide();
        return;
    }

    let scale = window.scale_factor().unwrap_or(1.0);
    let (icon_x, icon_y) = match rect.position {
        tauri::Position::Physical(position) => (position.x, position.y),
        tauri::Position::Logical(position) => {
            ((position.x * scale) as i32, (position.y * scale) as i32)
        }
    };
    let (icon_w, icon_h) = match rect.size {
        tauri::Size::Physical(size) => (size.width as i32, size.height as i32),
        tauri::Size::Logical(size) => (
            (size.width * scale) as i32,
            (size.height * scale) as i32,
        ),
    };
    let size = window
        .outer_size()
        .unwrap_or(tauri::PhysicalSize::new(188, 112));
    let width = size.width as i32;
    let height = size.height as i32;

    let monitor = app
        .available_monitors()
        .ok()
        .and_then(|monitors| {
            monitors.into_iter().find(|monitor| {
                let position = monitor.position();
                let size = monitor.size();
                icon_x >= position.x
                    && icon_x <= position.x + size.width as i32
                    && icon_y >= position.y
                    && icon_y <= position.y + size.height as i32
            })
        })
        .or_else(|| app.primary_monitor().ok().flatten());

    let (monitor_x, monitor_y, monitor_w, monitor_h) = monitor
        .map(|monitor| {
            let position = monitor.position();
            let size = monitor.size();
            (
                position.x,
                position.y,
                size.width as i32,
                size.height as i32,
            )
        })
        .unwrap_or((0, 0, 1920, 1080));

    let x = (icon_x + icon_w / 2 - width / 2)
        .clamp(monitor_x, (monitor_x + monitor_w - width).max(monitor_x));
    let below = icon_y < monitor_y + monitor_h / 2;
    let y = (if below {
        icon_y + icon_h + 6
    } else {
        icon_y - height - 6
    })
    .clamp(monitor_y, (monitor_y + monitor_h - height).max(monitor_y));

    let _ = window.set_position(tauri::Position::Physical(tauri::PhysicalPosition::new(x, y)));
    let _ = window.show();
    let _ = window.set_focus();
}

fn apply_autostart(enabled: bool) -> Result<(), String> {
    use winreg::enums::{HKEY_CURRENT_USER, KEY_QUERY_VALUE, KEY_SET_VALUE};
    use winreg::RegKey;

    const RUN_KEY: &str = r"Software\Microsoft\Windows\CurrentVersion\Run";
    let exe = std::env::current_exe().map_err(|e| format!("无法获取程序路径：{e}"))?;
    let hkcu = RegKey::predef(HKEY_CURRENT_USER);
    let key = hkcu
        .open_subkey_with_flags(RUN_KEY, KEY_QUERY_VALUE | KEY_SET_VALUE)
        .map_err(|e| format!("打开开机启动注册表失败：{e}"))?;

    if enabled {
        let value = format!("\"{}\" --autostart", exe.display());
        key.set_value("FrpUI", &value)
            .map_err(|e| format!("设置开机启动失败：{e}"))
    } else {
        match key.delete_value("FrpUI") {
            Ok(()) => Ok(()),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
            Err(e) => Err(format!("取消开机启动失败：{e}")),
        }
    }
}

pub(crate) fn handle_vhost_unsupported(app: &AppHandle) {
    let state = app.state::<AppState>();
    let mut cfg = state.config();
    let mut disabled = Vec::new();
    for proxy in cfg.proxies.iter_mut() {
        if proxy.enabled && matches!(proxy.proxy_type.as_str(), "http" | "https") {
            proxy.enabled = false;
            disabled.push(json!({
                "id": proxy.id,
                "name": proxy.name,
                "type": proxy.proxy_type,
            }));
        }
    }
    if disabled.is_empty() {
        return;
    }
    if state.save_config(&cfg).is_err() {
        return;
    }
    if let Ok(mut manager) = state.frpc.lock() {
        if let Some(frpc_state) = manager.mark_dirty() {
            emit_event(app, "frpc.state", serde_json::to_value(frpc_state).unwrap_or(Value::Null));
        }
    }
    emit_event(
        app,
        "frpc.vhostUnsupported",
        json!({
            "proxies": disabled,
            "message": "frps 未开启 vhostHTTPPort，已自动停用 HTTP/HTTPS 代理",
        }),
    );
}

fn setup_tray(app: &tauri::App) -> tauri::Result<()> {
    let icon = tauri::image::Image::new_owned(
        include_bytes!("../icons/tray.rgba").to_vec(),
        64,
        64,
    );

    let builder = TrayIconBuilder::new()
        .icon(icon)
        .tooltip("FrpUI")
        .on_tray_icon_event(|tray, event| {
            if let TrayIconEvent::Click {
                button,
                button_state: MouseButtonState::Up,
                rect,
                ..
            } = event
            {
                match button {
                    MouseButton::Left => {
                        hide_tray_menu(tray.app_handle());
                        show_main_window(tray.app_handle());
                    }
                    MouseButton::Right => show_tray_menu(tray.app_handle(), rect),
                    _ => {}
                }
            }
        });

    let tray = builder.build(app)?;
    let state = app.state::<AppState>();
    if let Ok(mut slot) = state.tray.lock() {
        *slot = Some(tray);
    }
    Ok(())
}

pub fn run() {
    tauri::Builder::default()
        .plugin(tauri_plugin_single_instance::init(|app, _args, _cwd| {
            show_main_window(app);
        }))
        .manage(AppState::new())
        .invoke_handler(tauri::generate_handler![rpc])
        .setup(|app| {
            setup_tray(app)?;
            let state = app.state::<AppState>();
            let cfg = state.config();
            let _ = apply_autostart(cfg.settings.auto_start_app);
            let autostart = std::env::args().any(|arg| arg == "--autostart");
            if let Some(window) = app.get_webview_window("main") {
                if autostart {
                    let _ = window.hide();
                } else {
                    center_main_window_on_cursor(app.handle(), &window);
                    let _ = window.show();
                }
            }
            if !autostart {
                let handle = app.handle().clone();
                std::thread::spawn(move || {
                    std::thread::sleep(std::time::Duration::from_secs(4));
                    let state = handle.state::<AppState>();
                    if state.startup_shown.load(AtomicOrdering::SeqCst) {
                        return;
                    }
                    if let Some(window) = handle.get_webview_window("main") {
                        if !window.is_visible().unwrap_or(false) {
                            show_main_window(&handle);
                        }
                    }
                });
            }
            Ok(())
        })
        .on_window_event(|window, event| {
            if window.label() == "tray-menu" {
                if let WindowEvent::CloseRequested { api, .. } = event {
                    api.prevent_close();
                    let _ = window.hide();
                }
                return;
            }
            if let WindowEvent::CloseRequested { api, .. } = event {
                let state = window.app_handle().state::<AppState>();
                if state.allow_close.load(AtomicOrdering::SeqCst) {
                    let _ = FrpcManager::stop(&state.frpc, window.app_handle());
                    let _ = FrpsManager::stop(&state.frps, window.app_handle());
                    save_window_state(window, &state);
                    return;
                }
                api.prevent_close();
                save_window_state(window, &state);
                let _ = window.hide();
            }
        })
        .run(tauri::generate_context!())
        .expect("error while running FrpUI");
}

use crate::events::{emit_event, AppHandle};
use crate::frpc::{
    attach_child_job, close_job, compare_versions, is_parsable, now_millis,
    rotate_log_if_needed,
};
use crate::models::{AppConfig, ChannelStore, FrpcState, FrpsChannel, InstalledVersion, LogLine};
use crate::paths::{file_size, sanitize_version, AppPaths};
use regex::Regex;
use serde_json::{json, Value};
use std::cmp::Ordering;
use std::collections::VecDeque;
use std::fs;
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering as AtomicOrdering};
use std::sync::{Arc, Mutex, OnceLock};
use std::thread;
use std::time::{Duration, Instant};

const MAX_BUFFERED_LINES: usize = 3000;

pub struct FrpsManager {
    paths: AppPaths,
    child: Option<Child>,
    job: Option<isize>,
    state: FrpcState,
    logs: VecDeque<LogLine>,
    dirty: bool,
    last_exit_code: Option<i32>,
    pub dashboard_port: Option<u16>,
    pub dashboard_user: String,
    pub dashboard_pass: String,
    plugin_stop: Arc<AtomicBool>,
    plugin_port: Option<u16>,
    channels: Option<Arc<Mutex<ChannelStore>>>,
}

impl Drop for FrpsManager {
    fn drop(&mut self) {
        self.plugin_stop.store(true, AtomicOrdering::SeqCst);
        if let Some(job) = self.job.take() {
            close_job(job);
        }
    }
}

fn time_regex() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| {
        Regex::new(r"^(\d{4}[/-]\d{2}[/-]\d{2}[ T]\d{2}:\d{2}:\d{2}(?:\.\d+)?)\s*").unwrap()
    })
}

fn level_regex() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r"^\[([IWED])\]\s*").unwrap())
}

fn ansi_regex() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r"\x1B\[[0-9;]*[a-zA-Z]").unwrap())
}

fn parse_log_line(raw: &str) -> LogLine {
    let mut line = LogLine {
        time: chrono::Local::now().format("%H:%M:%S").to_string(),
        level: "I".into(),
        message: String::new(),
        raw: raw.to_string(),
    };
    let mut rest = raw;
    if let Some(caps) = time_regex().captures(rest) {
        if let Some(m) = caps.get(0) {
            rest = &rest[m.end()..];
        }
        if let Some(value) = caps.get(1) {
            let normalized = value.as_str().replace('/', "-");
            for format in ["%Y-%m-%d %H:%M:%S%.f", "%Y-%m-%d %H:%M:%S"] {
                if let Ok(dt) = chrono::NaiveDateTime::parse_from_str(&normalized, format) {
                    line.time = dt.format("%H:%M:%S").to_string();
                    break;
                }
            }
        }
    }
    if let Some(caps) = level_regex().captures(rest) {
        if let Some(level) = caps.get(1) {
            line.level = level.as_str().to_uppercase();
        }
        if let Some(m) = caps.get(0) {
            rest = &rest[m.end()..];
        }
    }
    line.message = rest.trim().to_string();
    if line.message.is_empty() {
        line.message = raw.to_string();
    }
    line
}

fn pick_port() -> Option<u16> {
    let listener = TcpListener::bind("127.0.0.1:0").ok()?;
    let port = listener.local_addr().ok()?.port();
    Some(port)
}

fn quote(value: &str) -> String {
    serde_json::to_string(value).unwrap_or_else(|_| "\"\"".into())
}

fn random_secret() -> String {
    format!("{}{}", now_millis(), std::process::id())
}

impl FrpsManager {
    pub fn new(paths: AppPaths) -> Self {
        let log_file = paths.frps_log_file();
        rotate_log_if_needed(&log_file);
        Self {
            paths,
            child: None,
            job: None,
            state: FrpcState::default(),
            logs: VecDeque::new(),
            dirty: false,
            last_exit_code: None,
            dashboard_port: None,
            dashboard_user: "frpui".into(),
            dashboard_pass: random_secret(),
            plugin_stop: Arc::new(AtomicBool::new(false)),
            plugin_port: None,
            channels: None,
        }
    }

    pub fn state(&self) -> FrpcState {
        self.state.clone()
    }

    pub fn is_running(&self) -> bool {
        self.state.running
    }

    pub fn mark_dirty(&mut self) -> Option<FrpcState> {
        if !self.state.running || self.dirty {
            return None;
        }
        self.dirty = true;
        self.state.dirty = true;
        Some(self.state.clone())
    }

    pub fn active_version(&self, configured: Option<&str>) -> Option<String> {
        if let Some(value) = configured {
            let clean = sanitize_version(value);
            if self.paths.frps_version_exe(&clean).exists() {
                return Some(clean);
            }
        }
        self.highest_installed()
    }

    fn highest_installed(&self) -> Option<String> {
        self.scan_installed()
            .into_iter()
            .next()
            .map(|v| v.version)
    }

    fn scan_installed(&self) -> Vec<InstalledVersion> {
        let mut list = Vec::new();
        if let Ok(entries) = fs::read_dir(self.paths.frps_versions_dir()) {
            for entry in entries.flatten() {
                let dir = entry.path();
                if !dir.is_dir() {
                    continue;
                }
                let exe = dir.join(if cfg!(windows) { "frps.exe" } else { "frps" });
                if !exe.exists() {
                    continue;
                }
                let version = dir
                    .file_name()
                    .map(|n| n.to_string_lossy().to_string())
                    .unwrap_or_default();
                list.push(InstalledVersion {
                    active: false,
                    version,
                    path: exe.to_string_lossy().to_string(),
                    size: file_size(&exe),
                });
            }
        }
        list.sort_by(|a, b| compare_versions(&b.version, &a.version));
        list
    }

    pub fn installed_versions(&self, configured: Option<&str>) -> Vec<InstalledVersion> {
        let active = self.active_version(configured);
        let mut list = self.scan_installed();
        for item in &mut list {
            item.active = active.as_deref() == Some(item.version.as_str());
        }
        list
    }

    pub fn set_active_version(&mut self, cfg: &mut AppConfig, version: &str) -> Result<(), String> {
        let clean = sanitize_version(version);
        if !self.paths.frps_version_exe(&clean).exists() {
            return Err(format!("版本 {clean} 尚未安装 frps"));
        }
        cfg.active_frps_version = Some(clean);
        Ok(())
    }

    pub fn remove_version(&mut self, cfg: &mut AppConfig, version: &str) -> Result<(), String> {
        let clean = sanitize_version(version);
        let active = self.active_version(cfg.active_frps_version.as_deref());
        if self.state.running && active.as_deref() == Some(clean.as_str()) {
            return Err("当前版本正在使用中，请先停止 frps".into());
        }
        let dir = self.paths.frps_version_dir(&clean);
        if dir.exists() {
            fs::remove_dir_all(&dir).map_err(|e| format!("删除版本失败：{e}"))?;
        }
        if cfg
            .active_frps_version
            .as_deref()
            .map(|v| sanitize_version(v) == clean)
            .unwrap_or(false)
        {
            cfg.active_frps_version = self
                .installed_versions(None)
                .into_iter()
                .next()
                .map(|v| v.version);
        }
        Ok(())
    }

    fn append_log(&mut self, raw: &str, forced_level: Option<&str>) -> Option<LogLine> {
        let clean = ansi_regex().replace_all(raw, "").trim_end().to_string();
        if clean.is_empty() {
            return None;
        }
        let mut line = parse_log_line(&clean);
        if let Some(level) = forced_level {
            line.level = level.to_string();
        }
        self.logs.push_back(line.clone());
        while self.logs.len() > MAX_BUFFERED_LINES {
            self.logs.pop_front();
        }
        let log_file = self.paths.frps_log_file();
        if let Some(parent) = log_file.parent() {
            let _ = fs::create_dir_all(parent);
        }
        rotate_log_if_needed(&log_file);
        if let Ok(mut file) = fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(&log_file)
        {
            let _ = writeln!(file, "{clean}");
        }
        Some(line)
    }

    pub fn recent_logs(&self, tail: usize) -> Vec<LogLine> {
        if !self.logs.is_empty() {
            let skip = self.logs.len().saturating_sub(tail);
            return self.logs.iter().skip(skip).cloned().collect();
        }
        let text = fs::read_to_string(self.paths.frps_log_file()).unwrap_or_default();
        let all: Vec<&str> = text.lines().filter(|l| !l.trim().is_empty()).collect();
        let skip = all.len().saturating_sub(tail);
        all.iter().skip(skip).map(|l| parse_log_line(l)).collect()
    }

    pub fn clear_logs(&mut self) {
        self.logs.clear();
        let _ = fs::write(self.paths.frps_log_file(), "");
    }

    pub fn start(
        manager: &Arc<Mutex<Self>>,
        cfg: &AppConfig,
        app: &AppHandle,
        channels: Arc<Mutex<ChannelStore>>,
    ) -> Result<FrpcState, String> {
        {
            let m = manager.lock().map_err(|_| "frps 状态锁失败")?;
            if m.state.running {
                return Ok(m.state.clone());
            }
        }
        if cfg.frps.bind_port == 0 {
            return Err("请先填写 frps 服务端口".into());
        }
        for (label, port) in [
            ("HTTP", cfg.frps.vhost_http_port),
            ("HTTPS", cfg.frps.vhost_https_port),
        ] {
            if let Some(port) = port {
                if port == cfg.frps.bind_port {
                    return Err(format!("{label} 端口不能与服务端口相同"));
                }
            }
        }
        if let (Some(http), Some(https)) = (cfg.frps.vhost_http_port, cfg.frps.vhost_https_port) {
            if http == https {
                return Err("HTTP 端口不能与 HTTPS 端口相同".into());
            }
        }

        let dashboard_port = pick_port().ok_or_else(|| "无法分配 Dashboard 端口".to_string())?;
        let (plugin_listener, plugin_port) = loop {
            let listener = TcpListener::bind(("127.0.0.1", 0))
                .map_err(|e| format!("无法启动通道控制插件：{e}"))?;
            listener
                .set_nonblocking(true)
                .map_err(|e| format!("无法启动通道控制插件：{e}"))?;
            let port = listener
                .local_addr()
                .map_err(|e| format!("无法启动通道控制插件：{e}"))?
                .port();
            if port != dashboard_port {
                break (listener, port);
            }
        };
        let plugin_path = format!("/frpui/{}", random_secret());
        let plugin_stop = Arc::new(AtomicBool::new(false));

        let mut m = manager.lock().map_err(|_| "frps 状态锁失败")?;
        let version = m
            .active_version(cfg.active_frps_version.as_deref())
            .ok_or_else(|| "尚未安装 frps，请先在「系统设置」中下载或导入 frps".to_string())?;
        let exe = m.paths.frps_version_exe(&version);
        if !exe.exists() {
            return Err("frps 可执行文件不存在，请重新安装".into());
        }
        m.dashboard_port = Some(dashboard_port);
        m.plugin_port = Some(plugin_port);
        m.plugin_stop = plugin_stop.clone();
        let config_path = write_runtime_config(
            &m.paths,
            cfg,
            &version,
            dashboard_port,
            &m.dashboard_user,
            &m.dashboard_pass,
            plugin_port,
            &plugin_path,
        )?;

        if let Some(line) = m.append_log(&format!("[GUI] 正在启动 frps {version} ..."), None) {
            emit_event(app, "frps.log", serde_json::to_value(line).unwrap_or(Value::Null));
        }

        let mut command = Command::new(&exe);
        command
            .arg("-c")
            .arg(&config_path)
            .current_dir(exe.parent().unwrap_or_else(|| std::path::Path::new(".")))
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            command.creation_flags(0x08000000);
        }
        crate::process::configure(&mut command);
        let mut child = command.spawn().map_err(|e| format!("frps 启动失败：{e}"))?;
        let stdout = child.stdout.take();
        let stderr = child.stderr.take();
        let pid = child.id();
        if let Some(job) = m.job.take() {
            close_job(job);
        }
        m.job = attach_child_job(&child);
        m.child = Some(child);
        m.state = FrpcState {
            running: true,
            pid: Some(pid),
            started_at: Some(chrono::Local::now().to_rfc3339()),
            version: Some(version),
            exe_path: Some(exe.to_string_lossy().to_string()),
            dirty: false,
            connections: Default::default(),
            remote_addrs: Default::default(),
        };
        m.dirty = false;
        let state = m.state.clone();
        drop(m);

        emit_event(app, "frps.state", serde_json::to_value(&state).unwrap_or(Value::Null));
        if let Some(stdout) = stdout {
            spawn_reader(stdout, manager.clone(), app.clone());
        }
        if let Some(stderr) = stderr {
            spawn_reader(stderr, manager.clone(), app.clone());
        }
        if let Ok(mut guard) = manager.lock() {
            guard.channels = Some(channels.clone());
        }
        spawn_monitor(manager.clone(), app.clone(), pid);
        spawn_plugin(plugin_listener, plugin_path, channels.clone(), app.clone(), plugin_stop.clone());
        let dashboard_addr = match cfg.frps.bind_addr.trim() {
            "" | "0.0.0.0" | "::" | "[::]" => "127.0.0.1".to_string(),
            addr => addr.to_string(),
        };
        spawn_dashboard(
            dashboard_port,
            dashboard_addr,
            manager.clone(),
            channels,
            app.clone(),
        );

        thread::sleep(Duration::from_millis(700));
        let current = manager.lock().map_err(|_| "frps 状态锁失败")?.state.clone();
        if !current.running {
            let code = manager
                .lock()
                .ok()
                .and_then(|m| m.last_exit_code)
                .unwrap_or(-1);
            return Err(format!("frps 启动后立即退出（退出码 {code}），请查看日志"));
        }
        Ok(current)
    }

    pub fn stop(manager: &Arc<Mutex<Self>>, app: &AppHandle) -> Result<FrpcState, String> {
        let mut m = manager.lock().map_err(|_| "frps 状态锁失败")?;
        m.plugin_stop.store(true, AtomicOrdering::SeqCst);
        if let Some(line) = m.append_log("[GUI] 正在停止 frps ...", None) {
            emit_event(app, "frps.log", serde_json::to_value(line).unwrap_or(Value::Null));
        }
        if let Some(mut child) = m.child.take() {
            crate::process::terminate(&mut child);
        }
        if let Some(job) = m.job.take() {
            close_job(job);
        }
        m.state = FrpcState::default();
        m.dirty = false;
        m.last_exit_code = None;
        m.dashboard_port = None;
        m.plugin_port = None;
        let state = m.state.clone();
        let channels = m.channels.clone();
        let paths = m.paths.clone();
        drop(m);
        if let Some(channels) = channels {
            if let Ok(mut store) = channels.lock() {
                let mut changed = false;
                for channel in &mut store.channels {
                    if channel.online {
                        channel.online = false;
                        channel.status = "offline".into();
                        channel.cur_conns = 0;
                        channel.speed_in = 0;
                        channel.speed_out = 0;
                        changed = true;
                    }
                }
                if changed {
                    save_channels(&paths, &store);
                    let _ = emit_event(
                        app,
                        "frps.channels",
                        serde_json::to_value(&store.channels).unwrap_or(Value::Null),
                    );
                }
            }
        }
        emit_event(app, "frps.state", serde_json::to_value(&state).unwrap_or(Value::Null));
        Ok(state)
    }

    pub fn restart(
        manager: &Arc<Mutex<Self>>,
        cfg: &AppConfig,
        app: &AppHandle,
        channels: Arc<Mutex<ChannelStore>>,
    ) -> Result<FrpcState, String> {
        Self::stop(manager, app)?;
        Self::start(manager, cfg, app, channels)
    }
}

fn spawn_reader<R: Read + Send + 'static>(
    reader: R,
    manager: Arc<Mutex<FrpsManager>>,
    app: AppHandle,
) {
    thread::spawn(move || {
        let reader = BufReader::new(reader);
        for line in reader.lines().map_while(Result::ok) {
            let line = {
                let mut guard = match manager.lock() {
                    Ok(g) => g,
                    Err(_) => break,
                };
                guard.append_log(&line, None)
            };
            if let Some(line) = line {
                emit_event(&app, "frps.log", serde_json::to_value(line).unwrap_or(Value::Null));
            }
        }
    });
}

fn spawn_monitor(manager: Arc<Mutex<FrpsManager>>, app: AppHandle, pid: u32) {
    thread::spawn(move || loop {
        thread::sleep(Duration::from_millis(300));
        let mut finished = None;
        {
            let mut guard = match manager.lock() {
                Ok(g) => g,
                Err(_) => break,
            };
            if guard.state.pid != Some(pid) || guard.child.is_none() {
                break;
            }
            if let Some(child) = guard.child.as_mut() {
                match child.try_wait() {
                    Ok(Some(status)) => {
                        let code = status.code().unwrap_or(-1);
                        guard.last_exit_code = Some(code);
                        guard.child = None;
                        guard.state = FrpcState::default();
                        guard.dirty = false;
                        let level = if code == 0 { "I" } else { "W" };
                        let line = guard.append_log(
                            &format!("[GUI] frps 已退出（退出码 {code}）"),
                            Some(level),
                        );
                        finished = Some((guard.state.clone(), line));
                    }
                    Ok(None) => {}
                    Err(_) => {}
                }
            }
        }
        if let Some((state, line)) = finished {
            if let Some(line) = line {
                emit_event(&app, "frps.log", serde_json::to_value(line).unwrap_or(Value::Null));
            }
            emit_event(&app, "frps.state", serde_json::to_value(state).unwrap_or(Value::Null));
            break;
        }
    });
}

pub fn load_channels(paths: &AppPaths) -> ChannelStore {
    fs::read_to_string(paths.frps_channels_file())
        .ok()
        .and_then(|text| serde_json::from_str(&text).ok())
        .unwrap_or_default()
}

pub fn save_channels(paths: &AppPaths, store: &ChannelStore) {
    if let Ok(text) = serde_json::to_string_pretty(store) {
        let path = paths.frps_channels_file();
        let tmp = path.with_extension("json.tmp");
        if fs::write(&tmp, text).is_ok() {
            let _ = fs::rename(tmp, path);
        }
    }
}

fn channel_name_from(value: &Value) -> String {
    value
        .get("proxy_name")
        .or_else(|| value.get("name"))
        .and_then(Value::as_str)
        .or_else(|| {
            value
                .get("proxy")
                .and_then(|p| p.get("proxy_name").or_else(|| p.get("name")))
                .and_then(Value::as_str)
        })
        .unwrap_or_default()
        .to_string()
}

fn channel_type_from(value: &Value) -> String {
    value
        .get("proxy_type")
        .or_else(|| value.get("type"))
        .and_then(Value::as_str)
        .or_else(|| {
            value
                .get("proxy")
                .and_then(|p| p.get("proxy_type").or_else(|| p.get("type")))
                .and_then(Value::as_str)
        })
        .unwrap_or("tcp")
        .to_string()
}

fn upsert_channel(store: &mut ChannelStore, name: &str, proxy_type: &str, content: &Value) {
    if name.trim().is_empty() {
        return;
    }
    let proxy = content.get("proxy").unwrap_or(content);
    let remote_port = proxy
        .get("remote_port")
        .or_else(|| proxy.get("remotePort"))
        .and_then(Value::as_u64)
        .map(|v| v as u16);
    let domains: Vec<String> = proxy
        .get("custom_domains")
        .or_else(|| proxy.get("customDomains"))
        .and_then(Value::as_array)
        .map(|a| {
            a.iter()
                .filter_map(Value::as_str)
                .map(|v| v.to_string())
                .collect()
        })
        .unwrap_or_default();
    let subdomain = proxy
        .get("subdomain")
        .and_then(Value::as_str)
        .map(|v| v.to_string());
    let metas = content
        .get("metas")
        .or_else(|| content.get("metadatas"))
        .or_else(|| proxy.get("metas"))
        .or_else(|| proxy.get("metadatas"));
    let local = metas
        .and_then(|m| m.get("frpuiLocal"))
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_string();

    let entry = if let Some(existing) = store.channels.iter_mut().find(|c| c.name == name) {
        existing
    } else {
        store.channels.push(FrpsChannel {
            name: name.to_string(),
            proxy_type: proxy_type.to_string(),
            ..Default::default()
        });
        store.channels.last_mut().unwrap()
    };
    entry.proxy_type = proxy_type.to_string();
    entry.online = true;
    entry.status = "online".into();
    entry.remote_port = remote_port;
    entry.custom_domains = domains;
    entry.subdomain = subdomain;
    if !local.is_empty() {
        entry.local_addr = local;
    }
    entry.last_start_time = chrono::Local::now().to_rfc3339();
}

fn remote_addr_for(channel: &FrpsChannel, subdomain_host: &str) -> String {
    if let Some(port) = channel.remote_port {
        return format!(":{port}");
    }
    if !channel.custom_domains.is_empty() {
        return channel.custom_domains.join(", ");
    }
    if let Some(subdomain) = channel.subdomain.as_deref().filter(|v| !v.is_empty()) {
        if !subdomain_host.is_empty() {
            return format!("{subdomain}.{subdomain_host}");
        }
        return subdomain.to_string();
    }
    String::new()
}

fn plugin_response(disabled: bool) -> Value {
    if disabled {
        json!({ "reject": true, "reject_reason": "该通道已被 FrpUI 停用" })
    } else {
        json!({ "reject": false, "unchange": true })
    }
}

fn handle_plugin(
    mut stream: TcpStream,
    _path: &str,
    channels: &Arc<Mutex<ChannelStore>>,
    app: &AppHandle,
) {
    let _ = stream.set_read_timeout(Some(Duration::from_secs(3)));
    let mut buffer = Vec::new();
    let mut chunk = [0u8; 4096];
    let mut header_end = None;
    loop {
        match stream.read(&mut chunk) {
            Ok(0) => break,
            Ok(n) => {
                buffer.extend_from_slice(&chunk[..n]);
                if let Some(pos) = buffer.windows(4).position(|w| w == b"\r\n\r\n") {
                    header_end = Some(pos + 4);
                    break;
                }
                if buffer.len() > 1024 * 1024 {
                    return;
                }
            }
            Err(_) => return,
        }
    }
    let Some(header_end) = header_end else { return };
    let head = String::from_utf8_lossy(&buffer[..header_end]).to_string();
    let request_line = head.lines().next().unwrap_or_default();
    let requested_path = request_line.split_whitespace().nth(1).unwrap_or_default();
    let content_length = head
        .lines()
        .find(|l| l.to_ascii_lowercase().starts_with("content-length:"))
        .and_then(|l| l.split(':').nth(1))
        .and_then(|v| v.trim().parse::<usize>().ok())
        .unwrap_or(0);
    while buffer.len() < header_end + content_length {
        match stream.read(&mut chunk) {
            Ok(0) => break,
            Ok(n) => buffer.extend_from_slice(&chunk[..n]),
            Err(_) => break,
        }
    }
    if requested_path.is_empty() {
        let _ = stream.write_all(b"HTTP/1.1 400 Bad Request\r\nContent-Length: 0\r\n\r\n");
        return;
    }
    let body = String::from_utf8_lossy(&buffer[header_end..]).to_string();
    let value: Value = serde_json::from_str(&body).unwrap_or(Value::Null);
    let content = value.get("content").cloned().unwrap_or(Value::Null);
    let name = channel_name_from(&content);
    let proxy_type = channel_type_from(&content);
    let disabled = {
        let mut guard = match channels.lock() {
            Ok(g) => g,
            Err(_) => return,
        };
        let op = value.get("op").and_then(Value::as_str).unwrap_or_default();
        if op == "NewProxy" {
            upsert_channel(&mut guard, &name, &proxy_type, &content);
            crate::frps::save_channels(&crate::paths::AppPaths::new(), &guard);
            let _ = emit_event(
                app,
                "frps.channels",
                serde_json::to_value(&guard.channels).unwrap_or(Value::Null),
            );
        } else if op == "CloseProxy" {
            // 代理被关闭（客户端删除代理、断开连接等）时立即标记离线，
            // 不再只依赖 dashboard 轮询兜底，避免通道一直显示“在线”无法删除。
            let mut changed = false;
            if let Some(channel) = guard.channels.iter_mut().find(|c| c.name == name) {
                if channel.online {
                    channel.online = false;
                    channel.status = "offline".into();
                    channel.cur_conns = 0;
                    channel.speed_in = 0;
                    channel.speed_out = 0;
                }
                channel.last_close_time = chrono::Local::now().to_rfc3339();
                changed = true;
            }
            if changed {
                crate::frps::save_channels(&crate::paths::AppPaths::new(), &guard);
                let _ = emit_event(
                    app,
                    "frps.channels",
                    serde_json::to_value(&guard.channels).unwrap_or(Value::Null),
                );
            }
        }
        guard
            .channels
            .iter()
            .find(|c| c.name == name)
            .map(|c| c.disabled)
            .unwrap_or(false)
    };
    let payload = plugin_response(disabled).to_string();
    let response = format!(
        "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
        payload.len(),
        payload
    );
    let _ = stream.write_all(response.as_bytes());
}

fn spawn_plugin(
    listener: TcpListener,
    path: String,
    channels: Arc<Mutex<ChannelStore>>,
    app: AppHandle,
    stop: Arc<AtomicBool>,
) {
    thread::spawn(move || {
        while !stop.load(AtomicOrdering::SeqCst) {
            match listener.accept() {
                Ok((stream, _)) => {
                    let channels = channels.clone();
                    let app = app.clone();
                    let path = path.clone();
                    thread::spawn(move || handle_plugin(stream, &path, &channels, &app));
                }
                Err(_) => thread::sleep(Duration::from_millis(50)),
            }
        }
    });
}

pub(crate) fn http_get_local(port: u16, path: &str, user: &str, pass: &str) -> Option<Value> {
    use base64::Engine;
    let mut stream = TcpStream::connect(("127.0.0.1", port)).ok()?;
    let _ = stream.set_read_timeout(Some(Duration::from_secs(2)));
    let auth = base64::engine::general_purpose::STANDARD.encode(format!("{user}:{pass}"));
    let request = format!(
        "GET {path} HTTP/1.1\r\nHost: 127.0.0.1\r\nAuthorization: Basic {auth}\r\nConnection: close\r\n\r\n"
    );
    stream.write_all(request.as_bytes()).ok()?;
    let mut data = Vec::new();
    let mut buf = [0u8; 4096];
    let mut header_end = None;
    while header_end.is_none() {
        let read = stream.read(&mut buf).ok()?;
        if read == 0 {
            break;
        }
        data.extend_from_slice(&buf[..read]);
        if let Some(pos) = data.windows(4).position(|window| window == b"\r\n\r\n") {
            header_end = Some(pos + 4);
        }
    }
    let body_start = header_end?;
    let headers = String::from_utf8_lossy(&data[..body_start]);
    let content_length = headers.lines().find_map(|line| {
        let (name, value) = line.split_once(':')?;
        if name.eq_ignore_ascii_case("content-length") {
            value.trim().parse::<usize>().ok()
        } else {
            None
        }
    });
    if let Some(length) = content_length {
        while data.len() < body_start + length {
            let read = stream.read(&mut buf).ok()?;
            if read == 0 {
                break;
            }
            data.extend_from_slice(&buf[..read]);
        }
        let body_end = (body_start + length).min(data.len());
        serde_json::from_slice(&data[body_start..body_end]).ok()
    } else {
        let mut rest = Vec::new();
        let _ = stream.read_to_end(&mut rest);
        data.extend_from_slice(&rest);
        serde_json::from_slice(&data[body_start..]).ok()
    }
}

fn merge_dashboard(
    store: &mut ChannelStore,
    items: &[Value],
    proxy_type: &str,
    server_addr: &str,
    subdomain_host: &str,
    elapsed: f64,
) {
    let mut seen = std::collections::HashSet::new();
    for item in items {
        let name = item.get("name").and_then(Value::as_str).unwrap_or_default();
        if name.is_empty() {
            continue;
        }
        seen.insert(name.to_string());
        let conf = item.get("conf").cloned().unwrap_or(Value::Null);
        let today_in = item
            .get("todayTrafficIn")
            .and_then(Value::as_i64)
            .unwrap_or(0);
        let today_out = item
            .get("todayTrafficOut")
            .and_then(Value::as_i64)
            .unwrap_or(0);
        let entry = if let Some(existing) = store.channels.iter_mut().find(|c| c.name == name) {
            existing
        } else {
            store.channels.push(FrpsChannel {
                name: name.to_string(),
                proxy_type: proxy_type.to_string(),
                ..Default::default()
            });
            store.channels.last_mut().unwrap()
        };
        let prev_in = entry.today_in;
        let prev_out = entry.today_out;
        entry.proxy_type = proxy_type.to_string();
        entry.online = true;
        entry.status = item
            .get("status")
            .and_then(Value::as_str)
            .unwrap_or("online")
            .to_string();
        entry.cur_conns = item.get("curConns").and_then(Value::as_i64).unwrap_or(0);
        entry.today_in = today_in;
        entry.today_out = today_out;
        if elapsed > 0.0 {
            entry.speed_in = (((today_in - prev_in).max(0)) as f64 / elapsed) as i64;
            entry.speed_out = (((today_out - prev_out).max(0)) as f64 / elapsed) as i64;
        }
        entry.client_id = item
            .get("clientID")
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_string();
        entry.client_addr = item
            .get("clientAddr")
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_string();
        entry.last_start_time = item
            .get("lastStartTime")
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_string();
        entry.last_close_time = item
            .get("lastCloseTime")
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_string();
        entry.remote_port = conf
            .get("remotePort")
            .and_then(Value::as_u64)
            .map(|v| v as u16);
        entry.custom_domains = conf
            .get("customDomains")
            .and_then(Value::as_array)
            .map(|a| {
                a.iter()
                    .filter_map(Value::as_str)
                    .map(|v| v.to_string())
                    .collect()
            })
            .unwrap_or_default();
        entry.subdomain = conf
            .get("subdomain")
            .and_then(Value::as_str)
            .map(|v| v.to_string());
        entry.remote_addr = remote_addr_for(entry, subdomain_host);
        if !server_addr.is_empty() && !entry.remote_addr.starts_with(&format!("{server_addr}:")) {
            if entry.remote_addr.starts_with(':') {
                entry.remote_addr = format!("{server_addr}{}", entry.remote_addr);
            }
        }
        if entry.local_addr.is_empty() || entry.local_addr == "-" {
            let local_ip = conf
                .get("localIP")
                .and_then(Value::as_str)
                .unwrap_or_default();
            let local_port = conf
                .get("localPort")
                .and_then(Value::as_u64)
                .or_else(|| conf.get("localPort").and_then(Value::as_i64).map(|v| v as u64));
            if !local_ip.is_empty() {
                match local_port {
                    Some(port) if port > 0 => {
                        entry.local_addr = format!("{local_ip}:{port}");
                    }
                    _ => entry.local_addr = local_ip.to_string(),
                }
            } else {
                entry.local_addr = "-".into();
            }
        }
    }
    for channel in store
        .channels
        .iter_mut()
        .filter(|item| item.proxy_type == proxy_type)
    {
        if !seen.contains(&channel.name) {
            channel.online = false;
            channel.status = "offline".into();
            channel.cur_conns = 0;
            channel.speed_in = 0;
            channel.speed_out = 0;
        }
    }
}

fn spawn_dashboard(
    port: u16,
    server_addr: String,
    manager: Arc<Mutex<FrpsManager>>,
    channels: Arc<Mutex<ChannelStore>>,
    app: AppHandle,
) {
    thread::spawn(move || {
        let (user, pass) = {
            let guard = match manager.lock() {
                Ok(g) => g,
                Err(_) => return,
            };
            (guard.dashboard_user.clone(), guard.dashboard_pass.clone())
        };
        let types = ["tcp", "udp", "http", "https", "stcp", "xtcp", "sudp"];
        let mut last = Instant::now();
        let mut subdomain_host = String::new();
        loop {
            thread::sleep(Duration::from_millis(1000));
            {
                let guard = match manager.lock() {
                    Ok(g) => g,
                    Err(_) => break,
                };
                if !guard.state.running || guard.dashboard_port != Some(port) {
                    break;
                }
            }
            if subdomain_host.is_empty() {
                if let Some(info) = http_get_local(port, "/api/serverinfo", &user, &pass) {
                    subdomain_host = info
                        .get("subdomainHost")
                        .and_then(Value::as_str)
                        .unwrap_or("")
                        .to_string();
                }
            }
            let elapsed = last.elapsed().as_secs_f64();
            last = Instant::now();
            let client_map: std::collections::HashMap<String, String> =
                http_get_local(port, "/api/clients", &user, &pass)
                    .and_then(|value| value.as_array().cloned())
                    .map(|items| {
                        items
                            .iter()
                            .filter_map(|item| {
                                let id = item.get("clientID").and_then(Value::as_str)?;
                                let ip = item.get("clientIP").and_then(Value::as_str)?;
                                if id.is_empty() || ip.is_empty() {
                                    return None;
                                }
                                Some((id.to_string(), ip.to_string()))
                            })
                            .collect()
                    })
                    .unwrap_or_default();
            let mut merged = false;
            if let Ok(mut store) = channels.lock() {
                for proxy_type in types {
                    let path = format!("/api/proxy/{proxy_type}");
                    if let Some(value) = http_get_local(port, &path, &user, &pass) {
                        if let Some(items) = value.get("proxies").and_then(Value::as_array) {
                            merge_dashboard(
                                &mut store,
                                items,
                                proxy_type,
                                &server_addr,
                                &subdomain_host,
                                elapsed,
                            );
                            merged = true;
                        }
                    }
                }
                if merged {
                    for channel in &mut store.channels {
                        if channel.client_addr.is_empty() {
                            if let Some(ip) = client_map.get(&channel.client_id) {
                                channel.client_addr = ip.clone();
                            }
                        }
                    }
                    crate::frps::save_channels(&crate::paths::AppPaths::new(), &store);
                    let _ = emit_event(
                        &app,
                        "frps.channels",
                        serde_json::to_value(&store.channels).unwrap_or(Value::Null),
                    );
                }
            }
        }
    });
}

pub fn write_runtime_config(
    paths: &AppPaths,
    cfg: &AppConfig,
    version: &str,
    dashboard_port: u16,
    dashboard_user: &str,
    dashboard_pass: &str,
    plugin_port: u16,
    plugin_path: &str,
) -> Result<std::path::PathBuf, String> {
    let use_toml = compare_versions(version, "0.52.0") != Ordering::Less || !is_parsable(version);
    let (path, alt, content) = if use_toml {
        (
            paths.frps_toml_file(),
            paths.frps_ini_file(),
            build_toml(
                cfg,
                dashboard_port,
                dashboard_user,
                dashboard_pass,
                plugin_port,
                plugin_path,
            ),
        )
    } else {
        (
            paths.frps_ini_file(),
            paths.frps_toml_file(),
            build_ini(
                cfg,
                dashboard_port,
                dashboard_user,
                dashboard_pass,
                plugin_port,
                plugin_path,
            ),
        )
    };
    if alt.exists() {
        let _ = fs::remove_file(alt);
    }
    fs::write(&path, content).map_err(|e| format!("写入 frps 配置失败：{e}"))?;
    Ok(path)
}

fn build_toml(
    cfg: &AppConfig,
    dashboard_port: u16,
    dashboard_user: &str,
    dashboard_pass: &str,
    plugin_port: u16,
    plugin_path: &str,
) -> String {
    let mut out = String::new();
    out.push_str("# Generated by FrpUI. Do not edit manually.\n");
    out.push_str(&format!("bindAddr = {}\n", quote(&cfg.frps.bind_addr)));
    out.push_str(&format!("bindPort = {}\n", cfg.frps.bind_port));
    if !cfg.frps.token.trim().is_empty() {
        out.push_str("auth.method = \"token\"\n");
        out.push_str(&format!("auth.token = {}\n", quote(&cfg.frps.token)));
    }
    if let Some(port) = cfg.frps.vhost_http_port {
        out.push_str(&format!("vhostHTTPPort = {port}\n"));
    }
    if let Some(port) = cfg.frps.vhost_https_port {
        out.push_str(&format!("vhostHTTPSPort = {port}\n"));
    }
    if !cfg.frps.subdomain_host.trim().is_empty() {
        out.push_str(&format!(
            "subDomainHost = {}\n",
            quote(&cfg.frps.subdomain_host)
        ));
    }
    if !cfg.frps.allow_ports.trim().is_empty() {
        let ports: Vec<String> = cfg
            .frps
            .allow_ports
            .split(',')
            .map(|v| quote(v.trim()))
            .collect();
        out.push_str(&format!("allowPorts = [{}]\n", ports.join(", ")));
    }
    if cfg.frps.max_ports_per_client > 0 {
        out.push_str(&format!(
            "maxPortsPerClient = {}\n",
            cfg.frps.max_ports_per_client
        ));
    }
    out.push_str(&format!("log.level = {}\n", quote(&cfg.frps.log_level)));
    out.push_str(&format!(
        "webServer.addr = \"127.0.0.1\"\nwebServer.port = {dashboard_port}\nwebServer.user = {}\nwebServer.password = {}\n",
        quote(dashboard_user),
        quote(dashboard_pass)
    ));
    out.push_str(&format!(
        "\n[[httpPlugins]]\nname = \"frpui-channel-control\"\naddr = \"127.0.0.1:{plugin_port}\"\npath = {}\nops = [\"NewProxy\", \"CloseProxy\", \"NewUserConn\"]\n",
        quote(plugin_path)
    ));
    out
}

fn build_ini(
    cfg: &AppConfig,
    dashboard_port: u16,
    dashboard_user: &str,
    dashboard_pass: &str,
    _plugin_port: u16,
    _plugin_path: &str,
) -> String {
    let mut out = String::new();
    out.push_str("[common]\n");
    out.push_str(&format!("bind_addr = {}\n", cfg.frps.bind_addr));
    out.push_str(&format!("bind_port = {}\n", cfg.frps.bind_port));
    if !cfg.frps.token.trim().is_empty() {
        out.push_str(&format!("token = {}\n", cfg.frps.token));
    }
    if let Some(port) = cfg.frps.vhost_http_port {
        out.push_str(&format!("vhost_http_port = {port}\n"));
    }
    if let Some(port) = cfg.frps.vhost_https_port {
        out.push_str(&format!("vhost_https_port = {port}\n"));
    }
    if !cfg.frps.subdomain_host.trim().is_empty() {
        out.push_str(&format!("subdomain_host = {}\n", cfg.frps.subdomain_host));
    }
    if !cfg.frps.allow_ports.trim().is_empty() {
        out.push_str(&format!("allow_ports = {}\n", cfg.frps.allow_ports));
    }
    out.push_str(&format!("log_level = {}\n", cfg.frps.log_level));
    out.push_str(&format!(
        "dashboard_addr = 127.0.0.1\ndashboard_port = {dashboard_port}\ndashboard_user = {dashboard_user}\ndashboard_pwd = {dashboard_pass}\n"
    ));
    out
}

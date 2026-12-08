use crate::events::{emit_event, AppHandle};
use crate::models::{AppConfig, FrpcState, InstalledVersion, LogLine, ProxyConfig, ServerConfig};
use crate::paths::{file_size, sanitize_version, AppPaths};
use regex::Regex;
use serde_json::Value;
use std::cmp::Ordering;
use std::collections::{HashMap, VecDeque};
use std::fs;
use std::io::{BufRead, BufReader};
use std::net::TcpListener;
use std::process::{Child, Command, Stdio};
#[cfg(windows)]
use std::os::windows::io::AsRawHandle;
#[cfg(windows)]
use windows::Win32::Foundation::{CloseHandle, HANDLE};
#[cfg(windows)]
use windows::Win32::System::JobObjects::{
    AssignProcessToJobObject, CreateJobObjectW, JobObjectExtendedLimitInformation,
    SetInformationJobObject, JOBOBJECT_EXTENDED_LIMIT_INFORMATION,
    JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE,
};
use std::sync::{Arc, Mutex, OnceLock};
use std::sync::mpsc;
use std::thread;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

const MAX_BUFFERED_LINES: usize = 3000;
pub(crate) const LOG_MAX_BYTES: u64 = 1024 * 1024;
pub(crate) const LOG_MAX_FILES: usize = 5;

pub(crate) fn rotate_log_if_needed(log_file: &std::path::Path) {
    let _ = fs::remove_file(log_file.with_extension("log.old"));
    let Ok(meta) = fs::metadata(log_file) else {
        return;
    };
    if meta.len() < LOG_MAX_BYTES {
        return;
    }
    let stem = log_file
        .file_stem()
        .and_then(|value| value.to_str())
        .unwrap_or("frp");
    let ext = log_file
        .extension()
        .and_then(|value| value.to_str())
        .unwrap_or("log");
    let history = |index: usize| log_file.with_file_name(format!("{stem}.{index}.{ext}"));
    let _ = fs::remove_file(history(LOG_MAX_FILES - 1));
    for index in (1..LOG_MAX_FILES - 1).rev() {
        let _ = fs::rename(history(index), history(index + 1));
    }
    let _ = fs::rename(log_file, history(1));
}

fn number_regex() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r"(\d+(?:\.\d+){1,3})").unwrap())
}

fn ansi_regex() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r"\x1B\[[0-9;]*[a-zA-Z]").unwrap())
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

pub fn normalize_version(version: &str) -> String {
    if version.trim().is_empty() {
        return String::new();
    }
    if let Some(caps) = number_regex().captures(version) {
        return caps.get(1).map(|m| m.as_str().to_string()).unwrap_or_default();
    }
    version.trim().trim_start_matches(['v', 'V']).to_string()
}

fn parse_parts(value: &str) -> Option<Vec<u32>> {
    let normalized = normalize_version(value);
    if normalized.is_empty() {
        return None;
    }
    let mut parts = Vec::new();
    for part in normalized.split('.') {
        parts.push(part.parse::<u32>().ok()?);
    }
    if parts.is_empty() {
        None
    } else {
        Some(parts)
    }
}

pub fn compare_versions(left: &str, right: &str) -> Ordering {
    match (parse_parts(left), parse_parts(right)) {
        (None, None) => normalize_version(left).cmp(&normalize_version(right)),
        (None, Some(_)) => Ordering::Less,
        (Some(_), None) => Ordering::Greater,
        (Some(a), Some(b)) => {
            let len = a.len().max(b.len());
            for i in 0..len {
                let av = *a.get(i).unwrap_or(&0);
                let bv = *b.get(i).unwrap_or(&0);
                match av.cmp(&bv) {
                    Ordering::Equal => continue,
                    other => return other,
                }
            }
            Ordering::Equal
        }
    }
}

pub fn is_parsable(value: &str) -> bool {
    parse_parts(value).is_some()
}

fn no_window(command: &mut Command) -> &mut Command {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        command.creation_flags(0x08000000);
    }
    command
}

struct FrpcInstance {
    pid: u32,
    child: Child,
    job: Option<isize>,
    started_at: String,
    server_key: String,
    proxy_names: Vec<String>,
}

pub struct FrpcManager {
    paths: AppPaths,
    instances: Vec<FrpcInstance>,
    state: FrpcState,
    logs: VecDeque<LogLine>,
    dirty: bool,
    last_exit_code: Option<i32>,
}

#[cfg(windows)]
pub(crate) fn attach_child_job(child: &Child) -> Option<isize> {
    use std::ffi::c_void;
    use windows::core::PCWSTR;

    unsafe {
        let job = CreateJobObjectW(None, PCWSTR::null()).ok()?;
        let mut info = JOBOBJECT_EXTENDED_LIMIT_INFORMATION::default();
        info.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
        let ok = SetInformationJobObject(
            job,
            JobObjectExtendedLimitInformation,
            &info as *const _ as *const c_void,
            std::mem::size_of::<JOBOBJECT_EXTENDED_LIMIT_INFORMATION>() as u32,
        )
        .is_ok();
        if !ok {
            let _ = CloseHandle(job);
            return None;
        }
        let process = HANDLE(child.as_raw_handle());
        if AssignProcessToJobObject(job, process).is_err() {
            let _ = CloseHandle(job);
            return None;
        }
        Some(job.0 as isize)
    }
}

#[cfg(not(windows))]
pub(crate) fn attach_child_job(_child: &Child) -> Option<isize> {
    None
}

#[cfg(windows)]
pub(crate) fn close_job(job: isize) {
    use std::ffi::c_void;
    unsafe {
        let _ = CloseHandle(HANDLE(job as *mut c_void));
    }
}

#[cfg(not(windows))]
pub(crate) fn close_job(_job: isize) {}

impl Drop for FrpcManager {
    fn drop(&mut self) {
        for instance in &mut self.instances {
            if let Some(job) = instance.job.take() {
                close_job(job);
            }
        }
    }
}

impl FrpcManager {
    pub fn new(paths: AppPaths) -> Self {
        let log_file = paths.log_file();
        rotate_log_if_needed(&log_file);
        Self {
            paths,
            instances: Vec::new(),
            state: FrpcState::default(),
            logs: VecDeque::new(),
            dirty: false,
            last_exit_code: None,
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
            if self.paths.version_exe(&clean).exists() {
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
        if let Ok(entries) = fs::read_dir(self.paths.versions_dir()) {
            for entry in entries.flatten() {
                let dir = entry.path();
                if !dir.is_dir() {
                    continue;
                }
                let exe = dir.join(if cfg!(windows) { "frpc.exe" } else { "frpc" });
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
        if !self.paths.version_exe(&clean).exists() {
            return Err(format!("版本 {clean} 尚未安装"));
        }
        cfg.active_version = Some(clean);
        Ok(())
    }

    pub fn remove_version(
        &mut self,
        cfg: &mut AppConfig,
        version: &str,
    ) -> Result<Option<FrpcState>, String> {
        let clean = sanitize_version(version);
        let active = self.active_version(cfg.active_version.as_deref());
        if self.state.running && active.as_deref() == Some(clean.as_str()) {
            return Err("当前版本正在使用中，请先停止 frpc".into());
        }
        let dir = self.paths.version_dir(&clean);
        if dir.exists() {
            fs::remove_dir_all(&dir).map_err(|e| format!("删除版本失败：{e}"))?;
        }
        if cfg
            .active_version
            .as_deref()
            .map(|v| sanitize_version(v) == clean)
            .unwrap_or(false)
        {
            cfg.active_version = self
                .installed_versions(None)
                .into_iter()
                .next()
                .map(|v| v.version);
        }
        self.state.dirty = self.dirty;
        Ok(Some(self.state.clone()))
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
        let log_file = self.paths.log_file();
        if let Some(parent) = log_file.parent() {
            let _ = fs::create_dir_all(parent);
        }
        rotate_log_if_needed(&log_file);
        if let Ok(mut file) = fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(&log_file)
        {
            use std::io::Write;
            let _ = writeln!(file, "{clean}");
        }
        Some(line)
    }

    pub fn recent_logs(&self, tail: usize) -> Vec<LogLine> {
        if !self.logs.is_empty() {
            let skip = self.logs.len().saturating_sub(tail);
            return self.logs.iter().skip(skip).cloned().collect();
        }
        let text = fs::read_to_string(self.paths.log_file()).unwrap_or_default();
        let all: Vec<&str> = text.lines().filter(|l| !l.trim().is_empty()).collect();
        let skip = all.len().saturating_sub(tail);
        all.iter().skip(skip).map(|l| parse_log_line(l)).collect()
    }

    pub fn clear_logs(&mut self) {
        self.logs.clear();
        let _ = fs::write(self.paths.log_file(), "");
    }

    pub fn start(
        manager: &Arc<Mutex<Self>>,
        cfg: &AppConfig,
        app: &AppHandle,
    ) -> Result<FrpcState, String> {
        {
            let m = manager.lock().map_err(|_| "frpc 状态锁失败")?;
            if m.state.running {
                return Ok(m.state.clone());
            }
        }

        for proxy in cfg.proxies.iter().filter(|p| p.enabled) {
            let name = if proxy.name.trim().is_empty() {
                format!("代理 {}", proxy.id)
            } else {
                proxy.name.clone()
            };
            if proxy.server_addr.trim().is_empty() {
                return Err(format!("代理「{name}」未配置 frps 服务地址"));
            }
            if proxy.server_port == 0 {
                return Err(format!("代理「{name}」的 frps 服务端口无效"));
            }
            if proxy.local_port == 0 {
                return Err(format!("代理「{name}」的本地端口无效"));
            }
            if matches!(proxy.proxy_type.as_str(), "tcp" | "udp")
                && proxy.remote_port.unwrap_or(0) == 0
            {
                return Err(format!("代理「{name}」需要填写远程端口"));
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
                return Err(format!("代理「{name}」需要填写自定义域名或子域名"));
            }
        }

        let groups = group_proxies(cfg);
        if groups.is_empty() {
            return Err("请至少启用一个代理".into());
        }
        let (version, exe, started_at, paths) = {
            let mut m = manager.lock().map_err(|_| "frpc 状态锁失败")?;
            let version = m
                .active_version(cfg.active_version.as_deref())
                .ok_or_else(|| "尚未安装 frpc，请先在「系统设置」中下载或导入 frpc".to_string())?;
            let exe = m.paths.version_exe(&version);
            if !exe.exists() {
                return Err("frpc 可执行文件不存在，请重新安装".into());
            }
            if let Some(line) = m.append_log(
                &format!("[GUI] 正在启动 frpc {version}（{} 个服务端）...", groups.len()),
                None,
            ) {
                emit_event(app, "frpc.log", serde_json::to_value(line).unwrap_or(Value::Null));
            }
            (version, exe, chrono::Local::now().to_rfc3339(), m.paths.clone())
        };

        let mut spawned = Vec::new();
        let mut readers = Vec::new();
        let mut statuses = Vec::new();
        for (index, (server, proxies)) in groups.iter().enumerate() {
            let mut group_cfg = cfg.clone();
            group_cfg.server = server.clone();
            group_cfg.proxies = proxies.clone();
            let admin_user = "frpui".to_string();
            let admin_pass = crate::models::random_id();
            let admin_port = pick_admin_port();
            let config_path = match write_runtime_config_named(
                &paths,
                &group_cfg,
                &version,
                &format!("frpc-{}", index + 1),
                admin_port.map(|port| (port, admin_user.as_str(), admin_pass.as_str())),
            ) {
                Ok(path) => path,
                Err(error) => {
                    cleanup_instances(&mut spawned);
                    return Err(error);
                }
            };

            let mut command = Command::new(&exe);
            command
                .arg("-c")
                .arg(&config_path)
                .current_dir(exe.parent().unwrap_or_else(|| std::path::Path::new(".")))
                .stdin(Stdio::null())
                .stdout(Stdio::piped())
                .stderr(Stdio::piped());
            no_window(&mut command);

            crate::process::configure(&mut command);

            let mut child = match command.spawn() {
                Ok(child) => child,
                Err(error) => {
                    cleanup_instances(&mut spawned);
                    return Err(format!(
                        "frpc 连接 {}:{} 启动失败：{error}",
                        server.addr, server.port
                    ));
                }
            };
            let stdout = child.stdout.take();
            let stderr = child.stderr.take();
            let pid = child.id();
            let job = attach_child_job(&child);
            let server_key = format!("{}:{}", server.addr, server.port);
            let proxy_names = proxies.iter().map(|p| p.name.clone()).collect::<Vec<_>>();
            spawned.push(FrpcInstance {
                pid,
                child,
                job,
                started_at: started_at.clone(),
                server_key: server_key.clone(),
                proxy_names: proxy_names.clone(),
            });
            readers.push((stdout, stderr, pid, server_key));
            if let Some(port) = admin_port {
                statuses.push((pid, port, admin_user, admin_pass, proxy_names));
            }
        }

        let pid = spawned[0].pid;
        let connections = groups
            .iter()
            .map(|(server, _)| (format!("{}:{}", server.addr, server.port), false))
            .collect::<HashMap<_, _>>();
        let state = FrpcState {
            running: true,
            pid: Some(pid),
            started_at: Some(started_at),
            version: Some(version),
            exe_path: Some(exe.to_string_lossy().to_string()),
            dirty: false,
            connections,
            remote_addrs: HashMap::new(),
        };
        {
            let mut m = manager.lock().map_err(|_| "frpc 状态锁失败")?;
            m.instances = spawned;
            m.state = state.clone();
            m.dirty = false;
        }

        emit_event(app, "frpc.state", serde_json::to_value(&state).unwrap_or(Value::Null));
        for (stdout, stderr, pid, server_key) in readers {
            if let Some(stdout) = stdout {
                spawn_reader(stdout, manager.clone(), app.clone(), server_key.clone());
            }
            if let Some(stderr) = stderr {
                spawn_reader(stderr, manager.clone(), app.clone(), server_key.clone());
            }
            spawn_monitor(manager.clone(), app.clone(), pid);
        }
        for (pid, port, user, pass, names) in statuses {
            spawn_status(manager.clone(), app.clone(), pid, port, user, pass, names);
        }

        thread::sleep(Duration::from_millis(700));
        let current = manager
            .lock()
            .map_err(|_| "frpc 状态锁失败")?
            .state
            .clone();
        if !current.running {
            let code = manager
                .lock()
                .ok()
                .and_then(|m| m.last_exit_code)
                .unwrap_or(-1);
            return Err(format!(
                "frpc 启动后立即退出（退出码 {code}），请查看日志"
            ));
        }
        Ok(current)
    }

    pub fn stop(
        manager: &Arc<Mutex<Self>>,
        app: &AppHandle,
    ) -> Result<FrpcState, String> {
        let mut m = manager.lock().map_err(|_| "frpc 状态锁失败")?;
        if let Some(line) = m.append_log("[GUI] 正在停止 frpc ...", None) {
            emit_event(app, "frpc.log", serde_json::to_value(line).unwrap_or(Value::Null));
        }
        for mut instance in m.instances.drain(..) {
            crate::process::terminate(&mut instance.child);
            if let Some(job) = instance.job.take() {
                close_job(job);
            }
        }
        m.state = FrpcState::default();
        m.dirty = false;
        m.last_exit_code = None;
        let state = m.state.clone();
        drop(m);
        emit_event(app, "frpc.state", serde_json::to_value(&state).unwrap_or(Value::Null));
        Ok(state)
    }

    pub fn restart(
        manager: &Arc<Mutex<Self>>,
        cfg: &AppConfig,
        app: &AppHandle,
    ) -> Result<FrpcState, String> {
        Self::stop(manager, app)?;
        Self::start(manager, cfg, app)
    }
}

fn group_proxies(cfg: &AppConfig) -> Vec<(ServerConfig, Vec<ProxyConfig>)> {
    let mut groups: Vec<(ServerConfig, Vec<ProxyConfig>)> = Vec::new();
    for proxy in cfg.proxies.iter().filter(|p| p.enabled) {
        let server = ServerConfig {
            addr: proxy.server_addr.trim().to_string(),
            port: proxy.server_port,
            token: proxy.token.trim().to_string(),
        };
        if let Some(group) = groups.iter_mut().find(|(key, _)| key == &server) {
            group.1.push(proxy.clone());
        } else {
            groups.push((server, vec![proxy.clone()]));
        }
    }
    groups
}

fn cleanup_instances(instances: &mut Vec<FrpcInstance>) {
    for mut instance in instances.drain(..) {
        crate::process::terminate(&mut instance.child);
        if let Some(job) = instance.job.take() {
            close_job(job);
        }
    }
}

fn is_vhost_unsupported(message: &str) -> bool {
    let lower = message.to_ascii_lowercase();
    lower.contains("vhost http port is not set") || lower.contains("vhost https port is not set")
}

fn spawn_reader<R: std::io::Read + Send + 'static>(
    reader: R,
    manager: Arc<Mutex<FrpcManager>>,
    app: AppHandle,
    key: String,
) {
    thread::spawn(move || {
        let reader = BufReader::new(reader);
        for line in reader.lines().map_while(Result::ok) {
            let mut state_update = None;
            let line = {
                let mut guard = match manager.lock() {
                    Ok(g) => g,
                    Err(_) => break,
                };
                let line = guard.append_log(&line, None);
                if let Some(line) = &line {
                    let lower = line.message.to_ascii_lowercase();
                    let next = if lower.contains("login to server success") {
                        Some(true)
                    } else if lower.contains("connect to server error")
                        || lower.contains("login to server failed")
                    {
                        Some(false)
                    } else {
                        None
                    };
                    if let Some(next) = next {
                        if guard.state.connections.get(&key).copied() != Some(next) {
                            guard.state.connections.insert(key.clone(), next);
                            state_update = Some(guard.state.clone());
                        }
                    }
                }
                line
            };
            if let Some(state) = state_update {
                emit_event(&app, "frpc.state", serde_json::to_value(state).unwrap_or(Value::Null));
            }
            if let Some(line) = line {
                let vhost_unsupported = is_vhost_unsupported(&line.message);
                emit_event(&app, "frpc.log", serde_json::to_value(line).unwrap_or(Value::Null));
                if vhost_unsupported {
                    crate::handle_vhost_unsupported(&app);
                }
            }
        }
    });
}

fn pick_admin_port() -> Option<u16> {
    TcpListener::bind(("127.0.0.1", 0))
        .ok()?
        .local_addr()
        .ok()
        .map(|addr| addr.port())
}

fn spawn_status(
    manager: Arc<Mutex<FrpcManager>>,
    app: AppHandle,
    pid: u32,
    port: u16,
    user: String,
    pass: String,
    proxy_names: Vec<String>,
) {
    thread::spawn(move || loop {
        thread::sleep(Duration::from_millis(1000));
        let alive = manager
            .lock()
            .map(|guard| guard.instances.iter().any(|item| item.pid == pid))
            .unwrap_or(false);
        if !alive {
            break;
        }
        let Some(value) = crate::frps::http_get_local(port, "/api/status", &user, &pass) else {
            continue;
        };
        let mut remote = HashMap::new();
        for kind in ["tcp", "udp", "http", "https", "stcp", "xtcp", "sudp"] {
            if let Some(items) = value.get(kind).and_then(Value::as_array) {
                for item in items {
                    let name = item.get("name").and_then(Value::as_str).unwrap_or("");
                    let addr = item
                        .get("remote_addr")
                        .and_then(Value::as_str)
                        .unwrap_or("");
                    if !name.is_empty() && !addr.is_empty() {
                        remote.insert(name.to_string(), addr.to_string());
                    }
                }
            }
        }
        let mut update = None;
        {
            let mut guard = match manager.lock() {
                Ok(guard) => guard,
                Err(_) => break,
            };
            if !guard.instances.iter().any(|item| item.pid == pid) {
                break;
            }
            let mut changed = false;
            for name in &proxy_names {
                if guard.state.remote_addrs.remove(name).is_some() {
                    changed = true;
                }
            }
            for (name, addr) in remote {
                if guard.state.remote_addrs.get(&name) != Some(&addr) {
                    guard.state.remote_addrs.insert(name, addr);
                    changed = true;
                }
            }
            if changed {
                update = Some(guard.state.clone());
            }
        }
        if let Some(state) = update {
            emit_event(&app, "frpc.state", serde_json::to_value(state).unwrap_or(Value::Null));
        }
    });
}

fn spawn_monitor(manager: Arc<Mutex<FrpcManager>>, app: AppHandle, pid: u32) {
    thread::spawn(move || loop {
        thread::sleep(Duration::from_millis(300));
        let mut finished = None;
        {
            let mut guard = match manager.lock() {
                Ok(g) => g,
                Err(_) => break,
            };
            let Some(index) = guard.instances.iter().position(|item| item.pid == pid) else {
                break;
            };
            let mut exit_code = None;
            if let Some(child) = guard.instances[index].child.try_wait().ok().flatten() {
                exit_code = Some(child.code().unwrap_or(-1));
            }
            if let Some(code) = exit_code {
                let mut instance = guard.instances.remove(index);
                if let Some(job) = instance.job.take() {
                    close_job(job);
                }
                guard.last_exit_code = Some(code);
                guard.state.connections.remove(&instance.server_key);
                for name in &instance.proxy_names {
                    guard.state.remote_addrs.remove(name);
                }
                if guard.instances.is_empty() {
                    guard.state = FrpcState::default();
                    guard.dirty = false;
                } else {
                    guard.state.pid = Some(guard.instances[0].pid);
                    guard.state.started_at = Some(guard.instances[0].started_at.clone());
                    guard.state.running = true;
                }
                let level = if code == 0 { "I" } else { "W" };
                let line = guard.append_log(
                    &format!("[GUI] frpc 连接进程已退出（PID {pid}，退出码 {code}）"),
                    Some(level),
                );
                finished = Some((guard.state.clone(), line));
            }
        }
        if let Some((state, line)) = finished {
            if let Some(line) = line {
                emit_event(&app, "frpc.log", serde_json::to_value(line).unwrap_or(Value::Null));
            }
            emit_event(&app, "frpc.state", serde_json::to_value(state).unwrap_or(Value::Null));
            break;
        }
    });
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

fn write_runtime_config_named(
    paths: &AppPaths,
    cfg: &AppConfig,
    version: &str,
    name: &str,
    admin: Option<(u16, &str, &str)>,
) -> Result<std::path::PathBuf, String> {
    let use_toml = compare_versions(version, "0.52.0") != Ordering::Less || !is_parsable(version);
    let toml_path = paths.toml_file().with_file_name(format!("{name}.toml"));
    let ini_path = paths.ini_file().with_file_name(format!("{name}.ini"));
    let (path, alt, content) = if use_toml {
        (toml_path, ini_path, build_toml(cfg, admin))
    } else {
        (ini_path, toml_path, build_ini(cfg, admin))
    };
    if alt.exists() {
        let _ = fs::remove_file(alt);
    }
    fs::write(&path, content).map_err(|e| format!("写入 frpc 配置失败：{e}"))?;
    Ok(path)
}

fn quote(value: &str) -> String {
    serde_json::to_string(value).unwrap_or_else(|_| "\"\"".into())
}

pub fn build_toml(cfg: &AppConfig, admin: Option<(u16, &str, &str)>) -> String {
    let mut out = String::new();
    out.push_str("# Generated by FrpUI. Do not edit manually.\n");
    out.push_str(&format!("serverAddr = {}\n", quote(&cfg.server.addr)));
    out.push_str(&format!("serverPort = {}\n", cfg.server.port));
    if !cfg.server.token.trim().is_empty() {
        out.push_str("auth.method = \"token\"\n");
        out.push_str(&format!("auth.token = {}\n", quote(&cfg.server.token)));
    }
    out.push_str("loginFailExit = false\n");
    out.push_str("log.level = \"info\"\n");
    if let Some((port, user, pass)) = admin {
        out.push_str("webServer.addr = \"127.0.0.1\"\n");
        out.push_str(&format!("webServer.port = {port}\n"));
        out.push_str(&format!("webServer.user = {}\n", quote(user)));
        out.push_str(&format!("webServer.password = {}\n", quote(pass)));
    }
    out.push('\n');

    for p in cfg.proxies.iter().filter(|p| p.enabled) {
        out.push_str("[[proxies]]\n");
        out.push_str(&format!("name = {}\n", quote(&p.name)));
        out.push_str(&format!("type = {}\n", quote(&p.proxy_type)));
        out.push_str(&format!("localIP = {}\n", quote(&p.local_ip)));
        out.push_str(&format!("localPort = {}\n", p.local_port));
        out.push_str(&format!(
            "metadatas = {{ frpuiLocal = {} }}\n",
            quote(&format!("{}:{}", p.local_ip, p.local_port))
        ));
        if matches!(p.proxy_type.as_str(), "tcp" | "udp") {
            if let Some(port) = p.remote_port.filter(|v| *v > 0) {
                out.push_str(&format!("remotePort = {port}\n"));
            }
        } else if matches!(p.proxy_type.as_str(), "http" | "https") {
            if !p.custom_domains.is_empty() {
                let domains: Vec<String> = p.custom_domains.iter().map(|d| quote(d)).collect();
                out.push_str(&format!("customDomains = [{}]\n", domains.join(", ")));
            }
            if let Some(subdomain) = p.subdomain.as_deref().filter(|v| !v.is_empty()) {
                out.push_str(&format!("subdomain = {}\n", quote(subdomain)));
            }
        } else if let Some(secret) = p.secret_key.as_deref().filter(|v| !v.is_empty()) {
            out.push_str(&format!("secretKey = {}\n", quote(secret)));
        }
        out.push('\n');
    }
    out
}

pub fn build_ini(cfg: &AppConfig, admin: Option<(u16, &str, &str)>) -> String {
    let mut out = String::new();
    out.push_str("[common]\n");
    out.push_str(&format!("server_addr = {}\n", cfg.server.addr));
    out.push_str(&format!("server_port = {}\n", cfg.server.port));
    if !cfg.server.token.trim().is_empty() {
        out.push_str(&format!("token = {}\n", cfg.server.token));
    }
    out.push_str("login_fail_exit = false\n");
    out.push_str("log_level = info\n");
    if let Some((port, user, pass)) = admin {
        out.push_str("\n[webServer]\n");
        out.push_str("addr = 127.0.0.1\n");
        out.push_str(&format!("port = {port}\n"));
        out.push_str(&format!("user = {user}\n"));
        out.push_str(&format!("password = {pass}\n"));
    }
    out.push('\n');

    for p in cfg.proxies.iter().filter(|p| p.enabled) {
        out.push_str(&format!("[{}]\n", p.name));
        out.push_str(&format!("type = {}\n", p.proxy_type));
        out.push_str(&format!("local_ip = {}\n", p.local_ip));
        out.push_str(&format!("local_port = {}\n", p.local_port));
        out.push_str(&format!(
            "metadatas.frpuiLocal = {}:{}\n",
            p.local_ip, p.local_port
        ));
        if matches!(p.proxy_type.as_str(), "tcp" | "udp") {
            if let Some(port) = p.remote_port.filter(|v| *v > 0) {
                out.push_str(&format!("remote_port = {port}\n"));
            }
        } else if matches!(p.proxy_type.as_str(), "http" | "https") {
            if !p.custom_domains.is_empty() {
                out.push_str(&format!("custom_domains = {}\n", p.custom_domains.join(",")));
            }
            if let Some(subdomain) = p.subdomain.as_deref().filter(|v| !v.is_empty()) {
                out.push_str(&format!("subdomain = {subdomain}\n"));
            }
        } else if let Some(secret) = p.secret_key.as_deref().filter(|v| !v.is_empty()) {
            out.push_str(&format!("sk = {secret}\n"));
        }
        out.push('\n');
    }
    out
}

pub fn probe_version(exe: &std::path::Path) -> Option<String> {
    let mut command = Command::new(exe);
    command
        .arg("-v")
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    no_window(&mut command);
    let output = command.output().ok()?;
    let text = format!(
        "{} {}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    let version = normalize_version(text.trim());
    if version.is_empty() || version.len() > 30 {
        None
    } else {
        Some(version)
    }
}

pub fn guess_version_from_filename(file_name: &str) -> Option<String> {
    let re = Regex::new(r"(\d+\.\d+\.\d+)").ok()?;
    re.captures(file_name)
        .and_then(|c| c.get(1))
        .map(|m| m.as_str().to_string())
}

pub fn now_millis() -> u128 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis())
        .unwrap_or(0)
}

pub fn check_proxy_name(
    paths: &AppPaths,
    cfg: &AppConfig,
    version: &str,
    exe: &std::path::Path,
    name: &str,
    server_addr: &str,
    server_port: u16,
    token: &str,
) -> Result<bool, String> {
    let mut test = cfg.clone();
    test.server.addr = server_addr.trim().to_string();
    test.server.port = server_port;
    test.server.token = token.trim().to_string();
    let mut proxy = ProxyConfig::default();
    proxy.name = name.trim().to_string();
    proxy.proxy_type = "stcp".into();
    proxy.local_ip = "127.0.0.1".into();
    proxy.local_port = 1;
    proxy.secret_key = Some("frpui-name-check".into());
    proxy.enabled = true;
    test.proxies = vec![proxy];

    let use_toml = compare_versions(version, "0.52.0") != Ordering::Less || !is_parsable(version);
    let config_path = paths.temp_dir().join(format!(
        "frpui-namecheck-{}.{}",
        now_millis(),
        if use_toml { "toml" } else { "ini" }
    ));
    let content = if use_toml {
        build_toml(&test, None)
    } else {
        build_ini(&test, None)
    };
    fs::write(&config_path, content).map_err(|e| format!("写入检查配置失败：{e}"))?;

    let mut command = Command::new(exe);
    command
        .arg("-c")
        .arg(&config_path)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    no_window(&mut command);
    let mut child = command
        .spawn()
        .map_err(|e| format!("启动 frpc 检查失败：{e}"))?;

    let (tx, rx) = mpsc::channel::<String>();
    if let Some(stdout) = child.stdout.take() {
        let tx = tx.clone();
        thread::spawn(move || {
            for line in BufReader::new(stdout).lines().map_while(Result::ok) {
                let _ = tx.send(line);
            }
        });
    }
    if let Some(stderr) = child.stderr.take() {
        let tx = tx.clone();
        thread::spawn(move || {
            for line in BufReader::new(stderr).lines().map_while(Result::ok) {
                let _ = tx.send(line);
            }
        });
    }
    drop(tx);

    let deadline = Instant::now() + Duration::from_secs(6);
    let mut outcome: Option<bool> = None;
    let mut detail = String::new();
    while Instant::now() < deadline {
        match rx.recv_timeout(Duration::from_millis(200)) {
            Ok(line) => {
                let clean = ansi_regex().replace_all(&line, "").trim().to_string();
                let lower = clean.to_ascii_lowercase();
                if lower.contains("already exists") {
                    outcome = Some(true);
                    break;
                }
                if lower.contains("start proxy success") {
                    outcome = Some(false);
                    break;
                }
                if lower.contains("token in login doesn't match")
                    || lower.contains("token in login does not match")
                {
                    detail = "Token 与服务端不一致，请检查该代理的 Token".into();
                } else if lower.contains("login to server failed")
                    || lower.contains("connect to server error")
                    || lower.contains("start error")
                {
                    detail = clean;
                }
            }
            Err(mpsc::RecvTimeoutError::Timeout) => {}
            Err(mpsc::RecvTimeoutError::Disconnected) => break,
        }
        if let Ok(Some(status)) = child.try_wait() {
            detail = format!("frpc 检查进程退出（退出码 {:?}）", status.code());
            break;
        }
    }

    let _ = child.kill();
    let _ = child.wait();
    let _ = fs::remove_file(&config_path);

    match outcome {
        Some(exists) => Ok(exists),
        None if detail.is_empty() => Err("无法连接服务端检查代理名称".into()),
        None => Err(detail),
    }
}

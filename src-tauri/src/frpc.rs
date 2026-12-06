use crate::events::emit_event;
use crate::models::{AppConfig, FrpcState, InstalledVersion, LogLine};
use crate::paths::{file_size, sanitize_version, AppPaths};
use regex::Regex;
use serde_json::Value;
use std::cmp::Ordering;
use std::collections::VecDeque;
use std::fs;
use std::io::{BufRead, BufReader};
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
use std::thread;
use std::time::{Duration, SystemTime, UNIX_EPOCH};
use tauri::AppHandle;

const MAX_BUFFERED_LINES: usize = 3000;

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

pub struct FrpcManager {
    paths: AppPaths,
    child: Option<Child>,
    job: Option<isize>,
    state: FrpcState,
    logs: VecDeque<LogLine>,
    dirty: bool,
    last_exit_code: Option<i32>,
}

#[cfg(windows)]
fn attach_child_job(child: &Child) -> Option<isize> {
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
fn attach_child_job(_child: &Child) -> Option<isize> {
    None
}

#[cfg(windows)]
fn close_job(job: isize) {
    use std::ffi::c_void;
    unsafe {
        let _ = CloseHandle(HANDLE(job as *mut c_void));
    }
}

#[cfg(not(windows))]
fn close_job(_job: isize) {}

impl Drop for FrpcManager {
    fn drop(&mut self) {
        if let Some(job) = self.job.take() {
            close_job(job);
        }
    }
}

impl FrpcManager {
    pub fn new(paths: AppPaths) -> Self {
        let log_file = paths.log_file();
        if file_size(&log_file) > 5 * 1024 * 1024 {
            let _ = fs::rename(&log_file, log_file.with_extension("log.old"));
        }
        Self {
            paths,
            child: None,
            job: None,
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
        self.installed_versions(None)
            .into_iter()
            .next()
            .map(|v| v.version)
    }

    pub fn installed_versions(&self, configured: Option<&str>) -> Vec<InstalledVersion> {
        let active = self.active_version(configured);
        let mut list = Vec::new();
        if let Ok(entries) = fs::read_dir(self.paths.versions_dir()) {
            for entry in entries.flatten() {
                let dir = entry.path();
                if !dir.is_dir() {
                    continue;
                }
                let exe = dir.join("frpc.exe");
                if !exe.exists() {
                    continue;
                }
                let version = dir
                    .file_name()
                    .map(|n| n.to_string_lossy().to_string())
                    .unwrap_or_default();
                list.push(InstalledVersion {
                    active: active.as_deref() == Some(version.as_str()),
                    version,
                    path: exe.to_string_lossy().to_string(),
                    size: file_size(&exe),
                });
            }
        }
        list.sort_by(|a, b| compare_versions(&b.version, &a.version));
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

        if cfg.server.addr.trim().is_empty() {
            return Err("请先填写 frps 服务器地址".into());
        }
        for proxy in cfg.proxies.iter().filter(|p| p.enabled) {
            let name = if proxy.name.trim().is_empty() {
                format!("代理 {}", proxy.id)
            } else {
                proxy.name.clone()
            };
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

        let mut m = manager.lock().map_err(|_| "frpc 状态锁失败")?;
        let version = m
            .active_version(cfg.active_version.as_deref())
            .ok_or_else(|| "尚未安装 frpc，请先在「系统设置」中下载或导入 frpc".to_string())?;
        let exe = m.paths.version_exe(&version);
        if !exe.exists() {
            return Err("frpc 可执行文件不存在，请重新安装".into());
        }
        let config_path = write_runtime_config(&m.paths, cfg, &version)?;

        let line = m.append_log(&format!("[GUI] 正在启动 frpc {version} ..."), None);
        if let Some(line) = line {
            emit_event(app, "frpc.log", serde_json::to_value(line).unwrap_or(Value::Null));
        }

        let mut command = Command::new(&exe);
        command
            .arg("-c")
            .arg(&config_path)
            .current_dir(exe.parent().unwrap_or_else(|| std::path::Path::new(".")))
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        no_window(&mut command);

        let mut child = command
            .spawn()
            .map_err(|e| format!("frpc 启动失败：{e}"))?;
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
        };
        m.dirty = false;
        let state = m.state.clone();
        drop(m);

        emit_event(app, "frpc.state", serde_json::to_value(&state).unwrap_or(Value::Null));
        if let Some(stdout) = stdout {
            spawn_reader(stdout, manager.clone(), app.clone());
        }
        if let Some(stderr) = stderr {
            spawn_reader(stderr, manager.clone(), app.clone());
        }
        spawn_monitor(manager.clone(), app.clone(), pid);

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
        if let Some(mut child) = m.child.take() {
            let _ = child.kill();
            let _ = child.wait();
        }
        if let Some(job) = m.job.take() {
            close_job(job);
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

fn is_vhost_unsupported(message: &str) -> bool {
    let lower = message.to_ascii_lowercase();
    lower.contains("vhost http port is not set") || lower.contains("vhost https port is not set")
}

fn spawn_reader<R: std::io::Read + Send + 'static>(
    reader: R,
    manager: Arc<Mutex<FrpcManager>>,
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
                let vhost_unsupported = is_vhost_unsupported(&line.message);
                emit_event(&app, "frpc.log", serde_json::to_value(line).unwrap_or(Value::Null));
                if vhost_unsupported {
                    crate::handle_vhost_unsupported(&app);
                }
            }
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
                            &format!("[GUI] frpc 已退出（退出码 {code}）"),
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

pub fn write_runtime_config(
    paths: &AppPaths,
    cfg: &AppConfig,
    version: &str,
) -> Result<std::path::PathBuf, String> {
    let use_toml = compare_versions(version, "0.52.0") != Ordering::Less || !is_parsable(version);
    let (path, alt, content) = if use_toml {
        (
            paths.toml_file(),
            paths.ini_file(),
            build_toml(cfg),
        )
    } else {
        (
            paths.ini_file(),
            paths.toml_file(),
            build_ini(cfg),
        )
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

pub fn build_toml(cfg: &AppConfig) -> String {
    let mut out = String::new();
    out.push_str("# Generated by FrpUI. Do not edit manually.\n");
    out.push_str(&format!("serverAddr = {}\n", quote(&cfg.server.addr)));
    out.push_str(&format!("serverPort = {}\n", cfg.server.port));
    if !cfg.server.token.trim().is_empty() {
        out.push_str("auth.method = \"token\"\n");
        out.push_str(&format!("auth.token = {}\n", quote(&cfg.server.token)));
    }
    out.push_str("loginFailExit = false\n");
    out.push_str("log.level = \"info\"\n\n");

    for p in cfg.proxies.iter().filter(|p| p.enabled) {
        out.push_str("[[proxies]]\n");
        out.push_str(&format!("name = {}\n", quote(&p.name)));
        out.push_str(&format!("type = {}\n", quote(&p.proxy_type)));
        out.push_str(&format!("localIP = {}\n", quote(&p.local_ip)));
        out.push_str(&format!("localPort = {}\n", p.local_port));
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

pub fn build_ini(cfg: &AppConfig) -> String {
    let mut out = String::new();
    out.push_str("[common]\n");
    out.push_str(&format!("server_addr = {}\n", cfg.server.addr));
    out.push_str(&format!("server_port = {}\n", cfg.server.port));
    if !cfg.server.token.trim().is_empty() {
        out.push_str(&format!("token = {}\n", cfg.server.token));
    }
    out.push_str("login_fail_exit = false\n");
    out.push_str("log_level = info\n\n");

    for p in cfg.proxies.iter().filter(|p| p.enabled) {
        out.push_str(&format!("[{}]\n", p.name));
        out.push_str(&format!("type = {}\n", p.proxy_type));
        out.push_str(&format!("local_ip = {}\n", p.local_ip));
        out.push_str(&format!("local_port = {}\n", p.local_port));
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

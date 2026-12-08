#[path = "../../src-tauri/src/models.rs"]
mod models;
#[path = "../../src-tauri/src/paths.rs"]
mod paths;
#[path = "../../src-tauri/src/config.rs"]
mod config;
#[path = "../../src-tauri/src/release.rs"]
mod release;
#[path = "../../src-tauri/src/self_update.rs"]
mod self_update;
#[path = "../../src-tauri/src/frpc.rs"]
mod frpc;
#[path = "../../src-tauri/src/frps.rs"]
mod frps;
#[path = "../../src-tauri/src/process.rs"]
mod process;

mod events;
mod service;

use axum::{
    body::Bytes,
    extract::{DefaultBodyLimit, Json, Query, State},
    http::HeaderMap,
    response::{
        sse::{Event, KeepAlive, Sse},
        IntoResponse,
    },
    routing::{get, post},
    Router,
};
use events::AppHandle;
use futures_util::StreamExt;
use serde::Deserialize;
use serde_json::{json, Value};
use service::Service;
use std::convert::Infallible;
use std::path::PathBuf;
use std::sync::Arc;
use tokio_stream::wrappers::BroadcastStream;
use tower_http::services::{ServeDir, ServeFile};

pub fn handle_vhost_unsupported(_app: &AppHandle) {}

fn spawn_auto_start(service: Arc<Service>) {
    tokio::spawn(async move {
        tokio::time::sleep(std::time::Duration::from_millis(800)).await;
        if let Err(error) = service.rpc("app.ready", json!({})).await {
            eprintln!("[FrpUI] auto start failed: {error}");
        }
    });
}

#[derive(Debug, Deserialize)]
struct RpcRequest {
    #[serde(default)]
    id: Value,
    method: String,
    #[serde(default)]
    params: Value,
}

#[derive(Debug, Deserialize)]
struct ImportQuery {
    target: Option<String>,
    filename: Option<String>,
}

async fn health() -> impl IntoResponse {
    Json(json!({ "ok": true, "service": "frpui-server" }))
}

async fn shutdown_signal() {
    #[cfg(unix)]
    {
        use tokio::signal::unix::{signal, SignalKind};
        if let Ok(mut term) = signal(SignalKind::terminate()) {
            tokio::select! {
                _ = tokio::signal::ctrl_c() => {},
                _ = term.recv() => {},
            }
        } else {
            let _ = tokio::signal::ctrl_c().await;
        }
    }
    #[cfg(not(unix))]
    {
        let _ = tokio::signal::ctrl_c().await;
    }
}

async fn rpc_handler(
    State(service): State<Arc<Service>>,
    headers: HeaderMap,
    Json(request): Json<RpcRequest>,
) -> Json<Value> {
    if !is_admin(&headers) && is_write_method(&request.method) {
        return Json(json!({
            "type": "rpc",
            "id": request.id,
            "ok": false,
            "error": "需要飞牛系统管理员权限"
        }));
    }
    match service.rpc(&request.method, request.params).await {
        Ok(result) => Json(json!({
            "type": "rpc",
            "id": request.id,
            "ok": true,
            "result": result
        })),
        Err(error) => Json(json!({
            "type": "rpc",
            "id": request.id,
            "ok": false,
            "error": error
        })),
    }
}

async fn import_handler(
    State(service): State<Arc<Service>>,
    headers: HeaderMap,
    Query(query): Query<ImportQuery>,
    body: Bytes,
) -> Json<Value> {
    if !is_admin(&headers) {
        return Json(json!({ "ok": false, "error": "需要飞牛系统管理员权限" }));
    }
    let target = query.target.unwrap_or_else(|| "frpc".into());
    if target != "frpc" && target != "frps" {
        return Json(json!({ "ok": false, "error": "导入目标无效" }));
    }
    if body.is_empty() {
        return Json(json!({ "ok": false, "error": "上传文件为空" }));
    }
    let raw_name = query.filename.unwrap_or_else(|| "upload.zip".into());
    let filename = std::path::Path::new(&raw_name)
        .file_name()
        .map(|name| name.to_string_lossy().to_string())
        .unwrap_or_else(|| "upload.zip".into());
    let stamp = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|value| value.as_millis())
        .unwrap_or(0);
    let temp_dir = service.paths.temp_dir();
    if let Err(error) = std::fs::create_dir_all(&temp_dir) {
        return Json(json!({ "ok": false, "error": format!("创建临时目录失败：{error}") }));
    }
    let path = temp_dir.join(format!("import-{stamp}-{filename}"));
    if let Err(error) = std::fs::write(&path, &body) {
        return Json(json!({ "ok": false, "error": format!("保存上传文件失败：{error}") }));
    }
    let service_clone = service.clone();
    let target_clone = target.clone();
    let path_clone = path.clone();
    let result = tokio::task::spawn_blocking(move || {
        service_clone.import_file(&target_clone, &path_clone)
    })
    .await;
    let _ = std::fs::remove_file(&path);
    match result {
        Ok(Ok(value)) => Json(json!({ "ok": true, "result": value })),
        Ok(Err(error)) => Json(json!({ "ok": false, "error": error })),
        Err(error) => Json(json!({ "ok": false, "error": format!("导入失败：{error}") })),
    }
}

fn is_admin(headers: &HeaderMap) -> bool {
    match headers.get("x-trim-isadmin").and_then(|value| value.to_str().ok()) {
        Some(value) => value.eq_ignore_ascii_case("true"),
        // 本地开发/TCP 模式没有网关头，按管理员处理。
        None => true,
    }
}

fn is_write_method(method: &str) -> bool {
    !matches!(
        method,
        "app.info"
            | "config.get"
            | "frpc.state"
            | "frpc.versions"
            | "frpc.releases"
            | "frpc.checkUpdate"
            | "frpc.checkName"
            | "frps.state"
            | "frps.versions"
            | "frps.channels"
            | "frps.channel.detail"
            | "logs.read"
            | "app.update.check"
            | "app.update.log"
    )
}

async fn events_handler() -> Sse<impl futures_util::Stream<Item = Result<Event, Infallible>>> {
    let receiver = events::subscribe();
    let stream = BroadcastStream::new(receiver).filter_map(|message| async move {
        match message {
            Ok(event) => {
                let data = serde_json::to_string(&event).unwrap_or_default();
                Some(Ok(Event::default().data(data)))
            }
            Err(_) => None,
        }
    });
    Sse::new(stream).keep_alive(KeepAlive::default())
}

fn default_ui_dir() -> PathBuf {
    if let Some(dir) = std::env::var_os("FRPUI_UI_DIR") {
        return PathBuf::from(dir);
    }
    if let Ok(exe) = std::env::current_exe() {
        if let Some(parent) = exe.parent() {
            let dir = parent.join("ui");
            if dir.join("index.html").exists() {
                return dir;
            }
        }
    }
    PathBuf::from("web/dist")
}

#[tokio::main]
async fn main() {
    let service = Arc::new(Service::new());
    let ui_dir = default_ui_dir();
    if !ui_dir.join("index.html").exists() {
        eprintln!(
            "[FrpUI] 未找到前端资源：{}，请设置 FRPUI_UI_DIR",
            ui_dir.display()
        );
    }

    let index_path = ui_dir.join("index.html");
    let base = Router::new()
        .route("/api/health", get(health))
        .route("/api/rpc", post(rpc_handler))
        .route("/api/import", post(import_handler))
        .route("/api/events", get(events_handler))
        .layer(DefaultBodyLimit::max(64 * 1024 * 1024))
        .fallback_service(ServeDir::new(ui_dir).append_index_html_on_directories(true))
        .with_state(service.clone());
    let prefix = std::env::var("FRPUI_GATEWAY_PREFIX")
        .unwrap_or_else(|_| "/app/frpui".to_string());
    let app = if prefix.is_empty() || prefix == "/" {
        base
    } else {
        let index_route = format!("{}/", prefix.trim_end_matches('/'));
        Router::new()
            .route_service(&index_route, ServeFile::new(index_path))
            .nest(&prefix, base.clone())
            .merge(base)
    };

    if let Ok(health_bind) = std::env::var("FRPUI_HEALTH_BIND") {
        let health_port_file = std::env::var("FRPUI_HEALTH_PORT_FILE").ok();
        let health_app = Router::new().route("/api/health", get(health));
        tokio::spawn(async move {
            match tokio::net::TcpListener::bind(&health_bind).await {
                Ok(listener) => {
                    if let (Some(path), Ok(addr)) = (health_port_file, listener.local_addr()) {
                        let _ = tokio::fs::write(path, addr.port().to_string()).await;
                    }
                    let _ = axum::serve(listener, health_app).await;
                }
                Err(error) => {
                    eprintln!("[FrpUI] 健康检查端口 {health_bind} 监听失败: {error}");
                }
            }
        });
    }

    let bind = std::env::var("FRPUI_BIND").unwrap_or_else(|_| "127.0.0.1:7979".to_string());
    if let Some(socket) = std::env::var_os("FRPUI_SOCKET") {
        #[cfg(unix)]
        {
            let socket = PathBuf::from(socket);
            if let Some(parent) = socket.parent() {
                let _ = std::fs::create_dir_all(parent);
            }
            let _ = std::fs::remove_file(&socket);
            let listener = match tokio::net::UnixListener::bind(&socket) {
                Ok(listener) => listener,
                Err(error) => {
                    eprintln!("[FrpUI] 无法监听 Unix Socket {}: {error}", socket.display());
                    std::process::exit(1);
                }
            };
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt;
                let _ = std::fs::set_permissions(&socket, std::fs::Permissions::from_mode(0o660));
            }
            println!("[FrpUI] NAS 服务已启动：unix:{}", socket.display());
            spawn_auto_start(service.clone());
            let result = axum::serve(listener, app)
                .with_graceful_shutdown(shutdown_signal())
                .await;
            service.shutdown();
            if let Err(error) = result {
                eprintln!("[FrpUI] 服务异常退出：{error}");
            }
            return;
        }
        #[cfg(not(unix))]
        {
            eprintln!("[FrpUI] 当前平台不支持 Unix Socket，忽略 FRPUI_SOCKET");
            let _ = socket;
        }
    }
    let listener = match tokio::net::TcpListener::bind(&bind).await {
        Ok(listener) => listener,
        Err(error) => {
            eprintln!("[FrpUI] 无法监听 {bind}: {error}");
            std::process::exit(1);
        }
    };
    println!("[FrpUI] NAS 服务已启动：http://{bind}");
    spawn_auto_start(service.clone());
    let result = axum::serve(listener, app)
        .with_graceful_shutdown(shutdown_signal())
        .await;
    service.shutdown();
    if let Err(error) = result {
        eprintln!("[FrpUI] 服务异常退出：{error}");
    }
}

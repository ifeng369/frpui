use serde_json::Value;
pub use tauri::AppHandle;
use tauri::Emitter;

pub fn emit_event(app: &AppHandle, name: &str, data: Value) {
    let payload = serde_json::json!({ "name": name, "data": data });
    let _ = app.emit("bridge-event", payload);
}

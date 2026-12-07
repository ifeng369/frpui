use serde::Serialize;
use serde_json::Value;
use std::sync::OnceLock;
use tokio::sync::broadcast;

#[derive(Clone, Copy, Debug, Default)]
pub struct AppHandle;

#[derive(Clone, Debug, Serialize)]
pub struct BridgeEvent {
    pub name: String,
    pub data: Value,
}

fn bus() -> &'static broadcast::Sender<BridgeEvent> {
    static BUS: OnceLock<broadcast::Sender<BridgeEvent>> = OnceLock::new();
    BUS.get_or_init(|| {
        let (tx, _) = broadcast::channel(512);
        tx
    })
}

pub fn emit_event(_app: &AppHandle, name: &str, data: Value) {
    let _ = bus().send(BridgeEvent {
        name: name.to_string(),
        data,
    });
}

pub fn subscribe() -> broadcast::Receiver<BridgeEvent> {
    bus().subscribe()
}

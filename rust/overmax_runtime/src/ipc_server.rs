//! Overmax IPC Service & Domain RPC Dispatcher.
//!
//! Exposes real-time game events over SSE (`/events`) and query/control capabilities
//! over JSON-RPC 2.0 (`/rpc`) via the pure `transport` loopback engine.

use crate::transport::{
    format_sse_frame as transport_format_sse, now_ms, spawn_loopback_service, LoopbackServerConfig,
    TransportHandle,
};
use overmax_core::{lock_or_recover, Difficulty, GameSessionState, Mode, PlayContext, SceneType};
use overmax_data::config::settings::{IpcSettings, IPC_PORT_BAND};
use overmax_data::{RecordManager, VArchiveDB};
use serde::Serialize;
use serde_json::{json, Value};
use std::path::PathBuf;
use std::sync::mpsc::{Sender, SyncSender};
use std::sync::{Arc, Mutex};

pub const PROTOCOL_ID: &str = "overmax-ipc/1";

// ─────────────────────────────────────────────────────────────────────────────
// Public Handles & Types
// ─────────────────────────────────────────────────────────────────────────────

/// Handle for the GUI thread to publish real-time game events and the state that RPC answers with.
#[derive(Clone)]
pub struct IpcPublisher {
    tx: SyncSender<IpcEvent>,
    state: Arc<Mutex<IpcState>>,
}

impl IpcPublisher {
    pub fn publish(&self, event: IpcEvent) {
        let _ = self.tx.try_send(event);
    }

    /// The last stable song stays until another one is stable.
    pub fn update_state(&self, state: &GameSessionState) {
        let mut shared = lock_or_recover(&self.state);
        let last_stable_context = if state.is_stable {
            state.context.clone()
        } else {
            shared.snapshot.take().and_then(|s| s.last_stable_context)
        };
        shared.snapshot = Some(IpcSnapshot {
            scene: state.scene,
            is_stable: state.is_stable,
            is_fullscreen: state.is_fullscreen,
            last_stable_context,
        });
    }

    pub fn update_recommendations(&self, recommendations: Value) {
        lock_or_recover(&self.state).recommendations = Some(recommendations);
    }
}

/// Handle to signal graceful shutdown of the IPC server.
pub type IpcServerHandle = TransportHandle;

/// Currently bound port slot (`None` = inactive/disabled).
pub type BoundPortSlot = Arc<Mutex<Option<u16>>>;

/// Inbound control commands from IPC clients to GUI thread.
#[derive(Clone, Debug)]
pub enum IpcCommand {
    SetOverlayVisibility(bool),
}

/// Shared data access handles for read-only RPC queries.
#[derive(Clone)]
pub struct IpcDataSources {
    /// 뒤에서 새 곡 목록을 받으면 앱이 안의 `Arc`를 바꿔 끼운다.
    pub varchive_db: Arc<Mutex<Arc<VArchiveDB>>>,
    pub record_manager: Arc<RecordManager>,
}

/// Spawns the IPC manager and SSE hub via the loopback transport engine.
pub fn spawn_ipc_manager(
    root: PathBuf,
    settings: Arc<Mutex<Value>>,
    app_version: &'static str,
    cmd_tx: Sender<IpcCommand>,
    data: IpcDataSources,
) -> (IpcPublisher, IpcServerHandle, BoundPortSlot) {
    let transport_config = LoopbackServerConfig {
        root,
        protocol_id: PROTOCOL_ID,
        manifest_name: "overmax",
        port_band: IPC_PORT_BAND,
    };

    let state = Arc::new(Mutex::new(IpcState::default()));
    let first = state.clone();
    let shared = state.clone();
    let (tx, handle, bound_slot) = spawn_loopback_service(
        transport_config,
        move || read_ipc_settings(&settings),
        move |event: &IpcEvent, seq| format_sse_frame(event, seq, app_version),
        move || {
            let shared = lock_or_recover(&first);
            shared.snapshot.as_ref().map(|s| IpcEvent::StateSnapshot {
                payload: snapshot_json(s),
            })
        },
        move |body| dispatch_rpc_endpoint(body, &shared, &cmd_tx, &data),
    );

    (IpcPublisher { tx, state }, handle, bound_slot)
}

// ─────────────────────────────────────────────────────────────────────────────
// Event Types & Envelope Serialization
// ─────────────────────────────────────────────────────────────────────────────

#[derive(Clone, Debug, Serialize, Default)]
pub struct SongMeta {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub floor_name: Option<String>,
}

#[derive(Clone, Debug, Serialize)]
#[serde(tag = "type")]
pub enum IpcEvent {
    SceneDetected {
        scene: String,
    },
    SongDetected {
        song_id: i32,
        mode: String,
        diff: String,
        rate: f32,
        is_max_combo: bool,
        #[serde(flatten)]
        meta: SongMeta,
    },
    PlayVerified {
        song_id: i32,
        mode: String,
        diff: String,
        rate: f32,
        is_max_combo: bool,
        is_pb: bool,
        #[serde(flatten)]
        meta: SongMeta,
    },
    ContextUpdated {
        context: Option<Value>,
    },
    StateSnapshot {
        payload: Value,
    },
}

impl IpcEvent {
    fn sse_name(&self) -> &'static str {
        match self {
            IpcEvent::SceneDetected { .. } => "scene_detected",
            IpcEvent::SongDetected { .. } => "song_detected",
            IpcEvent::PlayVerified { .. } => "play_verified",
            IpcEvent::ContextUpdated { .. } => "context_updated",
            IpcEvent::StateSnapshot { .. } => "state_snapshot",
        }
    }

    fn payload(&self) -> Value {
        match self {
            IpcEvent::StateSnapshot { payload } => payload.clone(),
            _ => {
                let mut val = serde_json::to_value(self).unwrap_or(Value::Null);
                if let Value::Object(ref mut map) = val {
                    map.remove("type");
                }
                val
            }
        }
    }
}

fn format_sse_frame(event: &IpcEvent, seq: u64, app_version: &str) -> String {
    let name = event.sse_name();
    let data = json!({
        "protocol": PROTOCOL_ID,
        "type": name,
        "seq": seq,
        "ts_ms": now_ms(),
        "app_version": app_version,
        "payload": event.payload(),
    });
    transport_format_sse(name, &data.to_string())
}

fn read_ipc_settings(settings: &Mutex<Value>) -> (bool, u16) {
    let ipc = lock_or_recover(settings).get("ipc").cloned();
    let ipc: IpcSettings = ipc
        .and_then(|v| serde_json::from_value(v).ok())
        .unwrap_or_default();
    (ipc.enabled, ipc.port)
}

// ─────────────────────────────────────────────────────────────────────────────
// Domain RPC Dispatcher (JSON-RPC 2.0)
// ─────────────────────────────────────────────────────────────────────────────

type RpcResult = Result<Value, (i32, String)>;

fn dispatch_rpc_endpoint(
    body: &str,
    state: &Mutex<IpcState>,
    commands: &Sender<IpcCommand>,
    data: &IpcDataSources,
) -> (u16, &'static str, Value) {
    let request = serde_json::from_str::<Value>(body);
    let id = request.as_ref().map_or(Value::Null, |r| r["id"].clone());
    let result = match &request {
        Err(_) => Err((-32700, "Parse error".to_string())),
        Ok(request) => match request["method"].as_str() {
            None => Err((-32600, "Invalid Request".to_string())),
            Some(method) => call(method, &request["params"], state, commands, data),
        },
    };
    match result {
        Ok(result) => (
            200,
            "OK",
            json!({"jsonrpc": "2.0", "id": id, "result": result}),
        ),
        Err((code, message)) => (
            500,
            "Internal Server Error",
            json!({"jsonrpc": "2.0", "id": id, "error": {"code": code, "message": message}}),
        ),
    }
}

fn call(
    method: &str,
    params: &Value,
    state: &Mutex<IpcState>,
    commands: &Sender<IpcCommand>,
    data: &IpcDataSources,
) -> RpcResult {
    let invalid = |what: &str| (-32602, format!("invalid params: {what}"));
    let missing = |what: &str| (-32001, what.to_string());
    match method {
        "list_methods" => Ok(json!({
            "methods": ["get_current_context", "get_recommendations", "get_song_info",
                        "get_recent_plays", "set_overlay_visibility", "list_methods"],
            "protocol": PROTOCOL_ID,
        })),
        "get_current_context" => lock_or_recover(state)
            .snapshot
            .as_ref()
            .map(snapshot_json)
            .ok_or_else(|| missing("no session snapshot available")),
        "get_recommendations" => lock_or_recover(state)
            .recommendations
            .clone()
            .ok_or_else(|| missing("no recommendations available")),
        "get_song_info" => {
            let song_id = params[0]
                .as_i64()
                .ok_or_else(|| invalid("song_id (number) required"))?
                as i32;
            let songs = lock_or_recover(&data.varchive_db).clone();
            let song = songs
                .search_by_id(song_id)
                .ok_or_else(|| missing("song not found"))?;
            let patterns: Vec<Value> = Mode::ALL
                .into_iter()
                .flat_map(|mode| Difficulty::ALL.map(|diff| (mode, diff)))
                .filter_map(|(mode, diff)| {
                    let pattern = song.get_pattern(mode, diff)?;
                    Some(json!({
                        "mode": mode.as_str(),
                        "diff": diff.as_str(),
                        "level": pattern.level,
                        "floor_name": pattern.floor_name.as_deref(),
                    }))
                })
                .collect();
            Ok(json!({
                "song_id": song_id,
                "title": song.name,
                "composer": song.composer,
                "dlc": song.dlc_code,
                "patterns": patterns,
            }))
        }
        "get_recent_plays" => {
            let current = || {
                let shared = lock_or_recover(state);
                let song = shared.snapshot.as_ref()?.last_stable_context.as_ref()?;
                Some(song.mode)
            };
            let mode = params[0]
                .as_str()
                .and_then(Mode::from_str)
                .or_else(current)
                .ok_or_else(|| invalid("mode required (no active session to infer from)"))?;
            let limit = params[1].as_u64().map_or(20, |n| n.clamp(1, 100) as usize);
            let plays: Vec<Value> = data
                .record_manager
                .get_recent_records(mode, limit)
                .iter()
                .map(|r| {
                    json!({
                        "song_id": r.song_id,
                        "mode": r.button_mode.as_str(),
                        "diff": r.difficulty.as_str(),
                        "rate": r.rate,
                        "is_max_combo": r.is_max_combo,
                        "played_at_unix": r.updated_at,
                    })
                })
                .collect();
            Ok(json!({ "plays": plays }))
        }
        "set_overlay_visibility" => {
            let visible = params[0].as_bool().unwrap_or(false);
            let _ = commands.send(IpcCommand::SetOverlayVisibility(visible));
            Ok(Value::Null)
        }
        other => Err((-32601, format!("method not found: {other}"))),
    }
}

// ─────────────────────────────────────────────────────────────────────────────
// State shared between the publisher and the server
// ─────────────────────────────────────────────────────────────────────────────

#[derive(Default)]
struct IpcState {
    snapshot: Option<IpcSnapshot>,
    recommendations: Option<Value>,
}

/// Scene status is current; retained song context may belong to an earlier scene.
/// Keep this IPC projection separate from the pipeline's verified session state.
struct IpcSnapshot {
    scene: SceneType,
    is_stable: bool,
    is_fullscreen: bool,
    last_stable_context: Option<PlayContext>,
}
fn snapshot_json(state: &IpcSnapshot) -> Value {
    let context = state.last_stable_context.as_ref().map(|ctx| {
        json!({
            "song_id": ctx.song_id,
            "mode": ctx.mode.as_str(),
            "diff": ctx.diff.as_str(),
            "rate": ctx.rate,
            "is_max_combo": ctx.is_max_combo,
        })
    });
    json!({
        "scene": format!("{:?}", state.scene),
        "stable": state.is_stable,
        "fullscreen": state.is_fullscreen,
        "context": context,
    })
}

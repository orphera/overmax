//! Overmax IPC Service & Domain RPC Dispatcher.
//!
//! Exposes real-time game events over SSE (`/events`) and query/control capabilities
//! over JSON-RPC 2.0 (`/rpc`) via the pure `transport` loopback engine.

use crate::transport::http;
use crate::transport::sse::{SseClients, SseEvent};
use overmax_core::{lock_or_recover, Difficulty, GameSessionState, Mode, PlayContext, SceneType};
use overmax_data::config::settings::{IpcSettings, IPC_PORT_BAND};
use overmax_data::{RecordManager, VArchiveDB};
use serde::Serialize;
use serde_json::{json, Value};
use std::net::{TcpListener, TcpStream};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::Sender;
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

pub const PROTOCOL_ID: &str = "overmax-ipc/1";
const MAX_RPC_BODY: usize = 64 * 1024;
/// How often to look for a new connection, and for changed settings while the server is off.
const POLL_OPEN: Duration = Duration::from_millis(50);
const POLL_CLOSED: Duration = Duration::from_millis(250);

// ─────────────────────────────────────────────────────────────────────────────
// Public Handles & Types
// ─────────────────────────────────────────────────────────────────────────────

/// Handle for the GUI thread to publish real-time game events and the state that RPC answers with.
#[derive(Clone)]
pub struct IpcPublisher {
    clients: Arc<SseClients>,
    state: Arc<Mutex<IpcState>>,
}

impl IpcPublisher {
    pub fn publish(&self, event: IpcEvent) {
        self.clients.send(&event.into_sse());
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
pub struct IpcServerHandle {
    stop: Arc<AtomicBool>,
    thread: Option<JoinHandle<()>>,
}

impl IpcServerHandle {
    /// Returns once the port is closed and the endpoint file says so.
    pub fn shutdown(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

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

/// Starts the IPC server. It follows `ipc` in the settings while it runs.
pub fn spawn_ipc_manager(
    root: PathBuf,
    settings: Arc<Mutex<Value>>,
    app_version: &'static str,
    commands: Sender<IpcCommand>,
    data: IpcDataSources,
) -> (IpcPublisher, IpcServerHandle, BoundPortSlot) {
    let publisher = IpcPublisher {
        clients: Default::default(),
        state: Default::default(),
    };
    let bound_port = BoundPortSlot::default();
    let server = Arc::new(Server {
        root,
        settings,
        app_version,
        commands,
        data,
        state: publisher.state.clone(),
        clients: publisher.clients.clone(),
        bound_port: bound_port.clone(),
    });
    let stop = Arc::new(AtomicBool::new(false));
    let shutdown = stop.clone();
    let thread = std::thread::Builder::new()
        .name("ipc-server".into())
        .spawn(move || server.run(&shutdown))
        .expect("ipc-server thread");
    let handle = IpcServerHandle {
        stop,
        thread: Some(thread),
    };
    (publisher, handle, bound_port)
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
#[serde(untagged)]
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
}

impl IpcEvent {
    fn into_sse(self) -> SseEvent {
        SseEvent {
            name: match self {
                IpcEvent::SceneDetected { .. } => "scene_detected",
                IpcEvent::SongDetected { .. } => "song_detected",
                IpcEvent::PlayVerified { .. } => "play_verified",
                IpcEvent::ContextUpdated { .. } => "context_updated",
            },
            payload: json!(self),
        }
    }
}

fn format_sse_frame(event: &SseEvent, seq: u64, app_version: &str) -> String {
    let data = json!({
        "protocol": PROTOCOL_ID,
        "type": event.name,
        "seq": seq,
        "ts_ms": SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_millis()),
        "app_version": app_version,
        "payload": event.payload,
    });
    format!("event: {}\ndata: {data}\n\n", event.name)
}

// ─────────────────────────────────────────────────────────────────────────────
// Server
// ─────────────────────────────────────────────────────────────────────────────

struct Server {
    root: PathBuf,
    settings: Arc<Mutex<Value>>,
    app_version: &'static str,
    commands: Sender<IpcCommand>,
    data: IpcDataSources,
    state: Arc<Mutex<IpcState>>,
    clients: Arc<SseClients>,
    bound_port: BoundPortSlot,
}

impl Server {
    /// Follows the settings and accepts connections until `shutdown` is set.
    fn run(self: Arc<Self>, shutdown: &AtomicBool) {
        // The port that the settings ask for. The open one can be another port of the band.
        let mut wanted = None;
        let mut listener: Option<(TcpListener, u16)> = None;
        // The last run may have left its port in the file.
        self.announce(None);
        while !shutdown.load(Ordering::Relaxed) {
            let settings = self.ipc_settings();
            let port = settings.enabled.then_some(settings.port);
            if wanted != port {
                wanted = port;
                listener = None;
                self.clients.close_all();
                self.announce(None);
            }
            if let (Some(port), None) = (wanted, &listener) {
                listener = http::bind(port, IPC_PORT_BAND);
                if let Some((_, port)) = &listener {
                    self.announce(Some(*port));
                }
            }
            if let Some(Ok((stream, peer))) = listener.as_ref().map(|l| l.0.accept()) {
                if peer.ip().is_loopback() {
                    let server = self.clone();
                    let _ = std::thread::Builder::new()
                        .name("ipc-request".into())
                        .spawn(move || server.serve(stream));
                }
                continue;
            }
            std::thread::sleep(if listener.is_some() {
                POLL_OPEN
            } else {
                POLL_CLOSED
            });
        }
        self.clients.close_all();
        self.announce(None);
    }

    fn ipc_settings(&self) -> IpcSettings {
        let ipc = lock_or_recover(&self.settings).get("ipc").cloned();
        ipc.and_then(|v| serde_json::from_value(v).ok())
            .unwrap_or_default()
    }

    /// Tells the settings window and outside programs which port is open.
    fn announce(&self, port: Option<u16>) {
        *lock_or_recover(&self.bound_port) = port;
        let dir = self.root.join("cache");
        let temp = dir.join("ipc_endpoint.json.tmp");
        let body =
            json!({"protocol": PROTOCOL_ID, "host": port.map(|_| "127.0.0.1"), "port": port});
        let _ = std::fs::create_dir_all(&dir)
            .and_then(|()| std::fs::write(&temp, body.to_string()))
            .and_then(|()| std::fs::rename(&temp, dir.join("ipc_endpoint.json")));
    }

    fn serve(&self, stream: TcpStream) -> std::io::Result<()> {
        let mut request = http::Request::read(&stream)?;
        let refuse =
            |status, why| http::respond_json(&stream, status, "", &json!({ "error": why }));
        if !["127.0.0.1", "localhost", "[::1]"]
            .iter()
            .any(|host| request.host.starts_with(host))
        {
            return refuse("403 Forbidden", "invalid host");
        }
        match (request.method.as_str(), request.path.as_str()) {
            ("GET", "/events") => {
                http::respond_event_stream(&stream)?;
                drop(request);
                self.add_events_client(stream);
                Ok(())
            }
            ("GET", "/") => http::respond_json(
                &stream,
                "200 OK",
                "Access-Control-Allow-Origin: *\r\n",
                &json!({"protocol": PROTOCOL_ID, "name": "overmax", "events": "/events", "rpc": "/rpc"}),
            ),
            ("POST", "/rpc") => {
                if !request.content_type.starts_with("application/json") {
                    let why = "content-type must be application/json";
                    return refuse("415 Unsupported Media Type", why);
                }
                if !(1..=MAX_RPC_BODY).contains(&request.content_length) {
                    return refuse("400 Bad Request", "invalid body length");
                }
                let (status, answer) = self.answer(&request.body()?);
                http::respond_json(&stream, status, "", &answer)
            }
            _ => refuse("404 Not Found", "not found"),
        }
    }

    fn add_events_client(&self, stream: TcpStream) {
        let snapshot = || {
            let state = lock_or_recover(&self.state);
            state.snapshot.as_ref().map(|s| SseEvent {
                name: "state_snapshot",
                payload: snapshot_json(s),
            })
        };
        let app_version = self.app_version;
        self.clients.add(stream, snapshot, move |event, seq| {
            format_sse_frame(event, seq, app_version)
        });
    }
}

// ─────────────────────────────────────────────────────────────────────────────
// Domain RPC Dispatcher (JSON-RPC 2.0)
// ─────────────────────────────────────────────────────────────────────────────

type RpcResult = Result<Value, (i32, String)>;

impl Server {
    /// HTTP status and JSON-RPC response for one request body.
    fn answer(&self, body: &str) -> (&'static str, Value) {
        let request = serde_json::from_str::<Value>(body);
        let id = request.as_ref().map_or(Value::Null, |r| r["id"].clone());
        let result = match &request {
            Err(_) => Err((-32700, "Parse error".to_string())),
            Ok(request) => match request["method"].as_str() {
                None => Err((-32600, "Invalid Request".to_string())),
                Some(method) => self.call(method, &request["params"]),
            },
        };
        match result {
            Ok(result) => (
                "200 OK",
                json!({"jsonrpc": "2.0", "id": id, "result": result}),
            ),
            Err((code, message)) => (
                "500 Internal Server Error",
                json!({"jsonrpc": "2.0", "id": id, "error": {"code": code, "message": message}}),
            ),
        }
    }

    fn call(&self, method: &str, params: &Value) -> RpcResult {
        let invalid = |what: &str| (-32602, format!("invalid params: {what}"));
        let missing = |what: &str| (-32001, what.to_string());
        match method {
            "list_methods" => Ok(json!({
                "methods": ["get_current_context", "get_recommendations", "get_song_info",
                            "get_recent_plays", "set_overlay_visibility", "list_methods"],
                "protocol": PROTOCOL_ID,
            })),
            "get_current_context" => lock_or_recover(&self.state)
                .snapshot
                .as_ref()
                .map(snapshot_json)
                .ok_or_else(|| missing("no session snapshot available")),
            "get_recommendations" => lock_or_recover(&self.state)
                .recommendations
                .clone()
                .ok_or_else(|| missing("no recommendations available")),
            "get_song_info" => {
                let song_id = params[0]
                    .as_i64()
                    .ok_or_else(|| invalid("song_id (number) required"))?
                    as i32;
                let songs = lock_or_recover(&self.data.varchive_db).clone();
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
                    let shared = lock_or_recover(&self.state);
                    let song = shared.snapshot.as_ref()?.last_stable_context.as_ref()?;
                    Some(song.mode)
                };
                let mode = params[0]
                    .as_str()
                    .and_then(Mode::from_str)
                    .or_else(current)
                    .ok_or_else(|| invalid("mode required (no active session to infer from)"))?;
                let limit = params[1].as_u64().map_or(20, |n| n.clamp(1, 100) as usize);
                let plays: Vec<Value> = self
                    .data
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
                let _ = self
                    .commands
                    .send(IpcCommand::SetOverlayVisibility(visible));
                Ok(Value::Null)
            }
            other => Err((-32601, format!("method not found: {other}"))),
        }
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

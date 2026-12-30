//! IPC 서버 통합 테스트: 실제 소켓으로 SSE 스트림과 JSON-RPC를 확인한다.
//! 규격은 docs/guides/ipc-protocol-guide.md.

use overmax_core::{Difficulty, GameSessionState, Mode, PlayContext, SceneType};
use overmax_data::{RecordDB, RecordManager, VArchiveDB};
use overmax_runtime::ipc_server::{
    spawn_ipc_manager, BoundPortSlot, IpcCommand, IpcDataSources, IpcEvent, IpcPublisher,
    IpcServerHandle, SongMeta,
};
use serde_json::{json, Value};
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::mpsc::{channel, Receiver};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

struct Server {
    root: tempfile::TempDir,
    settings: Arc<Mutex<Value>>,
    songs: Arc<Mutex<Arc<VArchiveDB>>>,
    commands: Receiver<IpcCommand>,
    publisher: IpcPublisher,
    handle: IpcServerHandle,
    bound: BoundPortSlot,
}

impl Server {
    fn start(port: u16) -> Self {
        let root = tempfile::tempdir().unwrap();
        // 지난 실행이 남긴 파일.
        std::fs::create_dir_all(root.path().join("cache")).unwrap();
        std::fs::write(root.path().join("cache/ipc_endpoint.json"), r#"{"port":1}"#).unwrap();
        let mut records = RecordDB::new(root.path().join("record.db"), None);
        assert!(records.initialize());
        let songs = Arc::new(Mutex::new(Arc::new(VArchiveDB::new())));
        let settings = json!({"ipc": {"enabled": true, "port": port}});
        let settings = Arc::new(Mutex::new(settings));
        let (tx, commands) = channel();
        let (publisher, handle, bound) = spawn_ipc_manager(
            root.path().to_path_buf(),
            settings.clone(),
            "test",
            tx,
            IpcDataSources {
                varchive_db: songs.clone(),
                record_manager: Arc::new(RecordManager::new(Arc::new(records))),
            },
        );
        Self {
            root,
            settings,
            songs,
            commands,
            publisher,
            handle,
            bound,
        }
    }

    fn port(&self) -> u16 {
        let mut port = None;
        wait_until("the port is open", || {
            port = *self.bound.lock().unwrap();
            port.is_some()
        });
        port.unwrap()
    }

    fn endpoint_file(&self) -> Value {
        let path = self.root.path().join("cache/ipc_endpoint.json");
        serde_json::from_str(&std::fs::read_to_string(path).unwrap()).unwrap()
    }

    /// 요청 하나를 보내고 상태 줄과 본문을 돌려준다.
    fn request(&self, text: &str) -> (String, String) {
        let mut stream = TcpStream::connect(("127.0.0.1", self.port())).unwrap();
        stream.write_all(text.as_bytes()).unwrap();
        let mut answer = String::new();
        stream.read_to_string(&mut answer).unwrap();
        let (head, body) = answer.split_once("\r\n\r\n").unwrap();
        (head.lines().next().unwrap().into(), body.into())
    }

    fn rpc(&self, method: &str, params: Value) -> Value {
        let body = json!({"jsonrpc": "2.0", "id": 7, "method": method, "params": params});
        let (status, answer) = self.request(&post("application/json", &body.to_string()));
        assert!(status.contains("200"), "{status}");
        let answer: Value = serde_json::from_str(&answer).unwrap();
        assert_eq!(answer["id"], 7);
        answer
    }

    fn events(&self) -> Events {
        let mut stream = TcpStream::connect(("127.0.0.1", self.port())).unwrap();
        let timeout = Some(Duration::from_secs(5));
        stream.set_read_timeout(timeout).unwrap();
        stream
            .write_all(
                b"GET /events HTTP/1.1\r\nHost: 127.0.0.1\r\nAccept: text/event-stream\r\n\r\n",
            )
            .unwrap();
        let mut events = Events(BufReader::new(stream));
        assert!(events.line().contains("200"));
        assert!(events.line().contains("text/event-stream"));
        events
    }

    /// 새로 접속한 SSE와 RPC가 같은 상태를 준다.
    fn assert_snapshot(&self, expected: Value) {
        let first = self.events().next();
        assert_eq!(first["type"], "state_snapshot");
        assert_eq!(first["payload"], expected);
        assert_eq!(
            self.rpc("get_current_context", json!([]))["result"],
            expected
        );
    }
}

struct Events(BufReader<TcpStream>);

impl Events {
    fn line(&mut self) -> String {
        let mut line = String::new();
        assert!(self.0.read_line(&mut line).unwrap() > 0, "closed");
        line
    }

    fn next(&mut self) -> Value {
        loop {
            if let Some(data) = self.line().strip_prefix("data: ") {
                let event: Value = serde_json::from_str(data).unwrap();
                assert_eq!(event["protocol"], "overmax-ipc/1");
                assert_eq!(event["app_version"], "test");
                assert!(event["seq"].is_u64() && event["ts_ms"].is_u64());
                return event;
            }
        }
    }
}

fn post(content_type: &str, body: &str) -> String {
    format!(
        "POST /rpc HTTP/1.1\r\nHost: 127.0.0.1\r\nContent-Type: {content_type}\r\nContent-Length: {}\r\n\r\n{body}",
        body.len()
    )
}

fn wait_until(what: &str, mut done: impl FnMut() -> bool) {
    let start = Instant::now();
    while !done() {
        assert!(start.elapsed() < Duration::from_secs(5), "{what}");
        std::thread::sleep(Duration::from_millis(10));
    }
}

fn stable_state(song_id: i32) -> GameSessionState {
    GameSessionState {
        scene: SceneType::Freestyle,
        context: Some(PlayContext {
            song_id,
            mode: Mode::B5,
            diff: Difficulty::SC,
            rate: 99.25,
            is_max_combo: false,
        }),
        is_stable: true,
        is_fullscreen: false,
    }
}

#[test]
fn endpoint_file_follows_the_open_port() {
    let mut server = Server::start(30197);
    let open = json!({"protocol": "overmax-ipc/1", "host": "127.0.0.1", "port": server.port()});
    let closed = json!({"protocol": "overmax-ipc/1", "host": null, "port": null});
    wait_until("open", || server.endpoint_file() == open);
    server.settings.lock().unwrap()["ipc"]["enabled"] = json!(false);
    wait_until("turned off", || server.endpoint_file() == closed);
    server.settings.lock().unwrap()["ipc"]["enabled"] = json!(true);
    wait_until("turned on again", || server.endpoint_file() == open);
    server.handle.shutdown();
    assert_eq!(server.endpoint_file(), closed);
}

#[test]
fn stays_on_another_port_while_the_wanted_one_is_busy() {
    let busy = TcpListener::bind("127.0.0.1:0").unwrap();
    let wanted = busy.local_addr().unwrap().port();
    let server = Server::start(wanted);
    let port = server.port();
    assert!((30100..=30199).contains(&port), "{port}");
    let mut events = server.events();
    for _ in 0..20 {
        assert_eq!(*server.bound.lock().unwrap(), Some(port));
        server.rpc("list_methods", json!([]));
    }
    server.publisher.publish(IpcEvent::SceneDetected {
        scene: "Freestyle".into(),
    });
    assert_eq!(events.next()["type"], "scene_detected");
}

#[test]
fn turning_off_or_moving_the_port_closes_open_streams() {
    let server = Server::start(30191);
    for (key, value) in [("port", json!(30190)), ("enabled", json!(false))] {
        let old = server.port();
        let mut events = server.events();
        server.settings.lock().unwrap()["ipc"][key] = value;
        let mut rest = String::new();
        events.0.read_to_string(&mut rest).unwrap();
        assert_eq!(rest.matches("event: ").count(), 0, "{rest}");
        wait_until("moved", || *server.bound.lock().unwrap() != Some(old));
        if key == "port" {
            server.port();
        }
    }
}

#[test]
fn snapshot_has_the_current_scene_and_the_last_stable_song() {
    let server = Server::start(30196);
    let unstable = |scene, is_fullscreen| GameSessionState {
        scene,
        is_fullscreen,
        ..GameSessionState::detecting()
    };
    // 플레이 중에 앱을 켜면 곡 없이 장면만 나온다.
    server
        .publisher
        .update_state(&unstable(SceneType::Gameplay, true));
    server.assert_snapshot(
        json!({"scene": "Gameplay", "stable": false, "fullscreen": true, "context": null}),
    );

    server.publisher.update_state(&stable_state(1234));
    let song =
        json!({"song_id": 1234, "mode": "5B", "diff": "SC", "rate": 99.25, "is_max_combo": false});
    for (scene, fullscreen) in [
        (SceneType::Gameplay, true),
        (SceneType::Unknown, false),
        (SceneType::Freestyle, false),
    ] {
        let mut state = unstable(scene, fullscreen);
        if scene == SceneType::Freestyle {
            // 확정되지 않은 곡은 기억한 곡을 바꾸지 않는다.
            state.context = stable_state(9999).context;
        }
        server.publisher.update_state(&state);
        server.assert_snapshot(
            json!({"scene": format!("{scene:?}"), "stable": false, "fullscreen": fullscreen, "context": song}),
        );
    }

    let mut result = stable_state(4321);
    result.scene = SceneType::ResultFreestyle;
    server.publisher.update_state(&result);
    server.assert_snapshot(json!({
        "scene": "ResultFreestyle", "stable": true, "fullscreen": false,
        "context": {"song_id": 4321, "mode": "5B", "diff": "SC", "rate": 99.25, "is_max_combo": false},
    }));
}

#[test]
fn events_arrive_in_order_after_the_snapshot() {
    let server = Server::start(30195);
    server.publisher.update_state(&stable_state(1234));
    let mut events = server.events();
    assert_eq!(events.next()["type"], "state_snapshot");

    let meta = || SongMeta {
        title: Some("Test Song".into()),
        floor_name: None,
    };
    server.publisher.publish(IpcEvent::SceneDetected {
        scene: "Freestyle".into(),
    });
    server.publisher.publish(IpcEvent::SongDetected {
        song_id: 1234,
        mode: "5B".into(),
        diff: "SC".into(),
        rate: 99.25,
        is_max_combo: false,
        meta: meta(),
    });
    server.publisher.publish(IpcEvent::PlayVerified {
        song_id: 1234,
        mode: "5B".into(),
        diff: "SC".into(),
        rate: 99.5,
        is_max_combo: true,
        is_pb: true,
        meta: meta(),
    });
    for (seq, name, payload) in [
        (1, "scene_detected", json!({"scene": "Freestyle"})),
        (
            2,
            "song_detected",
            json!({"song_id": 1234, "mode": "5B", "diff": "SC", "rate": 99.25, "is_max_combo": false, "title": "Test Song"}),
        ),
        (
            3,
            "play_verified",
            json!({"song_id": 1234, "mode": "5B", "diff": "SC", "rate": 99.5, "is_max_combo": true, "is_pb": true, "title": "Test Song"}),
        ),
    ] {
        let event = events.next();
        assert_eq!(
            (&event["seq"], &event["type"], &event["payload"]),
            (&json!(seq), &json!(name), &payload)
        );
    }
}

#[test]
fn rpc_answers_queries_and_forwards_commands() {
    let server = Server::start(30194);
    server.publisher.update_state(&stable_state(1234));
    server
        .publisher
        .update_recommendations(json!({"entries": [], "avg_rate": -1.0}));
    assert_eq!(
        server.rpc("get_recommendations", json!([]))["result"]["entries"],
        json!([])
    );
    // 모드를 주지 않으면 지금 곡의 모드로 찾는다.
    assert_eq!(
        server.rpc("get_recent_plays", json!([null, 5]))["result"]["plays"],
        json!([])
    );

    server.rpc("set_overlay_visibility", json!([false]));
    let IpcCommand::SetOverlayVisibility(visible) = server
        .commands
        .recv_timeout(Duration::from_secs(2))
        .unwrap();
    assert!(!visible);

    // 값이 없거나 틀린 명령은 아무 일도 하지 않는다.
    for params in [
        Value::Null,
        json!([]),
        json!(["yes"]),
        json!({"visible": true}),
    ] {
        let answer = server.rpc("set_overlay_visibility", params);
        assert_eq!(answer["error"]["code"], -32602, "{answer}");
    }
    assert!(server.commands.try_recv().is_err());
    let answer = server.rpc("get_song_info", json!([4294967303i64]));
    assert_eq!(answer["error"]["code"], -32602, "{answer}");

    // 앱이 뒤에서 새 곡 목록을 받으면 서버도 그 목록으로 답한다.
    assert_eq!(
        server.rpc("get_song_info", json!([7]))["error"]["code"],
        -32001
    );
    let path = server.root.path().join("songs.json");
    let songs =
        r#"[{"title":7,"name":"New Song","composer":"A","patterns":{"4B":{"SC":{"level":12}}}}]"#;
    std::fs::write(&path, songs).unwrap();
    let mut updated = VArchiveDB::new();
    updated.load_from_file(&path).unwrap();
    *server.songs.lock().unwrap() = Arc::new(updated);
    let song = server.rpc("get_song_info", json!([7]))["result"].clone();
    assert_eq!(song["title"], "New Song");
    assert_eq!(song["patterns"][0]["mode"], "4B");
    assert_eq!(song["patterns"][0]["diff"], "SC");
}

#[test]
fn waits_for_a_request_that_arrives_in_pieces() {
    let server = Server::start(30192);
    let request = post("application/json", r#"{"id":1,"method":"list_methods"}"#);
    let (head, body) = request.split_at(request.find("\r\n\r\n").unwrap() + 4);
    let mut stream = TcpStream::connect(("127.0.0.1", server.port())).unwrap();
    for part in ["", head, body] {
        stream.write_all(part.as_bytes()).unwrap();
        std::thread::sleep(Duration::from_millis(200));
    }
    let mut answer = String::new();
    stream.read_to_string(&mut answer).unwrap();
    assert!(answer.contains("200 OK"), "{answer}");
}

#[test]
fn requests_from_web_pages_are_refused() {
    let server = Server::start(30193);
    let status = |host| {
        server
            .request(&format!("GET / HTTP/1.1\r\nHost: {host}\r\n\r\n"))
            .0
    };
    for host in [
        "127.0.0.1",
        "127.0.0.1:30193",
        "LOCALHOST:1",
        "[::1]",
        "[::1]:30193",
    ] {
        assert!(status(host).contains("200"), "{host}");
    }
    for host in [
        "",
        "example.com",
        "localhost.example.com",
        "127.0.0.1.example.com:30193",
        "[::1].example.com",
    ] {
        assert!(status(host).contains("403"), "{host}");
    }
    assert!(server.request(&post("text/plain", "{}")).0.contains("415"));
}

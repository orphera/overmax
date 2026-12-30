use super::ipc::MessageStream;
use super::{GameGeometry, GameGeometrySource};
use crate::window_tracker::WindowRect;
use serde_json::Value;
use std::path::{Path, PathBuf};

const MAGIC: &[u8; 6] = b"i3-ipc";
/// Magic, payload length and message type.
const HEADER_BYTES: usize = 14;
const GET_TREE: u32 = 4;
const SUBSCRIBE: u32 = 2;
const WINDOW_EVENT: u32 = 0x8000_0003;
const OUTPUT_EVENT: u32 = 0x8000_0001;

pub(super) struct Sway {
    socket: PathBuf,
    events: MessageStream,
}

impl Sway {
    pub(super) fn connect(socket: &Path) -> Result<Self, String> {
        let mut events = MessageStream::connect(socket, message_len)?;
        let reply = request(&mut events, SUBSCRIBE, br#"["window","output"]"#)?;
        if reply.get("success").and_then(Value::as_bool) != Some(true) {
            return Err("Sway did not accept the event subscription".to_string());
        }
        Ok(Self {
            socket: socket.to_path_buf(),
            events,
        })
    }
}

impl GameGeometrySource for Sway {
    fn wait_for_change(&mut self) -> Result<bool, String> {
        let event = self.events.next_event()?;
        Ok(event.is_none_or(|event| is_geometry_event(message_type(&event))))
    }

    fn game_geometry(&mut self, title: &str) -> Result<Option<GameGeometry>, String> {
        let mut commands = MessageStream::connect(&self.socket, message_len)?;
        let tree = request(&mut commands, GET_TREE, b"")?;
        Ok(parse_tree(title, &tree))
    }
}

fn is_geometry_event(message_type: u32) -> bool {
    matches!(message_type, WINDOW_EVENT | OUTPUT_EVENT)
}

fn request(stream: &mut MessageStream, kind: u32, payload: &[u8]) -> Result<Value, String> {
    let mut message = MAGIC.to_vec();
    message.extend((payload.len() as u32).to_le_bytes());
    message.extend(kind.to_le_bytes());
    message.extend(payload);
    let reply = stream.request(&message)?;
    if message_type(&reply) != kind {
        return Err(format!("unexpected Sway reply {}", message_type(&reply)));
    }
    serde_json::from_slice(&reply[HEADER_BYTES..])
        .map_err(|error| format!("invalid Sway reply: {error}"))
}

fn message_len(bytes: &[u8]) -> Result<Option<usize>, String> {
    if bytes.len() < HEADER_BYTES {
        return Ok(None);
    }
    if !bytes.starts_with(MAGIC) {
        return Err("invalid Sway IPC magic".to_string());
    }
    let len = HEADER_BYTES + header_u32(bytes, 6) as usize;
    Ok((bytes.len() >= len).then_some(len))
}

fn message_type(message: &[u8]) -> u32 {
    header_u32(message, 10)
}

fn header_u32(message: &[u8], at: usize) -> u32 {
    u32::from_le_bytes(message[at..at + 4].try_into().expect("four bytes"))
}
fn parse_tree(title: &str, tree: &Value) -> Option<GameGeometry> {
    let mut matches = Vec::new();
    collect_matches(tree, None, title, &mut matches);
    match matches.as_mut_slice() {
        [geometry] => geometry.take(),
        _ => None,
    }
}

/// Collects every window titled `title`; a hidden or malformed one counts as `None`.
fn collect_matches<'a>(
    node: &'a Value,
    inherited_output: Option<&'a str>,
    title: &str,
    matches: &mut Vec<Option<GameGeometry>>,
) {
    let Some(node_type) = node.get("type").and_then(Value::as_str) else {
        return;
    };
    let output = if node_type == "output" {
        node.get("name")
            .and_then(Value::as_str)
            .filter(|name| !name.is_empty())
    } else {
        inherited_output
    };
    // Floating windows are `floating_con` nodes under a workspace's `floating_nodes`.
    if matches!(node_type, "con" | "floating_con") && matches_title(node, title) {
        // Only windows carry `visible`; Sway already accounts for the workspace and output.
        let visible = node.get("visible").and_then(Value::as_bool) == Some(true);
        let geometry = output.filter(|_| visible).and_then(|output| {
            // `rect` is absolute and includes borders; `window_rect` is the client
            // area relative to the node.
            let rect = node.get("rect")?;
            let content = node.get("window_rect")?;
            let rect = WindowRect {
                left: json_i32(rect.get("x")?)?.checked_add(json_i32(content.get("x")?)?)?,
                top: json_i32(rect.get("y")?)?.checked_add(json_i32(content.get("y")?)?)?,
                width: json_i32(content.get("width")?)?,
                height: json_i32(content.get("height")?)?,
            };
            rect.is_valid().then(|| GameGeometry {
                output: output.to_string(),
                rect,
            })
        });
        matches.push(geometry);
    }

    for key in ["nodes", "floating_nodes"] {
        if let Some(children) = node.get(key).and_then(Value::as_array) {
            for child in children {
                collect_matches(child, output, title, matches);
            }
        }
    }
}

fn matches_title(node: &Value, title: &str) -> bool {
    node.get("name").and_then(Value::as_str) == Some(title)
        || node.get("app_id").and_then(Value::as_str) == Some(title)
        || node
            .get("window_properties")
            .and_then(|properties| properties.get("title"))
            .and_then(Value::as_str)
            == Some(title)
}

fn json_i32(value: &Value) -> Option<i32> {
    i32::try_from(value.as_i64()?).ok()
}

#[cfg(test)]
mod tests {
    use super::{is_geometry_event, parse_tree, OUTPUT_EVENT, WINDOW_EVENT};

    // Shape of the GET_TREE example in sway-ipc(7): workspaces have no `visible`.
    const TREE: &str = r#"{
        "type":"root",
        "nodes":[{
            "type":"output",
            "name":"__i3",
            "nodes":[{"type":"workspace","name":"__i3_scratch","nodes":[]}]
        },{
            "type":"output",
            "name":"DP-1",
            "active":true,
            "nodes":[{
                "type":"workspace",
                "name":"4",
                "nodes":[{
                    "type":"con",
                    "name":"DJMAX RESPECT V",
                    "window":42,
                    "visible":true,
                    "rect":{"x":318,"y":178,"width":1284,"height":724},
                    "window_rect":{"x":2,"y":2,"width":1280,"height":720},
                    "nodes":[]
                }]
            }]
        }]
    }"#;

    fn parse(title: &str, tree: &str) -> Option<super::GameGeometry> {
        parse_tree(title, &serde_json::from_str(tree).unwrap())
    }

    #[test]
    fn parses_visible_window_geometry_and_output() {
        let geometry = parse("DJMAX RESPECT V", TREE).unwrap();
        assert_eq!(geometry.output, "DP-1");
        assert_eq!(geometry.rect.left, 320);
        assert_eq!(geometry.rect.top, 180);
        assert_eq!(geometry.rect.width, 1280);
        assert_eq!(geometry.rect.height, 720);
    }

    #[test]
    fn ignores_missing_hidden_and_ambiguous_windows() {
        assert!(parse("other", TREE).is_none());
        let hidden = TREE.replace("\"visible\":true", "\"visible\":false");
        assert!(parse("DJMAX RESPECT V", &hidden).is_none());
        let duplicate = TREE.replace(
            "\"nodes\":[]",
            "\"nodes\":[{\"type\":\"con\",\"name\":\"DJMAX RESPECT V\",\"visible\":true,\"rect\":{\"x\":0,\"y\":0,\"width\":10,\"height\":10}}]",
        );
        assert!(parse("DJMAX RESPECT V", &duplicate).is_none());
    }

    #[test]
    fn parses_floating_window_client_area() {
        let floating = TREE.replace("\"type\":\"con\"", "\"type\":\"floating_con\"");
        let geometry = parse("DJMAX RESPECT V", &floating).unwrap();
        assert_eq!((geometry.rect.left, geometry.rect.top), (320, 180));
        assert_eq!((geometry.rect.width, geometry.rect.height), (1280, 720));
    }

    #[test]
    fn requires_a_named_output_and_valid_rectangle() {
        let unnamed = TREE.replace("\"name\":\"DP-1\"", "\"name\":\"\"");
        assert!(parse("DJMAX RESPECT V", &unnamed).is_none());
        let invalid_rect = TREE.replace("\"width\":1280", "\"width\":0");
        assert!(parse("DJMAX RESPECT V", &invalid_rect).is_none());
    }

    #[test]
    fn refreshes_geometry_for_window_and_output_events() {
        assert_eq!(OUTPUT_EVENT, 0x8000_0001);
        assert!(is_geometry_event(WINDOW_EVENT));
        assert!(is_geometry_event(OUTPUT_EVENT));
        assert!(!is_geometry_event(0x8000_0006));
    }
}

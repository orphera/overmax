use super::ipc::{line_len, request_json, MessageStream};
use super::{GameGeometry, GameGeometrySource};
use crate::window_tracker::WindowRect;
use serde_json::Value;
use std::collections::HashMap;
use std::path::{Path, PathBuf};

pub(super) struct Niri {
    socket: PathBuf,
    events: MessageStream,
    state: StreamState,
}

impl Niri {
    pub(super) fn connect(socket: &Path) -> Result<Self, String> {
        let mut events = MessageStream::connect(socket, line_len)?;
        let reply = parse_line(&events.request(b"\"EventStream\"\n")?)?;
        if reply.get("Ok").and_then(Value::as_str) != Some("Handled") {
            return Err("Niri did not accept the event stream request".to_string());
        }
        Ok(Self {
            socket: socket.to_path_buf(),
            events,
            state: StreamState::default(),
        })
    }
}

impl GameGeometrySource for Niri {
    fn wait_for_change(&mut self) -> Result<bool, String> {
        match self.events.next_event()? {
            Some(line) => self.state.apply_event(&parse_line(&line)?),
            None => Ok(true),
        }
    }

    fn game_geometry(&mut self, title: &str) -> Result<Option<GameGeometry>, String> {
        let outputs = parse_outputs(&request_json(&self.socket, b"\"Outputs\"\n")?)?;
        Ok(self.state.resolve_update(title, &outputs))
    }
}

fn parse_line(line: &[u8]) -> Result<Value, String> {
    serde_json::from_slice(line).map_err(|error| format!("invalid Niri message: {error}"))
}

struct LastGeometry {
    window: Value,
    output_logical: Value,
    geometry: GameGeometry,
}

#[derive(Default)]
struct StreamState {
    windows: HashMap<u64, Value>,
    workspaces: HashMap<u64, Value>,
    last_geometry: Option<LastGeometry>,
}

impl StreamState {
    fn resolve_update(
        &mut self,
        title: &str,
        outputs: &HashMap<String, Value>,
    ) -> Option<GameGeometry> {
        let mut matching = self.windows.values().filter(|window| {
            window.get("title").and_then(Value::as_str) == Some(title)
                || window.get("app_id").and_then(Value::as_str) == Some(title)
        });
        let window = matching.next().filter(|_| matching.next().is_none());
        let resolved = resolve_geometry(title, self, outputs);
        if let (Some(window), Some(geometry)) = (window, resolved) {
            self.last_geometry = Some(LastGeometry {
                window: window.clone(),
                output_logical: outputs[&geometry.output]["logical"].clone(),
                geometry: geometry.clone(),
            });
            return Some(geometry);
        }

        // niri withdraws both fields during an interactive floating-window move.
        // Retain only this window's last validated geometry in an unchanged work area.
        let retained = window
            .zip(self.last_geometry.as_ref())
            .filter(|(window, last)| {
                let workspace = json_u64(last.window.get("workspace_id"))
                    .and_then(|id| self.workspaces.get(&id));
                window.get("id") == last.window.get("id")
                    && ((window.get("workspace_id") == Some(&Value::Null)
                        && window["layout"].get("tile_pos_in_workspace_view") == Some(&Value::Null))
                        // WorkspaceActiveWindowChanged arrives before the window update.
                        || (window.get("workspace_id") == last.window.get("workspace_id")
                            && window.get("layout") == last.window.get("layout")))
                    && window.get("is_floating").and_then(Value::as_bool) == Some(true)
                    && window.get("is_focused").and_then(Value::as_bool) == Some(true)
                    && window["layout"]["window_size"] == last.window["layout"]["window_size"]
                    && workspace.is_some_and(|workspace| {
                        workspace.get("is_active").and_then(Value::as_bool) == Some(true)
                            && workspace.get("output").and_then(Value::as_str)
                                == Some(last.geometry.output.as_str())
                    })
                    && outputs
                        .get(&last.geometry.output)
                        .and_then(|output| output.get("logical"))
                        == Some(&last.output_logical)
            })
            .map(|(_, last)| last.geometry.clone());
        if retained.is_none() {
            self.last_geometry = None;
        }
        retained
    }

    fn apply_event(&mut self, event: &Value) -> Result<bool, String> {
        let Some(event) = event.as_object() else {
            return Err("Niri event is not a JSON object".to_string());
        };
        if event.len() != 1 {
            return Err("Niri event does not have exactly one variant".to_string());
        }
        let (kind, body) = event.iter().next().expect("one event variant was checked");
        match kind.as_str() {
            "WindowsChanged" => {
                self.windows = indexed_objects(body.get("windows"), "window")?;
                Ok(true)
            }
            "WindowOpenedOrChanged" => {
                let window = body
                    .get("window")
                    .ok_or_else(|| "WindowOpenedOrChanged has no window".to_string())?;
                let id = json_u64(window.get("id"))
                    .ok_or_else(|| "Niri window has no valid id".to_string())?;
                self.windows.insert(id, window.clone());
                Ok(true)
            }
            "WindowFocusChanged" => {
                let focused_id = json_u64(body.get("id"));
                for (id, window) in &mut self.windows {
                    window["is_focused"] = Value::Bool(Some(*id) == focused_id);
                }
                Ok(true)
            }
            "WindowClosed" => {
                let id = json_u64(body.get("id"))
                    .ok_or_else(|| "WindowClosed has no valid id".to_string())?;
                self.windows.remove(&id);
                if self
                    .last_geometry
                    .as_ref()
                    .is_some_and(|last| json_u64(last.window.get("id")) == Some(id))
                {
                    self.last_geometry = None;
                }
                Ok(true)
            }
            "WindowLayoutsChanged" => {
                let changes = body
                    .get("changes")
                    .and_then(Value::as_array)
                    .ok_or_else(|| "WindowLayoutsChanged has no changes array".to_string())?;
                for change in changes {
                    let Some(pair) = change.as_array().filter(|pair| pair.len() == 2) else {
                        return Err("Niri window layout change is not a pair".to_string());
                    };
                    let Some(id) = json_u64(pair.first()) else {
                        return Err("Niri window layout change has an invalid id".to_string());
                    };
                    if let Some(window) = self.windows.get_mut(&id) {
                        window["layout"] = pair[1].clone();
                    }
                }
                Ok(true)
            }
            "WorkspacesChanged" => {
                self.workspaces = indexed_objects(body.get("workspaces"), "workspace")?;
                Ok(true)
            }
            "WorkspaceActivated" => {
                let id = json_u64(body.get("id"))
                    .ok_or_else(|| "WorkspaceActivated has no valid id".to_string())?;
                let focused = body.get("focused").and_then(Value::as_bool) == Some(true);
                let output = self
                    .workspaces
                    .get(&id)
                    .and_then(|workspace| workspace.get("output"))
                    .and_then(Value::as_str)
                    .map(str::to_string);
                for (workspace_id, workspace) in &mut self.workspaces {
                    if focused {
                        workspace["is_focused"] = Value::Bool(false);
                    }
                    if *workspace_id == id {
                        workspace["is_active"] = Value::Bool(true);
                        workspace["is_focused"] = Value::Bool(focused);
                    } else if output.as_deref().is_some_and(|output| {
                        workspace.get("output").and_then(Value::as_str) == Some(output)
                    }) {
                        workspace["is_active"] = Value::Bool(false);
                        workspace["is_focused"] = Value::Bool(false);
                    }
                }
                Ok(true)
            }
            "WorkspaceActiveWindowChanged" => {
                let workspace_id = json_u64(body.get("workspace_id")).ok_or_else(|| {
                    "WorkspaceActiveWindowChanged has no valid workspace id".to_string()
                })?;
                if let Some(workspace) = self.workspaces.get_mut(&workspace_id) {
                    workspace["active_window_id"] =
                        body.get("active_window_id").cloned().unwrap_or(Value::Null);
                }
                Ok(true)
            }
            _ => Ok(false),
        }
    }
}

fn indexed_objects(values: Option<&Value>, kind: &str) -> Result<HashMap<u64, Value>, String> {
    let values = values
        .and_then(Value::as_array)
        .ok_or_else(|| format!("Niri {kind} state is not an array"))?;
    let mut indexed = HashMap::with_capacity(values.len());
    for value in values {
        let id = json_u64(value.get("id")).ok_or_else(|| format!("Niri {kind} has no valid id"))?;
        indexed.insert(id, value.clone());
    }
    Ok(indexed)
}

fn parse_outputs(reply: &Value) -> Result<HashMap<String, Value>, String> {
    Ok(reply
        .get("Ok")
        .and_then(|reply| reply.get("Outputs"))
        .and_then(Value::as_object)
        .ok_or_else(|| "Niri Outputs reply has an unexpected shape".to_string())?
        .iter()
        .map(|(name, output)| (name.clone(), output.clone()))
        .collect())
}

fn resolve_geometry(
    title: &str,
    state: &StreamState,
    outputs: &HashMap<String, Value>,
) -> Option<GameGeometry> {
    let mut matching_windows = state.windows.values().filter(|window| {
        window.get("title").and_then(Value::as_str) == Some(title)
            || window.get("app_id").and_then(Value::as_str) == Some(title)
    });
    let window = matching_windows.next()?;
    if matching_windows.next().is_some() {
        return None;
    }

    let window_id = json_u64(window.get("id"))?;
    let workspace_id = json_u64(window.get("workspace_id"))?;
    let workspace = state.workspaces.get(&workspace_id)?;
    if workspace.get("is_active").and_then(Value::as_bool) != Some(true)
        || json_u64(workspace.get("active_window_id")) != Some(window_id)
    {
        return None;
    }
    let output_name = workspace.get("output")?.as_str()?;
    if output_name.is_empty() {
        return None;
    }

    let output = outputs.get(output_name)?;
    let logical = output.get("logical")?;
    let output_x = json_f64(logical.get("x"))?;
    let output_y = json_f64(logical.get("y"))?;
    let output_width = json_f64(logical.get("width"))?;
    let output_height = json_f64(logical.get("height"))?;
    if output_width <= 0.0 || output_height <= 0.0 {
        return None;
    }

    let layout = window.get("layout")?;
    let tile_position = json_pair_f64(layout.get("tile_pos_in_workspace_view"))?;
    let window_offset = json_pair_f64(layout.get("window_offset_in_tile"))?;
    let (width, height) = json_pair_i32(layout.get("window_size"))?;
    let left = output_x + tile_position.0 + window_offset.0;
    let top = output_y + tile_position.1 + window_offset.1;
    let rect = WindowRect {
        left: round_i32(left)?,
        top: round_i32(top)?,
        width,
        height,
    };
    if !rect.is_valid() {
        return None;
    }

    let rect_right = f64::from(rect.left) + f64::from(rect.width);
    let rect_bottom = f64::from(rect.top) + f64::from(rect.height);
    if rect_right <= output_x
        || rect_bottom <= output_y
        || f64::from(rect.left) >= output_x + output_width
        || f64::from(rect.top) >= output_y + output_height
    {
        return None;
    }

    Some(GameGeometry {
        output: output_name.to_string(),
        rect,
    })
}

fn json_u64(value: Option<&Value>) -> Option<u64> {
    value?.as_u64()
}

fn json_f64(value: Option<&Value>) -> Option<f64> {
    let value = value?.as_f64()?;
    value.is_finite().then_some(value)
}

fn json_pair_f64(value: Option<&Value>) -> Option<(f64, f64)> {
    let values = value?.as_array()?;
    if values.len() != 2 {
        return None;
    }
    Some((json_f64(values.first())?, json_f64(values.get(1))?))
}

fn json_pair_i32(value: Option<&Value>) -> Option<(i32, i32)> {
    let values = value?.as_array()?;
    if values.len() != 2 {
        return None;
    }
    Some((
        i32::try_from(values.first()?.as_i64()?).ok()?,
        i32::try_from(values.get(1)?.as_i64()?).ok()?,
    ))
}

fn round_i32(value: f64) -> Option<i32> {
    if !value.is_finite() {
        return None;
    }
    i32::try_from(value.round() as i64).ok()
}

#[cfg(test)]
mod tests {
    use super::{parse_outputs, resolve_geometry, GameGeometry, StreamState};
    use serde_json::Value;
    use std::collections::HashMap;

    const WINDOW: &str = r#"{
        "id":42,
        "title":"DJMAX RESPECT V",
        "app_id":"steam_app_960170",
        "workspace_id":7,
        "is_focused":true,
        "is_floating":true,
        "layout":{
            "window_size":[1280,720],
            "tile_pos_in_workspace_view":[340.4,100.8],
            "window_offset_in_tile":[1.6,0.8]
        }
    }"#;
    const WORKSPACE: &str = r#"{
        "id":7,
        "output":"DP-1",
        "is_active":true,
        "is_focused":true,
        "active_window_id":42
    }"#;
    const OUTPUT: &str = r#"{
        "name":"DP-1",
        "logical":{"x":-1920,"y":0,"width":1536,"height":864,"scale":1.25,"transform":"Normal"}
    }"#;
    fn fixture() -> (StreamState, HashMap<String, Value>) {
        let window: Value = serde_json::from_str(WINDOW).unwrap();
        let workspace: Value = serde_json::from_str(WORKSPACE).unwrap();
        let output: Value = serde_json::from_str(OUTPUT).unwrap();
        let mut state = StreamState::default();
        state.windows.insert(42, window);
        state.workspaces.insert(7, workspace);
        (state, HashMap::from([("DP-1".to_string(), output)]))
    }

    fn resolve(state: &mut StreamState, outputs: &HashMap<String, Value>) -> Option<GameGeometry> {
        let reply = serde_json::json!({"Ok":{"Outputs":outputs}});
        state.resolve_update("DJMAX RESPECT V", &parse_outputs(&reply).unwrap())
    }

    fn begin_drag(state: &mut StreamState) {
        let mut window = state.windows[&42].clone();
        window["workspace_id"] = Value::Null;
        window["layout"]["tile_pos_in_workspace_view"] = Value::Null;
        state
            .apply_event(&serde_json::json!({
                "WindowOpenedOrChanged":{"window":window}
            }))
            .unwrap();
    }

    #[test]
    fn retains_geometry_during_drag_and_updates_on_drop() {
        let (mut state, outputs) = fixture();
        let before = resolve(&mut state, &outputs).unwrap();
        // niri 26.04 emits this before withdrawing the dragged window's workspace/layout.
        state
            .apply_event(&serde_json::json!({
                "WorkspaceActiveWindowChanged":{"workspace_id":7,"active_window_id":99}
            }))
            .unwrap();
        assert_eq!(resolve(&mut state, &outputs), Some(before.clone()));
        begin_drag(&mut state);
        for _ in 0..2 {
            assert_eq!(
                resolve(&mut state, &outputs),
                Some(before.clone()),
                "drag must retain the published position instead of falling back to (40, 40)"
            );
        }
        state
            .apply_event(&serde_json::json!({
                "WorkspaceActiveWindowChanged":{"workspace_id":7,"active_window_id":42}
            }))
            .unwrap();
        assert_eq!(resolve(&mut state, &outputs), Some(before));
        let window = state.windows.get_mut(&42).unwrap();
        window["workspace_id"] = Value::from(7);
        window["layout"]["tile_pos_in_workspace_view"] = serde_json::json!([500.0, 200.0]);
        let after = resolve(&mut state, &outputs).unwrap();
        assert_eq!(after.rect.left, -1418);
        assert_eq!(after.rect.top, 201);
    }

    #[test]
    fn drag_without_previous_valid_geometry_stays_unavailable() {
        let (mut state, outputs) = fixture();
        begin_drag(&mut state);
        assert!(resolve(&mut state, &outputs).is_none());
    }

    #[test]
    fn invalid_drag_context_clears_geometry_instead_of_retaining_stale_position() {
        for case in [
            "closed",
            "duplicate",
            "replacement",
            "tiled",
            "unfocused",
            "inactive",
            "focus_event",
            "output_removed",
            "output_moved",
            "scale_changed",
            "resized",
            "missing_workspace_field",
            "missing_position_field",
            "close_reopen",
        ] {
            let (mut state, mut outputs) = fixture();
            assert!(resolve(&mut state, &outputs).is_some());
            begin_drag(&mut state);
            match case {
                "closed" => {
                    state
                        .apply_event(&serde_json::json!({"WindowClosed":{"id":42}}))
                        .unwrap();
                }
                "duplicate" => {
                    state.windows.insert(43, state.windows[&42].clone());
                }
                "replacement" => {
                    state.windows.get_mut(&42).unwrap()["id"] = Value::from(43);
                }
                "tiled" => {
                    state.windows.get_mut(&42).unwrap()["is_floating"] = Value::Bool(false);
                }
                "unfocused" => {
                    state.windows.get_mut(&42).unwrap()["is_focused"] = Value::Bool(false);
                }
                "inactive" => {
                    state.workspaces.get_mut(&7).unwrap()["is_active"] = Value::Bool(false);
                }
                "focus_event" => {
                    state
                        .apply_event(&serde_json::json!({"WindowFocusChanged":{"id":99}}))
                        .unwrap();
                }
                "output_removed" => {
                    outputs.clear();
                }
                "output_moved" => {
                    outputs.get_mut("DP-1").unwrap()["logical"]["x"] = Value::from(0);
                }
                "scale_changed" => {
                    outputs.get_mut("DP-1").unwrap()["logical"]["scale"] = Value::from(2.0);
                }
                "resized" => {
                    state.windows.get_mut(&42).unwrap()["layout"]["window_size"] =
                        serde_json::json!([640, 480]);
                }
                "missing_workspace_field" => {
                    state
                        .windows
                        .get_mut(&42)
                        .unwrap()
                        .as_object_mut()
                        .unwrap()
                        .remove("workspace_id");
                }
                "missing_position_field" => {
                    state.windows.get_mut(&42).unwrap()["layout"]
                        .as_object_mut()
                        .unwrap()
                        .remove("tile_pos_in_workspace_view");
                }
                "close_reopen" => {
                    let window = state.windows[&42].clone();
                    state
                        .apply_event(&serde_json::json!({"WindowClosed":{"id":42}}))
                        .unwrap();
                    state
                        .apply_event(
                            &serde_json::json!({"WindowOpenedOrChanged":{"window":window}}),
                        )
                        .unwrap();
                }
                _ => unreachable!(),
            }
            assert!(
                resolve(&mut state, &outputs).is_none(),
                "must clear stale geometry: {case}"
            );
            assert!(
                state.last_geometry.is_none(),
                "must invalidate retained history: {case}"
            );
        }
    }

    #[test]
    fn resolves_active_window_from_output_and_workspace_logical_coordinates() {
        let (state, outputs) = fixture();
        let geometry = resolve_geometry("DJMAX RESPECT V", &state, &outputs).unwrap();
        assert_eq!(geometry.output, "DP-1");
        assert_eq!(geometry.rect.left, -1578);
        assert_eq!(geometry.rect.top, 102);
        assert_eq!(geometry.rect.width, 1280);
        assert_eq!(geometry.rect.height, 720);
    }

    #[test]
    fn keeps_manual_placement_for_hidden_ambiguous_or_unmapped_windows() {
        let (mut state, outputs) = fixture();
        state.workspaces.get_mut(&7).unwrap()["is_active"] = Value::Bool(false);
        assert!(resolve_geometry("DJMAX RESPECT V", &state, &outputs).is_none());

        let (mut state, outputs) = fixture();
        state.windows.insert(
            43,
            serde_json::from_str(&WINDOW.replace("42", "43")).unwrap(),
        );
        assert!(resolve_geometry("DJMAX RESPECT V", &state, &outputs).is_none());

        let (mut state, outputs) = fixture();
        state.workspaces.get_mut(&7).unwrap()["active_window_id"] = Value::from(41);
        assert!(resolve_geometry("DJMAX RESPECT V", &state, &outputs).is_none());
    }

    #[test]
    fn rejects_unmapped_outputs_and_invalid_coordinates() {
        for case in [
            "empty_output",
            "other_output",
            "removed_output",
            "missing_position",
            "invalid_position",
            "overflow",
            "zero_size",
            "zero_output",
            "off_output",
        ] {
            let (mut state, mut outputs) = fixture();
            match case {
                "empty_output" => state.workspaces.get_mut(&7).unwrap()["output"] = Value::from(""),
                "other_output" => {
                    state.workspaces.get_mut(&7).unwrap()["output"] = Value::from("DP-2")
                }
                "removed_output" => outputs.clear(),
                "missing_position" => {
                    state.windows.get_mut(&42).unwrap()["layout"]["tile_pos_in_workspace_view"] =
                        Value::Null
                }
                "invalid_position" => {
                    state.windows.get_mut(&42).unwrap()["layout"]["tile_pos_in_workspace_view"] =
                        serde_json::json!(["invalid", 0])
                }
                "overflow" => {
                    state.windows.get_mut(&42).unwrap()["layout"]["tile_pos_in_workspace_view"] =
                        serde_json::json!([1e20, 0])
                }
                "zero_size" => {
                    state.windows.get_mut(&42).unwrap()["layout"]["window_size"] =
                        serde_json::json!([0, 720])
                }
                "zero_output" => {
                    outputs.get_mut("DP-1").unwrap()["logical"]["width"] = Value::from(0)
                }
                "off_output" => {
                    state.windows.get_mut(&42).unwrap()["layout"]["tile_pos_in_workspace_view"] =
                        serde_json::json!([5000, 0])
                }
                _ => unreachable!(),
            }
            assert!(
                resolve_geometry("DJMAX RESPECT V", &state, &outputs).is_none(),
                "{case}"
            );
        }
    }

    #[test]
    fn applies_layout_updates_and_window_removal_events() {
        let mut state = StreamState::default();
        state
            .windows
            .insert(42, serde_json::from_str(WINDOW).unwrap());

        let changed: Value = serde_json::from_str(
            r#"{"WindowLayoutsChanged":{"changes":[[42,{
                "window_size":[1000,700],
                "tile_pos_in_workspace_view":[200.0,100.0],
                "window_offset_in_tile":[0.0,0.0]
            }]]}}"#,
        )
        .unwrap();
        assert!(state.apply_event(&changed).unwrap());
        assert_eq!(state.windows[&42]["layout"]["window_size"][0], 1000);

        let closed: Value = serde_json::from_str(r#"{"WindowClosed":{"id":42}}"#).unwrap();
        assert!(state.apply_event(&closed).unwrap());
        assert!(!state.windows.contains_key(&42));
    }
}

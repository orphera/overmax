use super::ipc::{line_len, request_json, MessageStream};
use super::{GameGeometry, GameGeometrySource};
use crate::window_tracker::WindowRect;
use std::path::{Path, PathBuf};

pub(super) struct Hyprland {
    commands: PathBuf,
    events: MessageStream,
}

impl Hyprland {
    pub(super) fn connect(instance_dir: &Path) -> Result<Self, String> {
        Ok(Self {
            commands: instance_dir.join(".socket.sock"),
            events: MessageStream::connect(&instance_dir.join(".socket2.sock"), line_len)?,
        })
    }
}

impl GameGeometrySource for Hyprland {
    fn wait_for_change(&mut self) -> Result<bool, String> {
        let event = self.events.next_event()?;
        Ok(event.is_none_or(|line| relevant_event(&line)))
    }

    fn game_geometry(&mut self, title: &str) -> Result<Option<GameGeometry>, String> {
        let clients = request_json(&self.commands, b"j/clients")?;
        let monitors = request_json(&self.commands, b"j/monitors")?;
        parse_geometry(title, &clients, &monitors)
    }
}
/// Hyprland sends most events twice, as `name` and `namev2`; the first is enough.
fn relevant_event(line: &[u8]) -> bool {
    let name = line.split(|byte| *byte == b'>').next();
    matches!(
        name.and_then(|name| std::str::from_utf8(name).ok()),
        Some(
            "activewindow"
                | "openwindow"
                | "closewindow"
                | "movewindow"
                | "workspace"
                | "focusedmon"
                | "fullscreen"
                | "windowtitle"
                | "changefloatingmode"
                | "configreloaded"
                | "monitoradded"
                | "monitorremoved"
        )
    )
}

fn parse_geometry(
    title: &str,
    clients: &serde_json::Value,
    monitors: &serde_json::Value,
) -> Result<Option<GameGeometry>, String> {
    let clients = clients
        .as_array()
        .ok_or_else(|| "clients response is not an array".to_string())?;
    let monitors = monitors
        .as_array()
        .ok_or_else(|| "monitors response is not an array".to_string())?;

    let mut matches = clients
        .iter()
        .filter(|client| client.get("title").and_then(serde_json::Value::as_str) == Some(title));
    let Some(client) = matches.next() else {
        return Ok(None);
    };
    if matches.next().is_some() {
        return Ok(None);
    }

    let Some(workspace_id) = client
        .get("workspace")
        .and_then(|workspace| workspace.get("id"))
        .and_then(serde_json::Value::as_i64)
    else {
        return Ok(None);
    };
    let Some(monitor_id) = client.get("monitor").and_then(serde_json::Value::as_i64) else {
        return Ok(None);
    };
    let mut matching_monitors = monitors.iter().filter(|monitor| {
        monitor.get("id").and_then(serde_json::Value::as_i64) == Some(monitor_id)
    });
    let Some(monitor) = matching_monitors.next() else {
        return Ok(None);
    };
    if matching_monitors.next().is_some()
        || monitor
            .get("activeWorkspace")
            .and_then(|workspace| workspace.get("id"))
            .and_then(serde_json::Value::as_i64)
            != Some(workspace_id)
    {
        return Ok(None);
    }
    let Some(output) = monitor.get("name").and_then(serde_json::Value::as_str) else {
        return Ok(None);
    };
    let Some((left, top)) = pair_i32(client.get("at")) else {
        return Ok(None);
    };
    let Some((width, height)) = pair_i32(client.get("size")) else {
        return Ok(None);
    };
    let rect = WindowRect {
        left,
        top,
        width,
        height,
    };
    if output.is_empty() || !rect.is_valid() {
        return Ok(None);
    }
    Ok(Some(GameGeometry {
        output: output.to_string(),
        rect,
    }))
}

fn pair_i32(value: Option<&serde_json::Value>) -> Option<(i32, i32)> {
    let values = value?.as_array()?;
    if values.len() != 2 {
        return None;
    }
    Some((
        i32::try_from(values[0].as_i64()?).ok()?,
        i32::try_from(values[1].as_i64()?).ok()?,
    ))
}

#[cfg(test)]
mod tests {
    use super::{parse_geometry, relevant_event};
    use serde_json::Value;

    const CLIENTS: &str = r#"[{
        "title":"DJMAX RESPECT V",
        "at":[320,180],
        "size":[1280,720],
        "monitor":1,
        "workspace":{"id":4}
    }]"#;
    const MONITORS: &str = r#"[{
        "id":1,
        "name":"DP-1",
        "activeWorkspace":{"id":4}
    }]"#;

    fn parse(title: &str, clients: &str, monitors: &str) -> Option<super::GameGeometry> {
        let clients: Value = serde_json::from_str(clients).unwrap();
        let monitors: Value = serde_json::from_str(monitors).unwrap();
        parse_geometry(title, &clients, &monitors).unwrap()
    }

    #[test]
    fn parses_visible_client_geometry_and_output() {
        let geometry = parse("DJMAX RESPECT V", CLIENTS, MONITORS).unwrap();
        assert_eq!(geometry.output, "DP-1");
        assert_eq!(geometry.rect.left, 320);
        assert_eq!(geometry.rect.top, 180);
        assert_eq!(geometry.rect.width, 1280);
        assert_eq!(geometry.rect.height, 720);
    }

    #[test]
    fn ignores_missing_ambiguous_and_inactive_clients() {
        assert!(parse("other", CLIENTS, MONITORS).is_none());
        let duplicate = CLIENTS.replace("}]", "},{\"title\":\"DJMAX RESPECT V\"}]");
        assert!(parse("DJMAX RESPECT V", &duplicate, MONITORS).is_none());
        let inactive = MONITORS.replace("\"id\":4", "\"id\":3");
        assert!(parse("DJMAX RESPECT V", CLIENTS, &inactive).is_none());
    }

    #[test]
    fn ignores_unrelated_events() {
        assert!(relevant_event(b"movewindow>>0x123,workspace"));
        assert!(relevant_event(b"closewindow>>0x123"));
        assert!(relevant_event(b"monitoradded>>DP-2"));
        assert!(relevant_event(b"monitorremoved>>DP-2"));
        assert!(!relevant_event(b"windowtitlev2>>0x123,title"));
        assert!(!relevant_event(b"mouseaxis>>vertical"));
        assert!(relevant_event(b"windowtitle>>\xff\n"));
    }
}

//! Compositor-coordinate game window geometry sources.
//!
//! Wayland gives clients no global window coordinates, so per-compositor IPC adapters
//! publish the game window rect here. Contract: docs/plans/2026-10-28-linux-window-geometry-sources.md

use crate::window_tracker::WindowRect;
use std::ffi::OsString;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};

mod hyprland;
mod niri;
mod sway;

fn publish_geometry(
    sink: &SharedGameGeometry,
    geometry: Option<GameGeometry>,
    on_change: &GeometryChangedCallback,
) {
    {
        let mut current = sink.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
        if *current == geometry {
            return;
        }
        *current = geometry;
    }
    on_change();
}

/// Game window geometry in the compositor's global logical coordinate space.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct GameGeometry {
    /// `wl_output` name the window is on; the overlay ignores geometry for other outputs.
    pub output: String,
    pub rect: WindowRect,
}

/// Written by a source thread, read by the overlay. `None` means "unknown": sources must
/// clear it on lost tracking, ambiguous matches, hidden workspaces or IPC disconnects.
pub type SharedGameGeometry = Arc<Mutex<Option<GameGeometry>>>;
pub type GeometryChangedCallback = Arc<dyn Fn() + Send + Sync>;

trait GameGeometrySource: Send {
    /// Starts publishing geometry for `title`; call `on_change` after a changed value is
    /// published and the slot lock has been released.
    fn start(
        self: Box<Self>,
        title: &str,
        sink: SharedGameGeometry,
        on_change: GeometryChangedCallback,
    ) -> Result<(), String>;
}

/// The compositor of this session and where its IPC listens.
#[derive(Debug, Eq, PartialEq)]
enum Compositor {
    /// Directory holding both Hyprland sockets.
    Hyprland(PathBuf),
    Sway(PathBuf),
    Niri(PathBuf),
}

/// Reads the environment variables compositors set for their sessions. `None` when none
/// of them has a position IPC: the overlay then keeps its manual placement.
fn detect(var: impl Fn(&str) -> Option<OsString>) -> Result<Option<Compositor>, String> {
    let var = |name| var(name).filter(|value| !value.is_empty());
    match (
        var("HYPRLAND_INSTANCE_SIGNATURE"),
        var("SWAYSOCK"),
        var("NIRI_SOCKET"),
    ) {
        (None, None, None) => Ok(None),
        (Some(signature), None, None) => {
            let runtime_dir = var("XDG_RUNTIME_DIR")
                .ok_or_else(|| "XDG_RUNTIME_DIR is required for Hyprland IPC".to_string())?;
            let dir = PathBuf::from(runtime_dir).join("hypr").join(signature);
            Ok(Some(Compositor::Hyprland(dir)))
        }
        (None, Some(socket), None) => Ok(Some(Compositor::Sway(socket.into()))),
        (None, None, Some(socket)) => Ok(Some(Compositor::Niri(socket.into()))),
        _ => Err("multiple compositor IPC variables are set; keeping manual placement".to_string()),
    }
}

/// Starts following the window titled `title` and returns the slot its position goes to.
/// The slot stays empty when the session has no usable position IPC. `on_change` runs
/// after a changed value is published and the slot is unlocked.
pub fn spawn_game_geometry_source(
    title: &str,
    on_change: GeometryChangedCallback,
) -> (SharedGameGeometry, Result<(), String>) {
    let sink: SharedGameGeometry = Arc::new(Mutex::new(None));
    let started = detect(|name| std::env::var_os(name)).and_then(|compositor| {
        let source: Box<dyn GameGeometrySource> = match compositor {
            None => return Ok(()),
            Some(Compositor::Hyprland(dir)) => Box::new(hyprland::HyprlandGeometrySource::new(dir)),
            Some(Compositor::Sway(socket)) => Box::new(sway::SwayGeometrySource::new(socket)),
            Some(Compositor::Niri(socket)) => Box::new(niri::NiriGeometrySource::new(socket)),
        };
        source.start(title, sink.clone(), on_change)
    });
    (sink, started)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicUsize, Ordering};

    #[test]
    fn compositor_is_detected_only_when_unambiguous() {
        let detect = |set: &[&str]| {
            detect(|name| {
                let value = if set.contains(&name) { "ipc" } else { "" };
                Some(value.into())
            })
        };
        assert_eq!(detect(&[]), Ok(None));
        assert_eq!(
            detect(&["HYPRLAND_INSTANCE_SIGNATURE", "XDG_RUNTIME_DIR"]),
            Ok(Some(Compositor::Hyprland(
                PathBuf::from("ipc").join("hypr").join("ipc")
            )))
        );
        assert!(detect(&["HYPRLAND_INSTANCE_SIGNATURE"]).is_err());
        assert_eq!(
            detect(&["SWAYSOCK"]),
            Ok(Some(Compositor::Sway("ipc".into())))
        );
        assert_eq!(
            detect(&["NIRI_SOCKET"]),
            Ok(Some(Compositor::Niri("ipc".into())))
        );
        assert!(detect(&["SWAYSOCK", "NIRI_SOCKET"]).is_err());
        assert!(detect(&["HYPRLAND_INSTANCE_SIGNATURE", "SWAYSOCK", "XDG_RUNTIME_DIR"]).is_err());
    }

    #[test]
    fn geometry_updates_notify_only_after_changed_values_are_published() {
        let sink: SharedGameGeometry = Arc::new(Mutex::new(None));
        let callback_sink = sink.clone();
        let notifications = Arc::new(AtomicUsize::new(0));
        let callback_notifications = notifications.clone();
        let on_change: GeometryChangedCallback = Arc::new(move || {
            assert!(callback_sink.try_lock().is_ok());
            callback_notifications.fetch_add(1, Ordering::Relaxed);
        });
        let geometry = GameGeometry {
            output: "DP-1".to_string(),
            rect: WindowRect {
                left: 10,
                top: 20,
                width: 1280,
                height: 720,
            },
        };

        publish_geometry(&sink, Some(geometry.clone()), &on_change);
        publish_geometry(&sink, Some(geometry.clone()), &on_change);
        assert_eq!(notifications.load(Ordering::Relaxed), 1);

        let changed = GameGeometry {
            rect: WindowRect {
                left: 30,
                ..geometry.rect
            },
            ..geometry
        };
        publish_geometry(&sink, Some(changed), &on_change);
        assert_eq!(notifications.load(Ordering::Relaxed), 2);

        publish_geometry(&sink, None, &on_change);
        assert_eq!(notifications.load(Ordering::Relaxed), 3);
        assert!(sink.lock().unwrap().is_none());
    }
}

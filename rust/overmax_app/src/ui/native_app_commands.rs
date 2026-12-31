use eframe::egui;
use std::sync::atomic::{AtomicBool, Ordering};

use crate::ui::debug_ui;
use crate::ui::native_app::NativeApp;
use crate::ui::native_app_viewports::{vp_debug, vp_settings, vp_sync, vp_upload_history};
use crate::ui::ui_command::UiCommand;

impl NativeApp {
    pub(crate) fn drain_ui_commands(&mut self, ctx: &egui::Context) -> bool {
        let mut handled = false;
        while let Ok(command) = self.ui_cmd_rx.try_recv() {
            self.handle_ui_command(ctx, command);
            handled = true;
        }
        handled
    }

    pub(crate) fn drain_ipc_commands(&mut self) -> bool {
        let mut handled = false;
        while let Ok(command) = self.ipc_cmd_rx.try_recv() {
            self.handle_ipc_command(command);
            handled = true;
        }
        handled
    }

    pub(crate) fn handle_ipc_command(&mut self, command: crate::system::ipc_server::IpcCommand) {
        match command {
            crate::system::ipc_server::IpcCommand::SetOverlayVisibility(visible) => {
                self.overlay_visible_override = Some(visible);
                debug_ui::push_log(
                    &self.debug_state.log_lines,
                    self.max_log_lines(),
                    format!("[IPC] overlay visibility set to {visible}"),
                );
            }
        }
    }

    pub(crate) fn handle_ui_command(&mut self, ctx: &egui::Context, command: UiCommand) {
        match command {
            UiCommand::OpenSettings => {
                self.open_window(ctx, &self.ui_state.settings_open, vp_settings(), "settings");
            }
            UiCommand::OpenDebug => {
                self.open_window(ctx, &self.ui_state.debug_open, vp_debug(), "debug");
            }
            UiCommand::OpenSync => {
                self.open_window(ctx, &self.ui_state.sync_open, vp_sync(), "sync");
            }
            UiCommand::OpenUploadHistory => self.open_window(
                ctx,
                &self.ui_state.upload_history_open,
                vp_upload_history(),
                "upload history",
            ),
            UiCommand::Exit => self.exit_requested.store(true, Ordering::Relaxed),
            UiCommand::UploadCurrentPattern => self.upload_current_pattern(ctx.clone()),
            UiCommand::SettingsSaved => self.refresh_overlay_data(),
            UiCommand::ScanRecords => {
                *overmax_core::lock_or_recover(&self.sync_state.status) =
                    crate::t!("status-scanning").to_string();
                self.spawn_scan(ctx.clone());
            }
            UiCommand::UploadRecord(key) => {
                if let Some(candidate) = self.sync_candidate(&key) {
                    self.spawn_upload(candidate, false, ctx.clone());
                }
            }
            UiCommand::DeleteRecord(key) => {
                if let Some(candidate) = self.sync_candidate(&key) {
                    self.delete_record(&candidate, ctx);
                }
            }
            UiCommand::FetchRecords { v_id } => self.spawn_fetch(v_id, ctx.clone()),
            UiCommand::SetOverlayPosition { x, y } => {
                self.save_overlay_position(x, y, None);
            }
            UiCommand::SetOverlayPositionAndManualSnap { x, y } => {
                self.save_overlay_position(x, y, Some("manual"));
            }
        }
    }

    fn save_overlay_position(&self, x: i32, y: i32, snap: Option<&str>) {
        let message = match self.settings.set_overlay_position(x, y, snap) {
            Ok(()) if snap == Some("manual") => {
                format!("[Overlay] manual position saved: ({x},{y})")
            }
            Ok(()) => format!("[Overlay] position saved: ({x},{y})"),
            Err(error) => format!("[Overlay] position save failed: {error}"),
        };
        debug_ui::push_log(&self.debug_state.log_lines, self.max_log_lines(), message);
    }

    /// 창을 연다. 이미 열려 있으면 앞으로 가져온다.
    fn open_window(
        &self,
        ctx: &egui::Context,
        open: &AtomicBool,
        id: egui::ViewportId,
        name: &str,
    ) {
        if open.swap(true, Ordering::Relaxed) {
            ctx.send_viewport_cmd_to(id, egui::ViewportCommand::Focus);
            return;
        }
        debug_ui::push_log(
            &self.debug_state.log_lines,
            self.max_log_lines(),
            format!("[UI] open {name}"),
        );
    }
}

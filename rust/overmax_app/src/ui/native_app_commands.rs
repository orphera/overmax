use std::sync::atomic::Ordering;

use crate::ui::debug_ui;
use crate::ui::native_app::NativeApp;
use crate::ui::ui_command::UiCommand;

impl NativeApp {
    pub(crate) fn drain_ui_commands(&mut self) -> bool {
        let mut handled = false;
        while let Ok(command) = self.ui_cmd_rx.try_recv() {
            self.handle_ui_command(command);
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

    pub(crate) fn handle_ui_command(&self, command: UiCommand) {
        match command {
            UiCommand::OpenSettings => self.open_settings(),
            UiCommand::OpenDebug => self.open_debug(),
            UiCommand::OpenSync => self.open_sync(),
            UiCommand::OpenUploadHistory => self.open_upload_history(),
            UiCommand::Exit => self.exit_requested.store(true, Ordering::Relaxed),
            UiCommand::UploadCurrentPattern => {
                if let Ok(holder) = self.ctx_holder.lock() {
                    if let Some(ctx) = holder.as_ref() {
                        self.upload_current_pattern(ctx.clone());
                    }
                }
            }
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

    fn open_settings(&self) {
        if self.ui_state.settings_open.load(Ordering::Relaxed) {
            if let Ok(guard) = self.ctx_holder.lock() {
                if let Some(ctx) = guard.as_ref() {
                    ctx.send_viewport_cmd_to(
                        crate::ui::native_app_viewports::vp_settings(),
                        eframe::egui::ViewportCommand::Focus,
                    );
                }
            }
            return;
        }
        self.ui_state.settings_open.store(true, Ordering::Relaxed);
        debug_ui::push_log(
            &self.debug_state.log_lines,
            self.max_log_lines(),
            "[UI] open settings",
        );
    }

    fn open_debug(&self) {
        if self.ui_state.debug_open.load(Ordering::Relaxed) {
            if let Ok(guard) = self.ctx_holder.lock() {
                if let Some(ctx) = guard.as_ref() {
                    ctx.send_viewport_cmd_to(
                        crate::ui::native_app_viewports::vp_debug(),
                        eframe::egui::ViewportCommand::Focus,
                    );
                }
            }
            return;
        }
        self.ui_state.debug_open.store(true, Ordering::Relaxed);
        debug_ui::push_log(
            &self.debug_state.log_lines,
            self.max_log_lines(),
            "[UI] open debug",
        );
    }

    fn open_upload_history(&self) {
        if self.ui_state.upload_history_open.load(Ordering::Relaxed) {
            if let Ok(guard) = self.ctx_holder.lock() {
                if let Some(ctx) = guard.as_ref() {
                    ctx.send_viewport_cmd_to(
                        crate::ui::native_app_viewports::vp_upload_history(),
                        eframe::egui::ViewportCommand::Focus,
                    );
                }
            }
            return;
        }
        self.ui_state
            .upload_history_open
            .store(true, Ordering::Relaxed);
    }

    fn open_sync(&self) {
        if self.ui_state.sync_open.load(Ordering::Relaxed) {
            if let Ok(guard) = self.ctx_holder.lock() {
                if let Some(ctx) = guard.as_ref() {
                    ctx.send_viewport_cmd_to(
                        crate::ui::native_app_viewports::vp_sync(),
                        eframe::egui::ViewportCommand::Focus,
                    );
                }
            }
            return;
        }
        self.ui_state.sync_open.store(true, Ordering::Relaxed);
        debug_ui::push_log(
            &self.debug_state.log_lines,
            self.max_log_lines(),
            "[UI] open sync",
        );
    }
}

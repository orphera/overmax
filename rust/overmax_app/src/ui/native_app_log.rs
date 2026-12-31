use crate::ui::debug_ui;
use crate::ui::native_app::NativeApp;
use eframe::egui;

impl NativeApp {
    pub(crate) fn start_log_pump(&mut self, ctx: &egui::Context) {
        let Some(rx) = self.log_rx.take() else {
            return;
        };
        let lines = self.debug_state.log_lines.clone();
        let ctx = ctx.clone();
        let max = self.max_log_lines();
        std::thread::spawn(move || {
            while let Ok(msg) = rx.recv() {
                debug_ui::push_log(&lines, max, msg);
                while let Ok(msg) = rx.try_recv() {
                    debug_ui::push_log(&lines, max, msg);
                }
                ctx.request_repaint();
            }
        });
    }
}

//! Windows overlay host: egui viewport geometry, topmost/active-state handling
//! and the in-process overlay panel for `NativeApp`.

use eframe::egui;

use crate::ui::debug_ui;
use crate::ui::native_app::NativeApp;
use crate::ui::native_app_viewports::{read_overlay_settings, OverlaySettingsSnapshot};
use crate::ui::overlay_ui;
use overmax_frame::WindowRect;
use windows_sys::Win32::Foundation::HWND;

/// 모서리에 고정할 때 게임 가장자리와의 거리
const SNAP_MARGIN: f32 = 16.0;

/// 모서리에 고정한 창의 왼쪽 위 점. 수동 배치면 `None`이다.
fn snap_origin(
    snap: &str,
    game: WindowRect,
    (width, height): (i32, i32),
    margin: i32,
) -> Option<(i32, i32)> {
    let left = game.left + margin;
    let top = game.top + margin;
    let right = game.left + game.width - width - margin;
    let bottom = game.top + game.height - height - margin;
    match snap {
        "manual" => None,
        "top_left" => Some((left, top)),
        "top_right" => Some((right, top)),
        "bottom_left" => Some((left, bottom)),
        _ => Some((right, bottom)),
    }
}

impl NativeApp {
    pub(crate) fn render_windows_overlay(&mut self, ui: &mut egui::Ui) {
        let ovs = read_overlay_settings(&self.settings.merged);
        let overlay_on = self.overlay_on(ovs.always_visible);
        let mut force_topmost = false;
        if self.state_tracker.prev_overlay_on.update(overlay_on) {
            debug_ui::push_log(
                &self.debug_state.log_lines,
                self.max_log_lines(),
                format!("[Overlay] ON={overlay_on} (Conf: {:.2})", self.confidence),
            );
            force_topmost = overlay_on;
        }

        if overlay_on {
            self.render_overlay_panel(ui, &ovs, &mut force_topmost);
        }
        // Windows 전용: 오버레이 창 가시성 및 최상위 권한 적용 (게임 미실행 시 숨김 처리하여 까만 뷰포트 노출 차단)
        let is_active = self.determine_active_state();
        if self.state_tracker.prev_active.update(Some(is_active)) {
            debug_ui::push_log(
                &self.debug_state.log_lines,
                self.max_log_lines(),
                format!("[Win32] 포커스 상태 변경: Active={is_active}"),
            );
        }
        let found = self
            .platform
            .apply_overlay_visibility(overlay_on, is_active, force_topmost);
        if !found && overlay_on && !self.platform.win_cache.logged_opacity_fail {
            debug_ui::push_log(
                &self.debug_state.log_lines,
                self.max_log_lines(),
                "[Overlay] 오버레이 스타일 적용용 창 핸들을 찾지 못함",
            );
            self.platform.win_cache.logged_opacity_fail = true;
        }
    }

    fn render_overlay_panel(
        &mut self,
        ui: &mut egui::Ui,
        ovs: &OverlaySettingsSnapshot,
        force_topmost: &mut bool,
    ) {
        let local_mouse = super::get_local_mouse_pos(ui.ctx(), self.platform.win_cache.cached_hwnd);
        // 하드웨어 커서가 나타나 가상 커서와 이중으로 보이는 현상을 예방하기 위해 하드웨어 커서를 숨김
        if local_mouse.is_some() {
            ui.ctx().set_cursor_icon(egui::CursorIcon::None);
        }

        if let Some(toast) = &self.toast {
            let now = std::time::Instant::now();
            if now >= toast.expires_at {
                self.toast = None;
                ui.ctx().request_repaint();
            } else {
                ui.ctx()
                    .request_repaint_after(toast.expires_at.saturating_duration_since(now));
            }
        }

        // 창이 아직 다른 크기여도 패널은 언제나 제 폭으로 그린다. 창은 그린 뒤에 맞춘다.
        let width = overlay_ui::BASE_WIDTH * ovs.scale;
        let area = egui::Rect::from_min_size(
            ui.max_rect().min,
            egui::vec2(width, overlay_ui::BASE_HEIGHT * ovs.scale),
        );
        let actions = ui
            .scope_builder(egui::UiBuilder::new().max_rect(area), |ui| {
                overlay_ui::draw_overlay_panel(
                    ui,
                    &overlay_ui::OverlayProps {
                        state: &self.session,
                        song_label: &self.current_song_label(),
                        pattern_tabs: &self.pattern_tabs,
                        recommendations: &self.recommendations,
                        scale: ovs.scale,
                        opacity: ovs.opacity,
                        varchive_upload_needed: self.overlay_upload_needed,
                        varchive_upload_progress: self
                            .auto_upload
                            .progress(std::time::Instant::now()),
                        varchive_account_configured: self.is_varchive_account_configured(),
                        lite_mode: ovs.is_lite,
                        is_snap_manual: ovs.snap_position == "manual",
                        session_initial_record: self.runtime.record_before_result(&self.session),
                        toast: self.toast.as_ref(),
                    },
                )
            })
            .inner;
        let is_drag = actions.start_drag || actions.drag_delta.is_some();
        let stop_drag = actions.restore_game_focus || ui.ctx().input(|i| !i.pointer.any_down());
        let dpi = ui.ctx().pixels_per_point();
        if let Some(cmd) = self.platform.handle_screen_drag(is_drag, stop_drag, dpi) {
            self.handle_ui_command(cmd);
        }
        if self.platform.is_dragging {
            ui.ctx().request_repaint();
        }

        if let (Some(rect), Some(game)) = (actions.response_rect, self.window_snapshot) {
            let size = (
                (width * dpi).ceil() as i32,
                (rect.height() * dpi).ceil() as i32,
            );
            let margin = (SNAP_MARGIN * dpi) as i32;
            let origin = snap_origin(&ovs.snap_position, game.rect, size, margin);
            if let Some(placed) = self.platform.place_overlay(origin, size) {
                debug_ui::push_log(
                    &self.debug_state.log_lines,
                    self.max_log_lines(),
                    format!("[Overlay] 창 자리: {placed:?} (배율 {dpi:.2})"),
                );
            }
        }
        if let Some(command) = actions.command {
            self.handle_ui_command(command);
            ui.ctx().request_repaint();
        }
        if actions.restore_game_focus || actions.start_drag {
            *force_topmost = true;
        }
        if let Some(mouse_pos) = local_mouse {
            // 비활성 윈도우 마우스 커서 숨김 제약을 우회하기 위해 가상 커서를 마우스 위치에 직접 렌더링
            super::draw_custom_cursor(ui.painter(), mouse_pos);
        }
    }

    pub(crate) fn determine_active_state(&self) -> bool {
        use windows_sys::Win32::System::Threading::GetCurrentProcessId;
        use windows_sys::Win32::UI::WindowsAndMessaging::*;

        let Some(game) = self.window_snapshot else {
            return false;
        };

        let fg = unsafe { GetForegroundWindow() };
        if fg.is_null() {
            return false;
        }

        if fg == game.window as HWND {
            true
        } else {
            unsafe {
                let mut fg_pid = 0u32;
                GetWindowThreadProcessId(fg, &mut fg_pid);
                let my_pid = GetCurrentProcessId();
                fg_pid == my_pid
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_snapped_window_keeps_the_margin_on_both_sides_of_its_corner() {
        let game = WindowRect {
            left: -1920,
            top: 100,
            width: 1920,
            height: 1080,
        };
        let at = |snap| snap_origin(snap, game, (360, 312), 16);

        assert_eq!(at("top_left"), Some((-1904, 116)));
        assert_eq!(at("top_right"), Some((-376, 116)));
        assert_eq!(at("bottom_left"), Some((-1904, 852)));
        assert_eq!(at("bottom_right"), Some((-376, 852)));
        assert_eq!(at("manual"), None);
    }
}

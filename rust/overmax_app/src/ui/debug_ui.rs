//! Debug log ring buffer and deferred viewport content.

use eframe::egui::{
    self, Color32, CornerRadius, Frame, Margin, RichText, ScrollArea, Stroke, ViewportClass,
};
use std::collections::VecDeque;
use std::sync::{Arc, Mutex};

use crate::ui::overlay_theme::{apply_secondary_window_style, Theme};

#[derive(Clone, Debug, Default)]
pub struct DebugAppStateSnapshot {
    pub scene_label: String,
    pub confidence: f32,
    pub game_found: bool,
    pub is_active: bool,
    pub overlay_on: bool,
    pub opacity: f32,
    pub capture_engine: String,
    pub song_info: String,
    pub play_state_info: String,
    pub jacket_match_info: String,
    pub capture_res_info: String,
    pub detection: DetectionReadout,
    pub telemetry_snapshot: Option<overmax_detect::PipelineTelemetrySnapshot>,
}

/// 마지막 감지 결과 중 디버그 창에 보여 줄 값
#[derive(Clone, Copy, Debug)]
pub struct DetectionReadout {
    pub top_jacket_similarity: Option<f32>,
    pub roi_scale: f32,
    pub roi_offset_y: i32,
    pub stable_hits: u32,
}

impl Default for DetectionReadout {
    fn default() -> Self {
        Self {
            top_jacket_similarity: None,
            roi_scale: 1.0,
            roi_offset_y: 0,
            stable_hits: 0,
        }
    }
}

/// 디버그 창에 보여 줄 줄들. 오래된 것부터 버린다.
pub type LogLines = Arc<Mutex<VecDeque<Arc<str>>>>;

/// 필터 버튼과 그 버튼이 다루는 태그. 실패한 줄은 태그와 상관없이 Error가,
/// 여기 없는 태그는 Main이 다룬다.
const FILTERS: [(&str, &[&str]); 6] = [
    ("Main", &[]),
    (
        "Engine",
        &[
            "[Detection]",
            "[DXGI]",
            "[GeometrySource]",
            "[SceneTransition]",
            "[Telemetry]",
            "[VerifiedEvent]",
            "[WindowTracker]",
        ],
    ),
    ("Win32", &["[Win32]"]),
    ("Overlay", &["[Overlay]", "[LinuxOverlay]"]),
    ("VArchive", &["[VArchive]", "[VArchiveClient]", "[Sync]"]),
    ("Error", &[]),
];
const MAIN_FILTER: usize = 0;
const ERROR_FILTER: usize = 5;

/// `line`을 다루는 필터의 번호
fn filter_of(line: &str) -> usize {
    let lower = line.to_lowercase();
    if ["error", "fail", "실패"]
        .iter()
        .any(|word| lower.contains(word))
    {
        return ERROR_FILTER;
    }
    FILTERS
        .iter()
        .position(|(_, tags)| tags.iter().any(|tag| line.contains(tag)))
        .unwrap_or(MAIN_FILTER)
}

/// 디버그 창이 로그를 보여 주는 방식
pub struct LogView {
    /// `FILTERS`의 버튼이 켜져 있는가
    shown: [bool; FILTERS.len()],
    /// 멈춘 동안 보여 줄 줄. 로그는 뒤에서 계속 쌓인다.
    frozen: Option<VecDeque<Arc<str>>>,
}

impl Default for LogView {
    fn default() -> Self {
        Self {
            shown: [true; FILTERS.len()],
            frozen: None,
        }
    }
}

/// 지금 있는 줄을 한 줄에 하나씩 이은 글
pub fn log_text(lines: &LogLines) -> String {
    let lines = overmax_core::lock_or_recover(lines);
    lines.iter().map(|line| format!("{line}\n")).collect()
}

pub fn push_log(lines: &LogLines, max_lines: usize, line: impl AsRef<str>) {
    let Ok(mut g) = lines.lock() else {
        return;
    };
    if g.len() >= max_lines {
        g.pop_front();
    }
    g.push_back(Arc::from(line.as_ref()));
}

pub fn render_debug(
    ui: &mut egui::Ui,
    class: ViewportClass,
    title: &str,
    lines: &LogLines,
    view: &mut LogView,
    app_state: &DebugAppStateSnapshot,
) {
    apply_secondary_window_style(ui.ctx());

    if class == ViewportClass::EmbeddedWindow {
        egui::Window::new(title).show(ui.ctx(), |ui| {
            render_app_state_dashboard(ui, app_state);
            ui.add_space(8.0);
            render_controls(ui, lines, view);
            ui.add_space(8.0);
            log_scroll(ui, lines, view);
        });
    } else {
        egui::CentralPanel::default()
            .frame(
                Frame::new()
                    .fill(Theme::PANEL_BG)
                    .inner_margin(Margin::same(20)),
            )
            .show(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 8.0;
                    ui.label(
                        RichText::new("Overmax")
                            .color(Theme::TEXT_ACCENT)
                            .size(Theme::FONT_HEADING)
                            .strong(),
                    );
                    ui.label(
                        RichText::new("Debug Telemetry")
                            .color(Theme::TEXT_PRIMARY)
                            .size(Theme::FONT_HEADING)
                            .strong(),
                    );

                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        let total_lines = match &view.frozen {
                            Some(frozen) => frozen.len(),
                            None => overmax_core::lock_or_recover(lines).len(),
                        };
                        ui.label(
                            RichText::new(format!("{} lines", total_lines))
                                .color(Theme::TEXT_MUTED)
                                .size(Theme::FONT_TINY),
                        );
                    });
                });
                ui.add_space(14.0);

                render_app_state_dashboard(ui, app_state);
                ui.add_space(14.0);

                render_controls(ui, lines, view);
                ui.add_space(12.0);

                log_scroll(ui, lines, view);
            });
    }
}

fn render_app_state_dashboard(ui: &mut egui::Ui, state: &DebugAppStateSnapshot) {
    Frame::new()
        .fill(Theme::CARD)
        .stroke(Stroke::new(1.0_f32, Theme::PANEL_STROKE))
        .corner_radius(CornerRadius::same(Theme::R_MD))
        .inner_margin(Margin::same(14))
        .show(ui, |ui| {
            ui.set_min_width(ui.available_width());
            ui.vertical(|ui| {
                ui.columns(3, |cols| {
                    // Col 1: Scene & Confidence
                    cols[0].vertical(|ui| {
                        ui.label(
                            RichText::new("SCENE / CONFIDENCE")
                                .size(Theme::FONT_TINY)
                                .color(Theme::TEXT_MUTED)
                                .strong(),
                        );
                        ui.add_space(3.0);
                        let scene_color = if state.scene_label.contains("Unknown") {
                            Color32::from_rgb(255, 170, 0)
                        } else {
                            Theme::TEXT_ACCENT
                        };
                        ui.label(
                            RichText::new(format!(
                                "{} ({:.2})",
                                state.scene_label, state.confidence
                            ))
                            .size(Theme::FONT_BODY)
                            .color(scene_color)
                            .strong(),
                        );
                    });

                    // Col 2: Game & Focus (Topmost)
                    cols[1].vertical(|ui| {
                        ui.label(
                            RichText::new("GAME & FOCUS")
                                .size(Theme::FONT_TINY)
                                .color(Theme::TEXT_MUTED)
                                .strong(),
                        );
                        ui.add_space(3.0);
                        #[cfg(target_os = "windows")]
                        let (focus_txt, focus_color) = if state.is_active {
                            ("Active (Topmost)", Color32::from_rgb(100, 255, 150))
                        } else {
                            ("Inactive", Color32::from_rgb(255, 170, 0))
                        };
                        #[cfg(not(target_os = "windows"))]
                        let (focus_txt, focus_color) = if state.is_active {
                            ("Active", Color32::from_rgb(100, 255, 150))
                        } else {
                            ("Inactive", Color32::from_rgb(255, 170, 0))
                        };

                        let game_txt = if state.game_found {
                            "Found"
                        } else {
                            "Not Found"
                        };
                        ui.label(
                            RichText::new(format!("{} | {}", game_txt, focus_txt))
                                .size(Theme::FONT_BODY)
                                .color(focus_color)
                                .strong(),
                        );
                    });

                    // Col 3: Overlay Visibility & Capture Engine
                    cols[2].vertical(|ui| {
                        ui.label(
                            RichText::new("OVERLAY & ENGINE")
                                .size(Theme::FONT_TINY)
                                .color(Theme::TEXT_MUTED)
                                .strong(),
                        );
                        ui.add_space(3.0);
                        let (vis_txt, vis_color) = if state.overlay_on {
                            (
                                format!("Visible ({:.0}%)", state.opacity * 100.0),
                                Color32::from_rgb(100, 255, 150),
                            )
                        } else {
                            ("Hidden (0%)".to_string(), Color32::from_rgb(255, 100, 100))
                        };
                        #[cfg(target_os = "windows")]
                        let engine_str = state.capture_engine.to_uppercase();
                        #[cfg(not(target_os = "windows"))]
                        let engine_str = "XCOMPOSITE".to_string();

                        ui.label(
                            RichText::new(format!("{} | {}", vis_txt, engine_str))
                                .size(Theme::FONT_BODY)
                                .color(vis_color)
                                .strong(),
                        );
                    });
                });

                ui.add_space(10.0);
                ui.separator();
                ui.add_space(10.0);

                ui.columns(3, |cols| {
                    // Row 2 - Col 1: Song & Jacket Status
                    cols[0].vertical(|ui| {
                        ui.label(
                            RichText::new("DETECTED SONG & MATCH")
                                .size(Theme::FONT_TINY)
                                .color(Theme::TEXT_MUTED)
                                .strong(),
                        );
                        ui.add_space(3.0);
                        let song_txt = if state.song_info.is_empty() {
                            "None".to_string()
                        } else {
                            state.song_info.clone()
                        };
                        let match_txt = if state.jacket_match_info.is_empty() {
                            "-".to_string()
                        } else {
                            state.jacket_match_info.clone()
                        };
                        ui.label(
                            RichText::new(format!("{} [{}]", song_txt, match_txt))
                                .size(Theme::FONT_BODY)
                                .color(Color32::from_rgb(255, 220, 100))
                                .strong(),
                        );
                    });

                    // Row 2 - Col 2: PlayState & Stability
                    cols[1].vertical(|ui| {
                        ui.label(
                            RichText::new("PLAYSTATE / STABILITY")
                                .size(Theme::FONT_TINY)
                                .color(Theme::TEXT_MUTED)
                                .strong(),
                        );
                        ui.add_space(3.0);
                        let ps_txt = if state.play_state_info.is_empty() {
                            "None".to_string()
                        } else {
                            state.play_state_info.clone()
                        };
                        ui.label(
                            RichText::new(ps_txt)
                                .size(Theme::FONT_BODY)
                                .color(Color32::from_rgb(180, 220, 255))
                                .strong(),
                        );
                    });

                    // Row 2 - Col 3: Capture Resolution & Geometry
                    cols[2].vertical(|ui| {
                        ui.label(
                            RichText::new("GEOMETRY & RESOLUTION")
                                .size(Theme::FONT_TINY)
                                .color(Theme::TEXT_MUTED)
                                .strong(),
                        );
                        ui.add_space(3.0);
                        let res_txt = if state.capture_res_info.is_empty() {
                            "Unknown".to_string()
                        } else {
                            state.capture_res_info.clone()
                        };
                        ui.label(
                            RichText::new(res_txt)
                                .size(Theme::FONT_BODY)
                                .color(Theme::TEXT_PRIMARY)
                                .strong(),
                        );
                    });
                });

                ui.add_space(10.0);
                ui.separator();
                ui.add_space(10.0);

                ui.columns(3, |cols| {
                    // Row 3 - Col 1: Top 1 Jacket Similarity & Threshold
                    cols[0].vertical(|ui| {
                        ui.label(
                            RichText::new("TOP 1 JACKET SIMILARITY")
                                .size(Theme::FONT_TINY)
                                .color(Theme::TEXT_MUTED)
                                .strong(),
                        );
                        ui.add_space(3.0);
                        let (sim_txt, sim_color) = match state.detection.top_jacket_similarity {
                            Some(sim) if sim >= 0.75 => (
                                format!("{:.3} (Pass >= 0.75)", sim),
                                Color32::from_rgb(100, 255, 150),
                            ),
                            Some(sim) => (
                                format!("{:.3} (Fail < 0.75)", sim),
                                Color32::from_rgb(255, 120, 120),
                            ),
                            None => ("None".to_string(), Theme::TEXT_MUTED),
                        };
                        ui.label(
                            RichText::new(sim_txt)
                                .size(Theme::FONT_BODY)
                                .color(sim_color)
                                .strong(),
                        );
                    });

                    // Row 3 - Col 2: Stable Hits Counter
                    cols[1].vertical(|ui| {
                        ui.label(
                            RichText::new("STABILITY HITS COUNTER")
                                .size(Theme::FONT_TINY)
                                .color(Theme::TEXT_MUTED)
                                .strong(),
                        );
                        ui.add_space(3.0);
                        let (hit_txt, hit_color) = if state.detection.stable_hits >= 3 {
                            (
                                format!("{} / 3 (Stable)", state.detection.stable_hits),
                                Color32::from_rgb(100, 255, 150),
                            )
                        } else {
                            (
                                format!("{} / 3 (Acquiring)", state.detection.stable_hits),
                                Color32::from_rgb(255, 180, 50),
                            )
                        };
                        ui.label(
                            RichText::new(hit_txt)
                                .size(Theme::FONT_BODY)
                                .color(hit_color)
                                .strong(),
                        );
                    });

                    // Row 3 - Col 3: ROI Scale & Offset Y
                    cols[2].vertical(|ui| {
                        ui.label(
                            RichText::new("ROI SCALE & OFFSET Y")
                                .size(Theme::FONT_TINY)
                                .color(Theme::TEXT_MUTED)
                                .strong(),
                        );
                        ui.add_space(3.0);
                        ui.label(
                            RichText::new(format!(
                                "Scale: {:.3}x | Offset Y: {}px",
                                state.detection.roi_scale, state.detection.roi_offset_y
                            ))
                            .size(Theme::FONT_BODY)
                            .color(Theme::TEXT_ACCENT)
                            .strong(),
                        );
                    });
                });

                if let Some(ref snap) = state.telemetry_snapshot {
                    ui.add_space(10.0);
                    ui.separator();
                    ui.add_space(10.0);

                    ui.columns(4, |cols| {
                        // Col 1: Capture & Detect Timing
                        cols[0].vertical(|ui| {
                            ui.label(
                                RichText::new("CAPTURE / DETECT AVG (MAX)")
                                    .size(Theme::FONT_TINY)
                                    .color(Theme::TEXT_MUTED)
                                    .strong(),
                            );
                            ui.add_space(3.0);
                            ui.label(
                                RichText::new(format!(
                                    "Cap: {} (max {}) | Det: {} (max {})",
                                    overmax_detect::format_duration_us(snap.capture_avg_us),
                                    overmax_detect::format_duration_us(snap.capture_max_us),
                                    overmax_detect::format_duration_us(snap.detect_avg_us),
                                    overmax_detect::format_duration_us(snap.detect_max_us),
                                ))
                                .size(Theme::FONT_BODY)
                                .color(Color32::from_rgb(100, 220, 255))
                                .strong(),
                            );
                        });

                        // Col 2: Pipeline Sub-Timings
                        cols[1].vertical(|ui| {
                            ui.label(
                                RichText::new("PIPELINE STAGE AVG")
                                    .size(Theme::FONT_TINY)
                                    .color(Theme::TEXT_MUTED)
                                    .strong(),
                            );
                            ui.add_space(3.0);
                            ui.label(
                                RichText::new(format!(
                                    "Scene: {} | Jkt: {} | Play: {}",
                                    overmax_detect::format_duration_us(snap.scene_avg_us),
                                    overmax_detect::format_duration_us(snap.jacket_avg_us),
                                    overmax_detect::format_duration_us(snap.play_state_avg_us),
                                ))
                                .size(Theme::FONT_BODY)
                                .color(Theme::TEXT_PRIMARY)
                                .strong(),
                            );
                        });

                        // Col 3: Active vs Unknown Frames
                        cols[2].vertical(|ui| {
                            ui.label(
                                RichText::new("5S FRAMES (ACTIVE / UNKNOWN)")
                                    .size(Theme::FONT_TINY)
                                    .color(Theme::TEXT_MUTED)
                                    .strong(),
                            );
                            ui.add_space(3.0);
                            ui.label(
                                RichText::new(format!(
                                    "Active: {} | Unknown: {}",
                                    snap.active_frames, snap.unknown_frames
                                ))
                                .size(Theme::FONT_BODY)
                                .color(Color32::from_rgb(255, 200, 100))
                                .strong(),
                            );
                        });

                        // Col 4: Jacket Match Hits
                        cols[3].vertical(|ui| {
                            ui.label(
                                RichText::new("MATCH JACKET HITS (5S)")
                                    .size(Theme::FONT_TINY)
                                    .color(Theme::TEXT_MUTED)
                                    .strong(),
                            );
                            ui.add_space(3.0);
                            ui.label(
                                RichText::new(format!("{} hits", snap.match_jacket_count))
                                    .size(Theme::FONT_BODY)
                                    .color(Color32::from_rgb(255, 120, 200))
                                    .strong(),
                            );
                        });
                    });
                }
            });
        });
}

fn render_controls(ui: &mut egui::Ui, lines: &LogLines, view: &mut LogView) {
    ui.horizontal(|ui| {
        let is_paused = view.frozen.is_some();
        let pause_label = if is_paused { "▶ Resume" } else { "⏸ Pause" };
        let pause_btn = egui::Button::new(RichText::new(pause_label).size(Theme::FONT_TINY))
            .fill(if is_paused {
                Theme::PRIMARY
            } else {
                Theme::SECTION_BG
            })
            .corner_radius(CornerRadius::same(6));

        if ui.add(pause_btn).clicked() {
            view.frozen = (!is_paused).then(|| overmax_core::lock_or_recover(lines).clone());
        }

        let clear_btn = egui::Button::new(RichText::new("🗑 Clear").size(Theme::FONT_TINY))
            .fill(Theme::SECTION_BG)
            .corner_radius(CornerRadius::same(6));

        if ui.add(clear_btn).clicked() {
            overmax_core::lock_or_recover(lines).clear();
            if let Some(frozen) = &mut view.frozen {
                frozen.clear();
            }
        }

        ui.add_space(12.0);
        ui.label(
            RichText::new("Filter:")
                .size(Theme::FONT_TINY)
                .color(Theme::TEXT_MUTED),
        );

        let all = view.shown.iter().all(|shown| *shown);
        if filter_button(ui, "All", all) {
            view.shown = [!all; FILTERS.len()];
        }
        for ((name, _), shown) in FILTERS.iter().zip(&mut view.shown) {
            if filter_button(ui, name, *shown) {
                *shown = !*shown;
            }
        }
    });
}

fn filter_button(ui: &mut egui::Ui, name: &str, active: bool) -> bool {
    let button = egui::Button::new(RichText::new(name).size(Theme::FONT_TINY))
        .fill(if active {
            Color32::from_rgb(0, 150, 180)
        } else {
            Theme::SECTION_BG
        })
        .corner_radius(CornerRadius::same(6));
    ui.add(button).clicked()
}

fn log_scroll(ui: &mut egui::Ui, lines: &LogLines, view: &LogView) {
    let lines = match &view.frozen {
        Some(frozen) => frozen.clone(),
        None => overmax_core::lock_or_recover(lines).clone(),
    };
    Frame::new()
        .fill(Color32::from_rgb(12, 14, 20))
        .stroke(Stroke::new(1.0_f32, Color32::from_rgb(30, 35, 48)))
        .corner_radius(CornerRadius::same(Theme::R_SM))
        .inner_margin(Margin::same(10))
        .show(ui, |ui| {
            ScrollArea::vertical()
                .auto_shrink([false; 2])
                .stick_to_bottom(true)
                .show(ui, |ui| {
                    ui.set_min_width(ui.available_width());
                    for text in &lines {
                        let filter = filter_of(text);
                        if !view.shown[filter] {
                            continue;
                        }
                        let color = match FILTERS[filter].0 {
                            "Error" => Color32::from_rgb(255, 100, 100),
                            "Win32" => Color32::from_rgb(180, 180, 255),
                            "Overlay" => Theme::TEXT_ACCENT,
                            _ => Theme::TEXT_PRIMARY,
                        };
                        ui.label(
                            RichText::new(text.as_ref())
                                .font(egui::FontId::monospace(11.0))
                                .color(color),
                        );
                    }
                });
        });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_line_belongs_to_the_button_its_tag_says() {
        let button = |line: &str| FILTERS[filter_of(line)].0;

        assert_eq!(button("[VArchive] 자동 갱신 시작"), "VArchive");
        assert_eq!(button("[VArchiveClient] 기록 요청 중"), "VArchive");
        assert_eq!(button("[Sync] 로컬 기록 삭제 완료"), "VArchive");
        assert_eq!(button("[Detection] 자켓 매칭"), "Engine");
        assert_eq!(button("[UI] open settings"), "Main");
        assert_eq!(button("[VArchive] 업로드 실패: x"), "Error");
        assert_eq!(button("[Settings] save failed: x"), "Error");
        assert_eq!(button("[IPC] overlay visibility override"), "Main");
    }
}

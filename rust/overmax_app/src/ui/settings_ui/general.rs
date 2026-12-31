//! 설정 창의 일반 탭: 언어와 오버레이 표시 설정.

use crate::ui::dialog_theme::{
    choice_row, field_row, rtl_slider, section_card, setting_row, DialogTheme,
};
use eframe::egui::{self, Color32, CornerRadius, RichText, Stroke};

use super::root_map_mut;
use serde_json::{json, Value};

pub(super) fn general_tab(ui: &mut egui::Ui, draft: &mut Value) {
    section_card(ui, crate::t!("settings-general"), |ui| {
        general_section(ui, draft);
    });
    section_card(ui, crate::t!("settings-overlay-section"), |ui| {
        overlay_section(ui, draft);
    });
}

fn overlay_section(ui: &mut egui::Ui, draft: &mut Value) {
    let Some(Value::Object(overlay)) = draft.get_mut("overlay") else {
        return;
    };

    ui.label(
        RichText::new(crate::t!("settings-overlay-hint"))
            .color(DialogTheme::TEXT_MUTED)
            .size(DialogTheme::FONT_HINT),
    );
    ui.add_space(DialogTheme::GAP_MD);

    let current_scale = overlay.get("scale").and_then(|v| v.as_f64()).unwrap_or(1.0);
    let sizes = [("S", 0.75), ("M", 1.0), ("L", 1.25), ("XL", 1.5)];
    if let Some(scale) = choice_row(
        ui,
        crate::t!("settings-size"),
        "",
        "",
        44.0,
        &sizes,
        current_scale,
    ) {
        overlay.insert("scale".into(), json!(scale));
    }

    ui.add_space(DialogTheme::GAP_MD);

    let mut opacity = overlay
        .get("base_opacity")
        .and_then(|v| v.as_f64())
        .unwrap_or(0.8);
    setting_row(ui, crate::t!("settings-opacity"), "", |ui| {
        if rtl_slider(
            ui,
            &mut opacity,
            0.1..=1.0,
            0.1,
            |v| format!("{:.0}%", v * 100.0),
            130.0,
        ) {
            overlay.insert("base_opacity".into(), serde_json::json!(opacity));
        }
    });

    ui.add_space(DialogTheme::GAP_MD);

    let mut lite_mode = overlay
        .get("lite_mode")
        .and_then(|v| v.as_bool())
        .unwrap_or(false);
    setting_row(
        ui,
        crate::t!("settings-lite-mode"),
        crate::t!("settings-lite-mode-desc"),
        |ui| {
            let response = ui.checkbox(&mut lite_mode, crate::t!("settings-enable"));
            if response.changed() {
                overlay.insert("lite_mode".into(), serde_json::json!(lite_mode));
            }
        },
    );

    ui.add_space(DialogTheme::GAP_MD);

    let mut always_visible = overlay
        .get("always_visible")
        .and_then(|v| v.as_bool())
        .unwrap_or(false);
    setting_row(
        ui,
        crate::t!("settings-overlay-display"),
        crate::t!("settings-always-show-desc"),
        |ui| {
            let response = ui.checkbox(&mut always_visible, crate::t!("settings-always-show"));
            if response.changed() {
                overlay.insert("always_visible".into(), serde_json::json!(always_visible));
            }
        },
    );

    ui.add_space(DialogTheme::GAP_MD);

    field_row(ui, crate::t!("settings-snap-position"), "", |ui| {
        let mut position = overlay
            .get("position")
            .and_then(|v| v.as_object())
            .cloned()
            .unwrap_or_default();

        let mut snap = position
            .get("snap")
            .and_then(|v| v.as_str())
            .unwrap_or("manual")
            .to_string();

        let mut changed = false;

        // Render a visual monitor layout frame
        let (rect, _response) =
            ui.allocate_exact_size(egui::vec2(280.0, 120.0), egui::Sense::hover());
        ui.painter().rect(
            rect,
            CornerRadius::same(DialogTheme::R_SM),
            Color32::from_black_alpha(220),
            Stroke::new(1.0_f32, DialogTheme::BG_CARD_STROKE),
            egui::StrokeKind::Inside,
        );

        let btn_size = egui::vec2(52.0, 32.0);
        let margin = 10.0;

        let rect_tl = egui::Rect::from_min_size(
            egui::pos2(rect.min.x + margin, rect.min.y + margin),
            btn_size,
        );
        let rect_tr = egui::Rect::from_min_size(
            egui::pos2(rect.max.x - btn_size.x - margin, rect.min.y + margin),
            btn_size,
        );
        let rect_bl = egui::Rect::from_min_size(
            egui::pos2(rect.min.x + margin, rect.max.y - btn_size.y - margin),
            btn_size,
        );
        let rect_br = egui::Rect::from_min_size(
            egui::pos2(
                rect.max.x - btn_size.x - margin,
                rect.max.y - btn_size.y - margin,
            ),
            btn_size,
        );
        let rect_manual = egui::Rect::from_center_size(rect.center(), btn_size);

        for (icon, val, target_rect) in [
            ("↖", "top_left", rect_tl),
            ("↗", "top_right", rect_tr),
            ("↙", "bottom_left", rect_bl),
            ("↘", "bottom_right", rect_br),
            ("✥", "manual", rect_manual),
        ] {
            let is_active = snap == val;
            let btn = egui::Button::new(RichText::new(icon).size(DialogTheme::FONT_BODY).strong())
                .fill(if is_active {
                    DialogTheme::BG_CONTROL_ACTIVE
                } else {
                    DialogTheme::BG_CONTROL
                })
                .stroke(Stroke::new(1.0_f32, DialogTheme::BG_CARD_STROKE))
                .corner_radius(CornerRadius::same(DialogTheme::R_SM));
            if ui.put(target_rect, btn).clicked() {
                snap = val.to_string();
                changed = true;
            }
        }

        if changed {
            position.insert("snap".into(), serde_json::json!(snap));
            overlay.insert("position".into(), serde_json::json!(position));
        }
    });
}

fn general_section(ui: &mut egui::Ui, draft: &mut Value) {
    let raw_lang = draft.get("language").and_then(Value::as_str);
    let current_lang = match raw_lang {
        Some("ko") => "ko",
        Some("en") => "en",
        Some("ja") => "ja",
        _ => crate::ui::platform::detect_os_language(),
    };

    let languages = [("한국어", "ko"), ("English", "en"), ("日本語", "ja")];
    if let Some(language) = choice_row(
        ui,
        crate::t!("settings-language"),
        "",
        "",
        84.0,
        &languages,
        current_lang,
    ) {
        root_map_mut(draft).insert("language".into(), json!(language));
    }
}

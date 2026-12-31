//! 설정 창의 추천 탭: 추천 기준과 추천 데이터 제공자.

use crate::ui::dialog_theme::{
    choice_row, field_row, section_card, setting_row, text_input_full, DialogTheme,
};
use eframe::egui::{self, RichText};

use super::object_section_mut;
use serde_json::{json, Value};

pub(super) fn recommend_tab(ui: &mut egui::Ui, draft: &mut Value) {
    section_card(ui, crate::t!("settings-recommend-section"), |ui| {
        recommend_section(ui, draft);
    });
    section_card(ui, crate::t!("settings-recommend-provider"), |ui| {
        recommend_provider_section(ui, draft);
    });
}

fn recommend_section(ui: &mut egui::Ui, draft: &mut Value) {
    let recommend = object_section_mut(draft, "recommend");
    let smart = recommend
        .get("smart_recommend")
        .and_then(Value::as_bool)
        .unwrap_or(true);
    let modes = [
        (crate::t!("settings-reco-mode-smart"), true),
        (crate::t!("settings-reco-mode-classic"), false),
    ];
    if let Some(smart) = choice_row(
        ui,
        crate::t!("settings-smart-recommend"),
        crate::t!("settings-smart-recommend-hint"),
        crate::t!("settings-smart-recommend-desc"),
        84.0,
        &modes,
        smart,
    ) {
        recommend.insert("smart_recommend".into(), json!(smart));
    }

    if smart {
        ui.add_space(DialogTheme::GAP_MD);

        let target = recommend
            .get("target_rate")
            .and_then(Value::as_f64)
            .unwrap_or(99.0);
        let rates = [
            ("97%", 97.0),
            ("99%", 99.0),
            ("99.5%", 99.5),
            ("100%", 100.0),
        ];
        if let Some(rate) = choice_row(
            ui,
            crate::t!("settings-target-rate"),
            crate::t!("settings-target-rate-hint"),
            crate::t!("settings-target-rate-desc"),
            60.0,
            &rates,
            target,
        ) {
            recommend.insert("target_rate".into(), json!(rate));
        }
    }
}
fn recommend_provider_section(ui: &mut egui::Ui, draft: &mut Value) {
    let rec_provider = object_section_mut(draft, "recommend_provider");

    ui.label(
        RichText::new(crate::t!("settings-recommend-provider-desc"))
            .color(DialogTheme::TEXT_MUTED)
            .size(DialogTheme::FONT_HINT),
    );
    ui.add_space(DialogTheme::GAP_MD);

    let mut enabled = rec_provider
        .get("enabled")
        .and_then(Value::as_bool)
        .unwrap_or(false);
    setting_row(ui, crate::t!("settings-use-external-provider"), "", |ui| {
        if ui
            .checkbox(
                &mut enabled,
                RichText::new(crate::t!("settings-use")).size(DialogTheme::FONT_BODY),
            )
            .changed()
        {
            rec_provider.insert("enabled".into(), json!(enabled));
        }
    });

    if enabled {
        ui.add_space(DialogTheme::GAP_MD);

        let mut url = rec_provider
            .get("url")
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_string();
        field_row(ui, "Provider URL", "", |ui| {
            if text_input_full(ui, &mut url, "http://127.0.0.1:8080") {
                rec_provider.insert("url".into(), json!(url.trim()));
            }
        });

        ui.add_space(DialogTheme::GAP_MD);

        let mut name = rec_provider
            .get("name")
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_string();
        field_row(ui, crate::t!("settings-display-name"), "", |ui| {
            if text_input_full(
                ui,
                &mut name,
                &crate::t!("settings-eg-hint", domain = "djmax.gg"),
            ) {
                rec_provider.insert("name".into(), json!(name.trim()));
            }
        });
    }
}

//! 설정 창의 V-Archive 탭: 계정 연결과 자동 업로드.

use crate::ui::dialog_theme::{
    choice_row, field_row, section_card, setting_row, text_input_with_button, DialogTheme,
};
use crate::ui::ui_command::{send_command, UiCommand};
use eframe::egui::{self, RichText};

use super::{object_section_mut, user_entry_mut, SettingsUiContext};
use serde_json::{json, Map, Value};

pub(super) fn varchive_tab(ui: &mut egui::Ui, draft: &mut Value, ctx: &SettingsUiContext) {
    section_card(ui, crate::t!("settings-varchive-connect"), |ui| {
        setting_row(ui, crate::t!("settings-link-status"), "", |ui| {
            ui.label(
                RichText::new(current_steam_label(ctx))
                    .color(DialogTheme::TEXT_MUTED)
                    .size(DialogTheme::FONT_BODY),
            );
        });

        if ctx.current_steam_id.is_empty() {
            ui.add_space(DialogTheme::GAP_SM);
            ui.label(
                RichText::new(crate::t!("settings-no-steam-account"))
                    .color(DialogTheme::TEXT_WARN)
                    .size(DialogTheme::FONT_HINT),
            );
            return;
        }

        ui.add_space(DialogTheme::GAP_MD);
        v_archive_id_row(ui, draft, ctx);
    });

    if ctx.current_steam_id.is_empty() {
        return;
    }

    section_card(ui, crate::t!("settings-varchive-upload"), |ui| {
        ui.label(
            RichText::new(crate::t!("settings-varchive-upload-desc"))
                .color(DialogTheme::TEXT_MUTED)
                .size(DialogTheme::FONT_HINT),
        );
        ui.add_space(DialogTheme::GAP_MD);
        account_path_row(ui, draft, ctx);
        ui.add_space(DialogTheme::GAP_MD);
        auto_upload_rows(ui, draft);
    });
}

fn auto_upload_rows(ui: &mut egui::Ui, draft: &mut Value) {
    let varchive = object_section_mut(draft, "varchive");
    let auto = varchive
        .entry("auto_upload")
        .or_insert_with(|| Value::Object(Map::new()));
    if !auto.is_object() {
        *auto = Value::Object(Map::new());
    }
    let auto = auto
        .as_object_mut()
        .expect("auto_upload must be verified as a JSON Object");

    // 긴 안내는 줄바꿈되는 문단으로 두고, 행 힌트는 짧게 유지해 우측 컨트롤과 겹치지 않게 한다.
    ui.label(
        RichText::new(crate::t!("settings-auto-upload-desc"))
            .color(DialogTheme::TEXT_MUTED)
            .size(DialogTheme::FONT_HINT),
    );
    ui.add_space(DialogTheme::GAP_SM);

    let mut enabled = auto
        .get("enabled")
        .and_then(Value::as_bool)
        .unwrap_or(false);
    setting_row(
        ui,
        crate::t!("settings-auto-upload"),
        crate::t!("settings-auto-upload-hint"),
        |ui| {
            if ui.checkbox(&mut enabled, "").changed() {
                auto.insert("enabled".to_string(), Value::Bool(enabled));
            }
        },
    );
    if !enabled {
        return;
    }

    let scope = auto
        .get("scope")
        .and_then(Value::as_str)
        .unwrap_or("result_only")
        .to_string();
    ui.add_space(DialogTheme::GAP_MD);
    let scopes = [
        (
            crate::t!("settings-auto-upload-scope-result"),
            "result_only",
        ),
        (
            crate::t!("settings-auto-upload-scope-select"),
            "select_and_result",
        ),
    ];
    if let Some(scope) = choice_row(
        ui,
        crate::t!("settings-auto-upload-scope"),
        crate::t!("settings-auto-upload-scope-hint"),
        "",
        84.0,
        &scopes,
        scope.as_str(),
    ) {
        auto.insert("scope".to_string(), json!(scope));
    }

    let delay = auto.get("delay_sec").and_then(Value::as_u64).unwrap_or(3);
    ui.add_space(DialogTheme::GAP_MD);
    let delays = [
        (crate::t!("settings-auto-upload-delay-immediate"), 0),
        (crate::t!("settings-auto-upload-delay-3s"), 3),
    ];
    if let Some(delay) = choice_row(
        ui,
        crate::t!("settings-auto-upload-delay"),
        crate::t!("settings-auto-upload-delay-hint"),
        "",
        84.0,
        &delays,
        delay,
    ) {
        auto.insert("delay_sec".to_string(), json!(delay));
    }
}

fn current_steam_label(ctx: &SettingsUiContext) -> String {
    if ctx.current_steam_id.is_empty() {
        "Steam: -".to_string()
    } else {
        if let Ok(users) = ctx.steam_users.lock() {
            if let Some(user) = users.get(&ctx.current_steam_id) {
                if !user.persona_name.is_empty() && !user.account_name.is_empty() {
                    return format!(
                        "Steam: {} ({}) [{}]",
                        user.persona_name, user.account_name, ctx.current_steam_id
                    );
                } else if !user.persona_name.is_empty() {
                    return format!("Steam: {} [{}]", user.persona_name, ctx.current_steam_id);
                }
            }
        }
        format!("Steam: {}", ctx.current_steam_id)
    }
}

fn v_archive_id_row(ui: &mut egui::Ui, draft: &mut Value, ctx: &SettingsUiContext) {
    let entry = user_entry_mut(draft, &ctx.current_steam_id);
    let mut text = entry
        .get("v_id")
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_string();

    field_row(ui, "V-Archive ID", "", |ui| {
        let has_id = !text.trim().is_empty();
        let (changed, clicked) =
            text_input_with_button(ui, &mut text, "", crate::t!("sync-refresh"), has_id);
        if clicked {
            let v_id = text.trim().to_string();
            send_command(&ctx.commands, ui.ctx(), UiCommand::FetchRecords { v_id });
        }
        if changed {
            entry.insert("v_id".into(), json!(text.trim()));
        }
    });
}

fn account_path_row(ui: &mut egui::Ui, draft: &mut Value, ctx: &SettingsUiContext) {
    let entry = user_entry_mut(draft, &ctx.current_steam_id);
    field_row(ui, "account.txt", "", |ui| {
        let mut path_str = entry
            .get("account_path")
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_string();

        let (changed, clicked) =
            text_input_with_button(ui, &mut path_str, "", crate::t!("settings-browse"), true);
        if clicked {
            if let Some(file_path) = crate::ui::dialog_owner::file_dialog()
                .add_filter("Text Files", &["txt"])
                .pick_file()
            {
                let new_path = file_path.to_string_lossy().to_string();
                entry.insert("account_path".into(), json!(new_path));
            }
        } else if changed {
            entry.insert("account_path".into(), json!(path_str.trim()));
        }
    });
}

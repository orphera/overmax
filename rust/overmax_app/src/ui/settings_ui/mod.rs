//! Settings editor: overlay scale/opacity and capture/matcher intervals.

use crate::ui::dialog_theme::{apply_dialog_style, render_dialog_tabs, DialogTheme};
use eframe::egui::{self, Frame, Margin, RichText, ViewportClass};
use serde_json::{json, Map, Value};
use std::sync::atomic::AtomicBool;
use std::sync::mpsc::Sender;
use std::sync::{Arc, Mutex};

mod advanced;
mod general;
mod recommend;
mod varchive;

use advanced::advanced_tab;
use general::general_tab;
use recommend::recommend_tab;
use varchive::varchive_tab;

pub struct SettingsUiContext {
    #[cfg(all(target_os = "linux", feature = "portal-capture"))]
    pub portal: overmax_capture::PortalControl,
    pub root: Arc<std::path::PathBuf>,
    pub paths: Arc<overmax_data::AppPaths>,
    pub current_steam_id: String,
    pub debug_open: Arc<AtomicBool>,
    pub commands: Sender<crate::ui::ui_command::UiCommand>,
    pub steam_users:
        Arc<Mutex<std::collections::HashMap<String, crate::system::steam_session::SteamUser>>>,
    pub log_lines: crate::ui::debug_ui::LogLines,
    /// IPC 서버 실제 바인딩 포트 (None = 비활성)
    pub ipc_bound_port: crate::system::ipc_server::BoundPortSlot,
}

pub fn render_settings_form(ui: &mut egui::Ui, draft: &mut Value, ctx: &SettingsUiContext) {
    apply_dialog_style(ui.ctx());

    ui.add_space(DialogTheme::GAP_SM);
    ui.horizontal(|ui| {
        ui.label(
            RichText::new("Overmax")
                .color(DialogTheme::TEXT_ACCENT)
                .size(DialogTheme::FONT_TITLE)
                .strong(),
        );
        ui.label(
            RichText::new(crate::t!("settings-title"))
                .color(DialogTheme::TEXT_PRIMARY)
                .size(DialogTheme::FONT_TITLE)
                .strong(),
        );
    });

    ui.add_space(DialogTheme::GAP_LG);

    let id = ui.id().with("settings_tab");
    let mut active = ui.data(|d| d.get_temp::<usize>(id).unwrap_or(0));
    render_dialog_tabs(
        ui,
        &[
            crate::t!("settings-tab-general"),
            crate::t!("settings-tab-recommend"),
            crate::t!("settings-tab-varchive"),
            crate::t!("settings-tab-advanced"),
        ],
        &mut active,
    );
    ui.data_mut(|d| d.insert_temp(id, active));

    ui.add_space(DialogTheme::GAP_XL);

    egui::ScrollArea::vertical()
        .auto_shrink([false, false])
        .show(ui, |ui| match active {
            0 => general_tab(ui, draft),
            1 => recommend_tab(ui, draft),
            2 => varchive_tab(ui, draft, ctx),
            _ => advanced_tab(ui, draft, ctx),
        });
}

pub fn render_settings_deferred(
    ui: &mut egui::Ui,
    class: ViewportClass,
    title: &str,
    draft: &mut Value,
    settings_ctx: &SettingsUiContext,
) {
    if class == ViewportClass::EmbeddedWindow {
        egui::Window::new(title).show(ui.ctx(), |ui| render_settings_form(ui, draft, settings_ctx));
    } else {
        egui::CentralPanel::default()
            .frame(
                Frame::new()
                    .fill(DialogTheme::BG_WINDOW)
                    .inner_margin(Margin::same(DialogTheme::PANEL_PADDING as i8)),
            )
            .show(ui, |ui| render_settings_form(ui, draft, settings_ctx));
    }
}

fn root_map_mut(draft: &mut Value) -> &mut Map<String, Value> {
    if !draft.is_object() {
        *draft = Value::Object(Map::new());
    }
    draft
        .as_object_mut()
        .expect("draft must be verified as a JSON Object")
}

fn object_section_mut<'a>(draft: &'a mut Value, section: &str) -> &'a mut Map<String, Value> {
    if !draft.is_object() {
        *draft = Value::Object(Map::new());
    }
    let root = draft
        .as_object_mut()
        .expect("draft must be verified as a JSON Object");
    let entry = root
        .entry(section)
        .or_insert_with(|| Value::Object(Map::new()));
    if !entry.is_object() {
        *entry = Value::Object(Map::new());
    }
    entry
        .as_object_mut()
        .expect("entry must be verified as a JSON Object")
}

fn user_entry_mut<'a>(draft: &'a mut Value, steam_id: &str) -> &'a mut Map<String, Value> {
    let varchive = object_section_mut(draft, "varchive");
    let user_map_value = varchive
        .entry("user_map")
        .or_insert_with(|| Value::Object(Map::new()));
    if !user_map_value.is_object() {
        *user_map_value = Value::Object(Map::new());
    }
    let user_map = user_map_value
        .as_object_mut()
        .expect("user_map must be verified as a JSON Object");
    let entry = user_map
        .entry(steam_id)
        .or_insert_with(|| json!({"v_id": "", "account_path": ""}));
    if let Some(v_id) = entry.as_str().map(str::to_string) {
        *entry = json!({"v_id": v_id, "account_path": ""});
    }
    if !entry.is_object() {
        *entry = json!({"v_id": "", "account_path": ""});
    }
    entry
        .as_object_mut()
        .expect("entry must be verified as a JSON Object")
}

/// 입력칸에 친 글을 저장할 값으로 바꾼다. 앞뒤 공백을 떼고, 쓸 수 없는 포트는 `saved`의 값으로 되돌린다.
pub fn finish_typing(draft: &mut Value, saved: &Value) {
    let trim = |value: Option<&mut Value>| {
        if let Some(Value::String(text)) = value {
            *text = text.trim().to_string();
        }
    };
    trim(draft.pointer_mut("/recommend_provider/url"));
    trim(draft.pointer_mut("/recommend_provider/name"));
    if let Some(Value::Object(accounts)) = draft.pointer_mut("/varchive/user_map") {
        for account in accounts.values_mut() {
            trim(account.get_mut("v_id"));
            trim(account.get_mut("account_path"));
        }
    }
    if let Some(port) = draft.pointer_mut("/ipc/port") {
        if let Value::String(text) = port {
            *port = match advanced::parse_port(text) {
                Some(number) => json!(number),
                None => saved["ipc"]["port"].clone(),
            };
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn typed_text_is_trimmed_and_checked_only_when_saved() {
        let saved = json!({"ipc": {"port": 30110}});
        let typed = |port: &str| {
            let mut draft = json!({
                "ipc": {"port": port},
                "recommend_provider": {"url": " http://a ", "name": "My Server "},
                "varchive": {"user_map": {"1": {"v_id": " me", "account_path": "C:/My Docs/a.txt "}}},
            });
            finish_typing(&mut draft, &saved);
            draft
        };

        assert_eq!(
            typed(" 8080"),
            json!({
                "ipc": {"port": 8080},
                "recommend_provider": {"url": "http://a", "name": "My Server"},
                "varchive": {"user_map": {"1": {"v_id": "me", "account_path": "C:/My Docs/a.txt"}}},
            })
        );
        for wrong in ["80", "70000", "", "port"] {
            assert_eq!(typed(wrong)["ipc"]["port"], json!(30110), "{wrong}");
        }
    }
}

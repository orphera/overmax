use overmax_data::{
    diff_settings, load_base_settings_from_paths, load_merged_settings_from_paths,
    normalize_settings, save_user_settings_to_path, AppPaths, Settings, SyncFilterSettings,
};
use serde_json::{json, Value};
use std::io;
use std::sync::{Arc, Mutex};

/// 화면이 함께 쓰는 설정. `merged`가 기준이고 `settings.user.json`은 그 결과다.
#[derive(Clone)]
pub struct SharedSettings {
    /// 사용자 값을 뺀 기본값. 파일에는 이것과 다른 값만 쓴다.
    base: Arc<Value>,
    pub merged: Arc<Mutex<Value>>,
    /// 설정 창에서 고치고 있는, 아직 저장하지 않은 값
    pub draft: Arc<Mutex<Value>>,
    paths: Arc<AppPaths>,
}

impl SharedSettings {
    pub fn load(paths: Arc<AppPaths>) -> Self {
        let defaults: Value = serde_json::from_str(include_str!(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../settings.json"
        )))
        .unwrap_or_else(|_| json!({}));
        let files = paths.settings_paths();
        let base = load_base_settings_from_paths(&files, defaults.clone());
        let mut merged = load_merged_settings_from_paths(&files, defaults);
        normalize_settings(&mut merged);
        Self {
            base: Arc::new(base),
            draft: Arc::new(Mutex::new(merged.clone())),
            merged: Arc::new(Mutex::new(merged)),
            paths,
        }
    }

    pub fn get_merged(&self) -> Settings {
        let merged = overmax_core::lock_or_recover(&self.merged).clone();
        serde_json::from_value(merged).unwrap_or_default()
    }

    /// 설정을 `settings`로 바꾸고 파일에 쓴다. 쓰지 못해도 이번 실행에는 적용된다.
    pub fn save(&self, settings: &mut Value) -> io::Result<()> {
        normalize_settings(settings);
        *overmax_core::lock_or_recover(&self.merged) = settings.clone();
        let diff = diff_settings(&self.base, settings);
        save_user_settings_to_path(self.paths.settings_user_json(), &diff)
    }

    /// 일부만 바꾸고 저장한다. 설정 창에서 고치고 있는 다른 값은 저장하지 않는다.
    pub fn update(&self, change: impl Fn(&mut Value)) -> io::Result<()> {
        change(&mut overmax_core::lock_or_recover(&self.draft));
        let mut settings = overmax_core::lock_or_recover(&self.merged).clone();
        change(&mut settings);
        self.save(&mut settings)
    }

    pub fn set_sync_filter(&self, filter: &SyncFilterSettings) -> io::Result<()> {
        self.update(|settings| settings["sync_filter"] = json!(filter))
    }

    pub fn set_overlay_position(&self, x: i32, y: i32, snap: Option<&str>) -> io::Result<()> {
        self.update(|settings| {
            let position = &mut settings["overlay"]["position"];
            position["x"] = json!(x);
            position["y"] = json!(y);
            if let Some(snap) = snap {
                position["snap"] = json!(snap);
            }
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn settings_in(dir: &tempfile::TempDir) -> SharedSettings {
        SharedSettings::load(Arc::new(AppPaths::new_portable(dir.path())))
    }

    fn user_file(dir: &tempfile::TempDir) -> Value {
        let text = std::fs::read_to_string(dir.path().join("settings.user.json")).unwrap();
        serde_json::from_str(&text).unwrap()
    }

    #[test]
    fn only_changed_values_are_written_and_read_back() {
        let dir = tempfile::tempdir().unwrap();
        let settings = settings_in(&dir);
        let mut draft = settings.draft.lock().unwrap().clone();
        draft["overlay"]["base_opacity"] = json!(0.55);

        settings.save(&mut draft).unwrap();

        assert_eq!(user_file(&dir), json!({"overlay": {"base_opacity": 0.55}}));
        assert_eq!(settings_in(&dir).get_merged(), settings.get_merged());
        assert_eq!(settings.get_merged().overlay().base_opacity, 0.55);
    }

    #[test]
    fn moving_the_overlay_keeps_a_changed_sync_filter() {
        let dir = tempfile::tempdir().unwrap();
        let settings = settings_in(&dir);
        let filter = SyncFilterSettings {
            mode_4b: false,
            ..Default::default()
        };

        settings.set_sync_filter(&filter).unwrap();
        assert_eq!(settings.get_merged().sync_filter(), filter);
        settings.set_overlay_position(5, 6, None).unwrap();

        let reloaded = settings_in(&dir).get_merged();
        assert_eq!(reloaded.sync_filter(), filter);
        assert_eq!(reloaded.overlay().position.x, Some(5.0));
    }

    #[test]
    fn unsaved_edits_stay_in_the_draft() {
        let dir = tempfile::tempdir().unwrap();
        let settings = settings_in(&dir);
        settings.draft.lock().unwrap()["overlay"]["scale"] = json!(1.25);

        settings
            .set_overlay_position(30, 40, Some("bottom_right"))
            .unwrap();

        let position = json!({"x": 30, "y": 40, "snap": "bottom_right"});
        assert_eq!(
            user_file(&dir),
            json!({"overlay": {"position": position.clone()}})
        );
        let draft = settings.draft.lock().unwrap();
        assert_eq!(draft["overlay"]["scale"], json!(1.25));
        assert_eq!(draft["overlay"]["position"], position);
    }
}

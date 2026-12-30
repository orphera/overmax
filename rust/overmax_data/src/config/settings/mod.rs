use serde::{Deserialize, Serialize};
use serde_json::{json, Map, Value};
use std::fs;
use std::path::{Path, PathBuf};

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct SettingsPaths {
    pub settings_json: PathBuf,
    pub settings_user_json: PathBuf,
}

impl SettingsPaths {
    pub fn in_dir(root: impl AsRef<Path>) -> Self {
        let root = root.as_ref();
        Self {
            settings_json: root.join("settings.json"),
            settings_user_json: root.join("settings.user.json"),
        }
    }
}

pub fn load_merged_settings_from_paths(paths: &SettingsPaths, defaults: Value) -> Value {
    merge_settings_layers(
        defaults,
        load_json_object(&paths.settings_json),
        load_user_layer(&paths.settings_user_json),
    )
}

/// Packaged defaults merged with `settings.json` only (no `settings.user.json`), for delta-save base.
pub fn load_base_settings_from_paths(paths: &SettingsPaths, defaults: Value) -> Value {
    merge_settings_layers(
        defaults,
        load_json_object(&paths.settings_json),
        empty_object(),
    )
}

pub fn merge_settings_layers(
    defaults: Value,
    settings_json: Value,
    settings_user_json: Value,
) -> Value {
    let mut merged = Value::Object(object_or_empty(defaults));
    for mut layer in [settings_json, settings_user_json] {
        upgrade_accounts(&mut layer);
        merge_layer(&mut merged, layer, "", &|settings| {
            Settings::deserialize(settings).is_ok()
        });
    }
    merged
}

/// 옛 계정 형식 `"id": "v_id"`를 지금의 객체로 바꾼다.
fn upgrade_accounts(layer: &mut Value) {
    let Some(Value::Object(accounts)) = layer.pointer_mut("/varchive/user_map") else {
        return;
    };
    for account in accounts.values_mut().filter(|a| a.is_string()) {
        *account = json!({"v_id": account.take(), "account_path": ""});
    }
}

/// `layer`를 `base` 위에 얹는다. 얹었을 때 설정으로 읽히는 값만 받는다.
fn merge_layer(base: &mut Value, layer: Value, path: &str, reads: &dyn Fn(&Value) -> bool) {
    let Value::Object(layer) = layer else { return };
    for (key, value) in layer {
        let path = format!("{path}/{key}");
        let with = |child: Value| {
            let mut next = base.clone();
            next[key.as_str()] = child;
            next
        };
        let old = base.get(&key).filter(|old| old.is_object());
        let mut next = with(value.clone());
        // 객체는 기존 값과 합치거나, 통째로 안 읽힐 때 읽히는 부분만 받는다.
        if value.is_object() && (old.is_some() || !reads(&next)) {
            let mut child = old.cloned().unwrap_or_else(empty_object);
            merge_layer(&mut child, value, &path, &|child| {
                reads(&with(child.clone()))
            });
            next = with(child);
        }
        if reads(&next) {
            *base = next;
        } else {
            eprintln!("[Settings] {path} has a wrong value; the default is used");
        }
    }
}

fn load_json_object(path: &Path) -> Value {
    read_json_object(path).unwrap_or_else(|error| {
        eprintln!("[Settings] {error}");
        empty_object()
    })
}

/// 읽지 못한 사용자 설정은 다음 저장이 덮어쓰지 않도록 `settings.user.json.bad`로 옮겨 둔다.
fn load_user_layer(path: &Path) -> Value {
    read_json_object(path).unwrap_or_else(|error| {
        let moved = fs::rename(path, path.with_extension("json.bad"));
        eprintln!("[Settings] {error}; moved to settings.user.json.bad: {moved:?}");
        empty_object()
    })
}

/// 없는 파일은 빈 설정이다. 편집기가 앞에 붙인 BOM은 떼고 읽는다.
fn read_json_object(path: &Path) -> Result<Value, String> {
    let name = path.file_name().unwrap_or_default().to_string_lossy();
    let text = match fs::read_to_string(path) {
        Ok(text) => text,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(empty_object()),
        Err(e) => return Err(format!("cannot read {name}: {e}")),
    };
    serde_json::from_str::<Map<String, Value>>(text.trim_start_matches('\u{feff}'))
        .map(Value::Object)
        .map_err(|e| format!("cannot read {name}: {e}"))
}

fn object_or_empty(value: Value) -> Map<String, Value> {
    match value {
        Value::Object(map) => map,
        _ => Map::new(),
    }
}

fn empty_object() -> Value {
    Value::Object(Map::new())
}

const SCALES: &[f64] = &[0.75, 1.0, 1.25, 1.5];
const TARGET_RATES: &[f64] = &[97.0, 99.0, 99.5, 100.0];
const AUTO_UPLOAD_DELAYS: &[f64] = &[0.0, 3.0];
const LANGUAGES: &[&str] = &["auto", "ko", "en", "ja"];

/// 형식은 맞지만 화면이 다룰 수 없는 값을 다룰 수 있는 범위로 옮긴다.
pub fn normalize_settings(settings: &mut Value) {
    if let Some(language) = settings.get_mut("language") {
        if !language.as_str().is_some_and(|l| LANGUAGES.contains(&l)) {
            *language = json!("auto");
        }
    }
    let mut adjust = |path: &str, fit: &dyn Fn(f64) -> Value| {
        if let Some(value) = settings.pointer_mut(path) {
            if let Some(number) = value.as_f64() {
                *value = fit(number);
            }
        }
    };
    let level = |v: f64| json!(v.clamp(0.0, 29.0) as u64);
    let percent = |v: f64| json!(v.clamp(0.0, 100.0));
    adjust("/overlay/scale", &|v| json!(closest(SCALES, v)));
    adjust("/overlay/base_opacity", &|v| json!(v.clamp(0.1, 1.0)));
    adjust("/jacket_matcher/similarity_threshold", &|v| {
        json!(v.clamp(0.0, 1.0))
    });
    adjust("/varchive/auto_upload/delay_sec", &|v| {
        json!(closest(AUTO_UPLOAD_DELAYS, v) as u64)
    });
    adjust("/sync_filter/min_level_idx", &level);
    adjust("/sync_filter/max_level_idx", &level);
    adjust("/sync_filter/min_rate", &percent);
    adjust("/sync_filter/max_rate", &percent);
    adjust("/recommend/target_rate", &|v| {
        json!(closest(TARGET_RATES, v))
    });
    adjust("/ipc/port", &|v| match v as u64 {
        port @ 1024..=65535 => json!(port),
        _ => json!(IpcSettings::default().port),
    });
}

fn closest(allowed: &[f64], value: f64) -> f64 {
    let distance = |a: &f64| (a - value).abs();
    allowed
        .iter()
        .copied()
        .min_by(|a, b| distance(a).total_cmp(&distance(b)))
        .unwrap_or(value)
}

pub fn diff_settings(base: &Value, current: &Value) -> Value {
    let mut diff = Map::new();
    let Value::Object(base_map) = base else {
        return current.clone();
    };
    let Value::Object(current_map) = current else {
        return current.clone();
    };

    for (key, val) in current_map {
        match base_map.get(key) {
            None => {
                diff.insert(key.clone(), val.clone());
            }
            Some(base_val) => {
                if let (Value::Object(base_obj), Value::Object(val_obj)) = (base_val, val) {
                    let sub_diff = diff_settings(
                        &Value::Object(base_obj.clone()),
                        &Value::Object(val_obj.clone()),
                    );
                    if let Value::Object(sub_map) = &sub_diff {
                        if !sub_map.is_empty() {
                            diff.insert(key.clone(), sub_diff);
                        }
                    }
                } else if base_val != val {
                    diff.insert(key.clone(), val.clone());
                }
            }
        }
    }
    Value::Object(diff)
}

pub fn save_user_settings_to_path(
    settings_user_json: impl AsRef<Path>,
    diff: &Value,
) -> std::io::Result<()> {
    let settings_user_json = settings_user_json.as_ref();
    if let Some(parent) = settings_user_json.parent() {
        fs::create_dir_all(parent)?;
    }

    let text = serde_json::to_string_pretty(diff).unwrap_or_else(|_| "{}".to_string());
    let tmp_path = settings_user_json.with_extension("json.tmp");
    fs::write(&tmp_path, &text)?;
    if let Err(e) = fs::rename(&tmp_path, settings_user_json) {
        // Fallback on Windows if target already exists and atomic rename fails
        let _ = fs::remove_file(settings_user_json);
        fs::rename(&tmp_path, settings_user_json).map_err(|_| e)?;
    }
    Ok(())
}

#[cfg(test)]
mod tests;

// 기본값은 아래의 `Default` 하나에만 적는다. 파일에 없는 값은 serde가 여기서 가져온다.

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct Settings {
    pub window_tracker: WindowTrackerSettings,
    pub screen_capture: ScreenCaptureSettings,
    pub debug_window: DebugWindowSettings,
    pub overlay: OverlaySettings,
    pub jacket_matcher: JacketMatcherSettings,
    pub app_update: AppUpdateSettings,
    pub varchive: VArchiveSettings,
    pub sync_filter: SyncFilterSettings,
    pub recommend_provider: RecommendProviderSettings,
    pub recommend: RecommendSettings,
    pub ipc: IpcSettings,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct WindowTrackerSettings {
    pub window_title: String,
}

impl Default for WindowTrackerSettings {
    fn default() -> Self {
        Self {
            window_title: "DJMAX RESPECT V".to_string(),
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct ScreenCaptureSettings {
    pub idle_sleep_sec: f64,
    pub active_sleep_ms: u64,
    pub background_sleep_ms: u64,
    pub engine: String,
    pub content_protected: bool,
    pub enable_gpu_atlas: bool,
    pub hdr_sdr_white_level: Option<f32>,
}

impl Default for ScreenCaptureSettings {
    fn default() -> Self {
        Self {
            idle_sleep_sec: 0.5,
            active_sleep_ms: 120,
            background_sleep_ms: 500,
            engine: "auto".to_string(),
            content_protected: true,
            enable_gpu_atlas: true,
            hdr_sdr_white_level: None,
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct DebugWindowSettings {
    pub max_lines: usize,
    pub title: String,
}

impl Default for DebugWindowSettings {
    fn default() -> Self {
        Self {
            max_lines: 500,
            title: "Overmax Debug Log".to_string(),
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct OverlaySettings {
    pub base_opacity: f64,
    pub scale: f64,
    pub lite_mode: bool,
    pub always_visible: bool,
    pub position: OverlayPosition,
}

impl Default for OverlaySettings {
    fn default() -> Self {
        Self {
            base_opacity: 0.8,
            scale: 1.0,
            lite_mode: false,
            always_visible: false,
            position: OverlayPosition::default(),
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct OverlayPosition {
    pub snap: String,
    pub x: Option<f64>,
    pub y: Option<f64>,
}

impl Default for OverlayPosition {
    fn default() -> Self {
        Self {
            snap: "manual".to_string(),
            x: None,
            y: None,
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct JacketMatcherSettings {
    pub db_path: String,
    pub similarity_threshold: f64,
}

impl Default for JacketMatcherSettings {
    fn default() -> Self {
        Self {
            db_path: "cache/image_index.db".to_string(),
            similarity_threshold: 0.65,
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct AppUpdateSettings {
    pub enabled: bool,
    pub owner: String,
    pub repo: String,
    pub asset_name: String,
    pub linux_asset_name: String,
    pub latest_release_url: String,
}

impl Default for AppUpdateSettings {
    fn default() -> Self {
        Self {
            enabled: true,
            owner: "orphera".to_string(),
            repo: "overmax".to_string(),
            asset_name: "overmax.zip".to_string(),
            linux_asset_name: "overmax-linux-x86_64.tar.gz".to_string(),
            latest_release_url: String::new(),
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct VArchiveSettings {
    pub songs_api_url: String,
    pub dlcs_api_url: String,
    pub dlcs_cache_path: String,
    pub cache_path: String,
    pub cache_ttl_sec: u64,
    pub download_timeout_sec: u64,
    pub user_map: std::collections::HashMap<String, VArchiveUserMap>,
    pub auto_upload: VArchiveAutoUploadSettings,
}

impl Default for VArchiveSettings {
    fn default() -> Self {
        Self {
            songs_api_url: "https://v-archive.net/db/v2/songs.json".to_string(),
            dlcs_api_url: "https://v-archive.net/db/dlcs.json".to_string(),
            dlcs_cache_path: "cache/dlcs.json".to_string(),
            cache_path: "cache/songs.json".to_string(),
            cache_ttl_sec: 86400,
            download_timeout_sec: 10,
            user_map: std::collections::HashMap::new(),
            auto_upload: VArchiveAutoUploadSettings::default(),
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct VArchiveUserMap {
    pub v_id: Option<String>,
    pub account_path: Option<String>,
}

/// 자동 업로드가 동작하는 씬 범위.
#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq, Default)]
#[serde(rename_all = "snake_case")]
pub enum AutoUploadScope {
    #[default]
    ResultOnly,
    SelectAndResult,
}

/// V-Archive 자동 업로드 설정. 기본 OFF (원칙: 명시적 동의).
#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct VArchiveAutoUploadSettings {
    pub enabled: bool,
    pub scope: AutoUploadScope,
    /// 기록 값이 마지막으로 변한 뒤 업로드까지 기다리는 시간(초).
    pub delay_sec: u64,
}

impl Default for VArchiveAutoUploadSettings {
    fn default() -> Self {
        Self {
            enabled: false,
            scope: AutoUploadScope::default(),
            delay_sec: 3,
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct SyncFilterSettings {
    pub open: bool,

    pub mode_4b: bool,
    pub mode_5b: bool,
    pub mode_6b: bool,
    pub mode_8b: bool,

    pub diff_nm: bool,
    pub diff_hd: bool,
    pub diff_mx: bool,
    pub diff_sc: bool,

    pub min_level_idx: usize,
    pub max_level_idx: usize,

    pub min_rate: f64,
    pub max_rate: f64,

    pub require_mc_not_on_varchive: bool,
    pub exclude_unuploaded: bool,
}

impl Default for SyncFilterSettings {
    fn default() -> Self {
        Self {
            open: false,
            mode_4b: true,
            mode_5b: true,
            mode_6b: true,
            mode_8b: true,
            diff_nm: true,
            diff_hd: true,
            diff_mx: true,
            diff_sc: true,
            min_level_idx: 0,
            max_level_idx: 29,
            min_rate: 0.0,
            max_rate: 100.0,
            require_mc_not_on_varchive: false,
            exclude_unuploaded: false,
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Default)]
#[serde(default)]
pub struct RecommendProviderSettings {
    pub enabled: bool,
    pub url: Option<String>,
    pub name: Option<String>,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct RecommendSettings {
    pub smart_recommend: bool,
    pub target_rate: f64,
}

impl Default for RecommendSettings {
    fn default() -> Self {
        Self {
            smart_recommend: true,
            target_rate: 99.0,
        }
    }
}

/// 권장 포트 대역 (양 OS 임시 포트 범위 밖 안전 구간)
pub const IPC_PORT_BAND: std::ops::RangeInclusive<u16> = 30100..=30199;

/// 외부 연동(IPC) 서버 설정. 기본 OFF (원칙: 명시적 동의).
#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct IpcSettings {
    pub enabled: bool,
    pub port: u16,
}

impl Default for IpcSettings {
    fn default() -> Self {
        Self {
            enabled: false,
            port: 30110,
        }
    }
}

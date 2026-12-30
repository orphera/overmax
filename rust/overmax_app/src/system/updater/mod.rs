pub mod version;

#[cfg(target_os = "linux")]
mod linux;
#[cfg(target_os = "windows")]
mod windows;

#[cfg(target_os = "linux")]
pub use linux::{check_and_apply_update_blocking, notify_previous_update};
#[cfg(target_os = "windows")]
pub use windows::{check_and_apply_update_blocking, notify_previous_update};

/// `settings.json`의 `app_update`에 환경 변수를 얹은 것. 기본값은 `AppUpdateSettings`에 있다.
#[derive(Debug, Clone)]
pub struct AppUpdateConfig {
    pub enabled: bool,
    pub owner: String,
    pub repo: String,
    pub asset_name: String,
    pub linux_asset_name: String,
    pub latest_release_url: Option<String>,
}

impl AppUpdateConfig {
    pub fn from_settings(settings: &overmax_data::Settings) -> Self {
        let u = &settings.app_update;
        let or_none = |s: &str| Some(s.trim().to_string()).filter(|s| !s.is_empty());
        let mut c = Self {
            enabled: u.enabled,
            owner: u.owner.clone(),
            repo: u.repo.clone(),
            asset_name: u.asset_name.clone(),
            linux_asset_name: or_none(&u.linux_asset_name)
                .unwrap_or_else(|| overmax_data::AppUpdateSettings::default().linux_asset_name),
            latest_release_url: or_none(&u.latest_release_url),
        };
        if let Ok(ov) = std::env::var("OVERMAX_UPDATE_LATEST_URL") {
            let t = ov.trim();
            if !t.is_empty() {
                c.latest_release_url = Some(t.to_string());
            }
        }
        c
    }
}

pub fn app_version() -> &'static str {
    env!("CARGO_PKG_VERSION")
}

pub fn main_exe_name() -> String {
    std::env::var("OVERMAX_MAIN_EXE")
        .unwrap_or_else(|_| format!("overmax{}", std::env::consts::EXE_SUFFIX))
}

pub fn is_self_update_supported() -> bool {
    #[cfg(feature = "store")]
    {
        false
    }
    #[cfg(not(feature = "store"))]
    {
        #[cfg(target_os = "windows")]
        {
            !overmax_data::is_running_in_msix_package()
        }
        #[cfg(not(target_os = "windows"))]
        {
            true
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn app_version_is_valid_semver() {
        let v = app_version();
        assert!(!v.is_empty());
        let parts: Vec<&str> = v.split('.').collect();
        assert!(parts.len() >= 2);
    }

    #[test]
    fn app_update_config_from_settings() {
        let val = json!({
            "app_update": {
                "enabled": false,
                "owner": "test_owner",
                "repo": "test_repo",
                "asset_name": "custom.zip"
            }
        });
        let settings: overmax_data::Settings = serde_json::from_value(val).unwrap();
        let cfg = AppUpdateConfig::from_settings(&settings);
        assert!(!cfg.enabled);
        assert_eq!(cfg.owner, "test_owner");
        assert_eq!(cfg.repo, "test_repo");
        assert_eq!(cfg.asset_name, "custom.zip");
    }

    #[test]
    fn self_update_supported_returns_boolean_without_panic() {
        let _supported = is_self_update_supported();
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn linux_asset_name_is_backward_compatible_and_overridable() {
        let legacy = serde_json::from_value(json!({"app_update": {"enabled": true}}))
            .expect("legacy settings");
        assert_eq!(
            AppUpdateConfig::from_settings(&legacy).linux_asset_name,
            "overmax-linux-x86_64.tar.gz"
        );

        let custom = serde_json::from_value(
            json!({"app_update": {"enabled": true, "linux_asset_name": "custom.tgz"}}),
        )
        .expect("custom settings");
        assert_eq!(
            AppUpdateConfig::from_settings(&custom).linux_asset_name,
            "custom.tgz"
        );
    }
}

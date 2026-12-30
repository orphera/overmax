//! 문제 제보용 진단 정보 zip 내보내기.
//!
//! 로그, 디버그 창의 줄, 실행 환경, 사용자 설정을 하나의 zip으로 묶는다. 계정·경로처럼 플레이어를 특정할 수 있는
//! 값은 묶기 전에 가린다.

use std::fs::{self, File};
use std::io::{self, Write};
use std::path::Path;

use overmax_data::AppPaths;
use serde_json::Value;
use zip::write::SimpleFileOptions;
use zip::ZipWriter;

use super::log_file;

/// 저장 대화상자 기본 파일 이름
pub fn default_file_name() -> String {
    format!("overmax-diagnostics-{}.zip", log_file::file_stamp())
}

/// `dest`에 진단 zip을 만든다. `debug_log`는 디버그 창에 지금 있는 줄이고, 파일로는 남지 않는다.
pub fn export(paths: &AppPaths, debug_log: &str, dest: &Path) -> io::Result<()> {
    let masker = Masker::from_env();
    let mut zip = ZipWriter::new(File::create(dest)?);
    let mut add = |name: &str, text: &str| -> io::Result<()> {
        zip.start_file(name, SimpleFileOptions::default())?;
        zip.write_all(masker.mask(text).as_bytes())
    };

    add("system.txt", &system_info(paths))?;
    add("debug-window.log", debug_log)?;
    if let Ok(raw) = fs::read_to_string(paths.settings_user_json()) {
        add("settings.user.json", &mask_settings(&raw))?;
    }

    let log_dir = log_file::log_dir(paths.data_dir());
    if let Ok(entries) = fs::read_dir(&log_dir) {
        let mut logs: Vec<_> = entries
            .filter_map(|e| e.ok().map(|e| e.path()))
            .filter(|p| log_file::is_log_file(p))
            .collect();
        logs.sort();
        for path in logs {
            let Some(name) = path.file_name().and_then(|n| n.to_str()) else {
                continue;
            };
            // 하나를 읽지 못해도 나머지는 담고, 읽지 못한 이유를 그 자리에 적는다.
            let text = match fs::read(&path) {
                Ok(bytes) => String::from_utf8_lossy(&bytes).into_owned(),
                Err(error) => format!("<읽지 못함: {error}>"),
            };
            add(&format!("logs/{name}"), &text)?;
        }
    }

    zip.finish()?;
    Ok(())
}

fn system_info(paths: &AppPaths) -> String {
    let exe = std::env::current_exe()
        .map(|p| p.display().to_string())
        .unwrap_or_default();
    format!(
        "version: {}\nos: {} {}\nportable: {}\nexe: {exe}\ndata_dir: {}\n",
        env!("CARGO_PKG_VERSION"),
        std::env::consts::OS,
        std::env::consts::ARCH,
        paths.is_portable(),
        paths.data_dir().display(),
    )
}

/// V-Archive 계정 매핑(`varchive.user_map`)은 Steam ID와 계정 파일 경로를 담고 있어 개수만 남긴다.
fn mask_settings(raw: &str) -> String {
    let Ok(mut value) = serde_json::from_str::<Value>(raw) else {
        return "<settings.user.json: JSON 파싱 실패>".to_string();
    };
    if let Some(map) = value
        .get_mut("varchive")
        .and_then(|v| v.get_mut("user_map"))
    {
        let count = map.as_object().map_or(0, |m| m.len());
        *map = Value::String(format!("<{count} entries redacted>"));
    }
    serde_json::to_string_pretty(&value).unwrap_or_default()
}

/// 자유 텍스트에서 홈 디렉터리·사용자 이름·Steam ID를 가린다.
struct Masker {
    home: Option<String>,
    user: Option<String>,
}

impl Masker {
    fn from_env() -> Self {
        let home = std::env::var("USERPROFILE")
            .or_else(|_| std::env::var("HOME"))
            .ok();
        let user = std::env::var("USERNAME")
            .or_else(|_| std::env::var("USER"))
            .ok();
        Self::new(home, user)
    }

    fn new(home: Option<String>, user: Option<String>) -> Self {
        let keep = |s: &String| s.trim().len() >= 3;
        Self {
            home: home.filter(keep),
            user: user.filter(keep),
        }
    }

    fn mask(&self, text: &str) -> String {
        let mut out = text.to_string();
        if let Some(home) = &self.home {
            out = out.replace(home.as_str(), "~");
            // JSON 문자열은 역슬래시가 이스케이프되어 있다.
            out = out.replace(&home.replace('\\', "\\\\"), "~");
        }
        if let Some(user) = &self.user {
            out = out.replace(user.as_str(), "<user>");
        }
        mask_steam_ids(&out)
    }
}

/// SteamID64(7656119로 시작하는 17자리 숫자)를 가린다.
fn mask_steam_ids(text: &str) -> String {
    let bytes = text.as_bytes();
    let mut out = String::with_capacity(text.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i].is_ascii_digit() && (i == 0 || !bytes[i - 1].is_ascii_digit()) {
            let end = bytes[i..]
                .iter()
                .position(|b| !b.is_ascii_digit())
                .map_or(bytes.len(), |n| i + n);
            let run = &text[i..end];
            if run.len() == 17 && run.starts_with("7656119") {
                out.push_str("<steamid>");
            } else {
                out.push_str(run);
            }
            i = end;
        } else {
            let ch = text[i..].chars().next().unwrap_or_default();
            out.push(ch);
            i += ch.len_utf8();
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn masks_home_user_and_steam_id() {
        let masker = Masker::new(Some(r"C:\Users\alice".into()), Some("alice".into()));
        let text = r#"open C:\Users\alice\x.db; json "C:\\Users\\alice\\y"; id 76561198000000001 n 1234 by alice"#;
        assert_eq!(
            masker.mask(text),
            r#"open ~\x.db; json "~\\y"; id <steamid> n 1234 by <user>"#
        );
    }

    #[test]
    fn redacts_varchive_user_map() {
        let raw = r#"{"language":"ko","varchive":{"user_map":{"76561198000000001":{"account_path":"a"}}}}"#;
        let masked = mask_settings(raw);
        assert!(masked.contains("<1 entries redacted>"));
        assert!(!masked.contains("account_path"));
        assert!(masked.contains("\"language\": \"ko\""));
    }

    #[test]
    fn an_unreadable_log_does_not_stop_the_export() {
        let temp = tempfile::tempdir().expect("tempdir");
        let paths = AppPaths::new_portable(temp.path());
        fs::write(paths.settings_user_json(), r#"{"language":"ko"}"#).expect("settings");
        let logs = log_file::log_dir(paths.data_dir());
        // 로그 파일과 이름이 같은 폴더는 읽을 수 없다.
        fs::create_dir_all(logs.join("overmax-20261126-000000.log")).expect("unreadable");
        fs::write(logs.join("overmax-20261127-000000.log"), "hello").expect("log");

        let dest = temp.path().join("out.zip");
        let debug_log = "[Main] Steam 76561198000000001";
        export(&paths, debug_log, &dest).expect("export");

        let mut archive = zip::ZipArchive::new(File::open(&dest).expect("open")).expect("zip");
        let mut names: Vec<String> = archive
            .file_names()
            .map(|name| name.expect("name").into_owned())
            .collect();
        names.sort();
        assert_eq!(
            names,
            [
                "debug-window.log",
                "logs/overmax-20261126-000000.log",
                "logs/overmax-20261127-000000.log",
                "settings.user.json",
                "system.txt"
            ]
        );
        let mut read = |name: &str| {
            let entry = archive.by_name(name).expect("entry");
            io::read_to_string(entry).expect("text")
        };
        assert!(read("logs/overmax-20261126-000000.log").starts_with("<읽지 못함"));
        assert_eq!(read("logs/overmax-20261127-000000.log"), "hello");
        assert_eq!(read("debug-window.log"), "[Main] Steam <steamid>");
    }
}

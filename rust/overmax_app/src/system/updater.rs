//! GitHub 릴리스로 앱을 업데이트한다. 실행 파일만 바꾸고 설정과 기록은 건드리지 않는다.

use overmax_data::AppUpdateSettings;
use self_update::backends::github::{Update, UpdateBuilder};
use self_update::version::bump_is_greater;
use std::sync::mpsc;
use std::time::Duration;

const APP_VERSION: &str = env!("CARGO_PKG_VERSION");

#[cfg(windows)]
const BIN_PATH_IN_ARCHIVE: &str = "overmax.exe";
#[cfg(not(windows))]
const BIN_PATH_IN_ARCHIVE: &str = "overmax/overmax";

/// 확인을 기다리는 동안 앱이 뜨지 않으므로, 넘으면 이번에는 건너뛴다.
const CHECK_TIMEOUT: Duration = Duration::from_secs(5);

/// 스토어로 설치한 앱은 스토어가 업데이트한다.
pub fn is_self_update_supported() -> bool {
    !cfg!(feature = "store") && !overmax_data::is_running_in_msix_package()
}

/// 새 버전이 있으면 물어보고 설치한다. 설치했으면 `true`이고, 앱을 다시 켜야 한다.
pub fn install_update(settings: &AppUpdateSettings) -> bool {
    if skip_by_policy() {
        eprintln!("[AppUpdater] 개발/스킵 모드에서는 자동 패치를 건너뜁니다.");
        return false;
    }
    if !settings.enabled {
        return false;
    }
    let check = newer_version_within(CHECK_TIMEOUT, updater(settings, APP_VERSION), APP_VERSION);
    let latest = match check {
        Ok(Some(latest)) => latest,
        Ok(None) => {
            eprintln!("[AppUpdater] 최신 버전 유지 중: {APP_VERSION}");
            return false;
        }
        Err(error) => {
            eprintln!("[AppUpdater] 업데이트 확인 실패: {error}");
            return false;
        }
    };
    if !ask(&latest) {
        eprintln!("[AppUpdater] 사용자가 이번 실행의 자동 패치를 취소했습니다.");
        return false;
    }

    eprintln!("[AppUpdater] 새 버전 감지: {APP_VERSION} -> {latest}. 업데이트 진행...");
    match install(updater(settings, APP_VERSION), &latest) {
        Ok(installed) => {
            eprintln!("[AppUpdater] 업데이트 끝. 설치함: {installed}");
            installed
        }
        Err(error) => {
            eprintln!("[AppUpdater] 업데이트 실패: {error}");
            show_error(&error.to_string());
            false
        }
    }
}

/// 개발 중에 내 파일이 릴리스로 바뀌지 않게 한다.
fn skip_by_policy() -> bool {
    !is_self_update_supported()
        || cfg!(debug_assertions)
        || std::env::var("OVERMAX_SKIP_APP_UPDATE")
            .is_ok_and(|value| value == "1" || value.eq_ignore_ascii_case("true"))
}

fn updater(settings: &AppUpdateSettings, current: &str) -> UpdateBuilder {
    let asset = if cfg!(windows) {
        &settings.asset_name
    } else {
        &settings.linux_asset_name
    };
    let mut builder = Update::configure();
    builder
        .repo_owner(&settings.owner)
        .repo_name(&settings.repo)
        .bin_name("overmax")
        .bin_path_in_archive(BIN_PATH_IN_ARCHIVE)
        .target("")
        .identifier(asset)
        .current_version(current)
        .no_confirm(true)
        .show_download_progress(false);
    builder
}

/// 라이브러리는 기다리는 시간을 정할 수 없어 다른 스레드에서 묻는다.
fn newer_version_within(
    timeout: Duration,
    builder: UpdateBuilder,
    current: &'static str,
) -> Result<Option<String>, String> {
    let (answer_tx, answer_rx) = mpsc::channel();
    std::thread::spawn(move || {
        let answer = newer_version(&builder, current).map_err(|error| error.to_string());
        let _ = answer_tx.send(answer);
    });
    answer_rx
        .recv_timeout(timeout)
        .unwrap_or_else(|_| Err(format!("{timeout:?} 안에 답이 없습니다")))
}

/// 가장 최신 정식 릴리스가 `current`보다 새것이면 그 버전.
fn newer_version(
    builder: &UpdateBuilder,
    current: &str,
) -> self_update::errors::Result<Option<String>> {
    let latest = builder.build()?.get_latest_release()?.version;
    Ok(bump_is_greater(current, &latest)?.then_some(latest))
}

/// 버전을 정해 주지 않으면 라이브러리가 목록에서 다른 버전을 고를 수 있다.
fn install(mut builder: UpdateBuilder, version: &str) -> self_update::errors::Result<bool> {
    builder.target_version_tag(&format!("v{version}"));
    Ok(builder.build()?.update()?.updated())
}

fn ask(latest: &str) -> bool {
    rfd::MessageDialog::new()
        .set_title("Overmax Update")
        .set_description(crate::t!(
            "sys-update-prompt-dialog",
            current = APP_VERSION,
            latest = latest
        ))
        .set_level(rfd::MessageLevel::Info)
        .set_buttons(rfd::MessageButtons::YesNo)
        .show()
        == rfd::MessageDialogResult::Yes
}

fn show_error(error: &str) {
    let _ = rfd::MessageDialog::new()
        .set_title("Overmax Update Error")
        .set_description(crate::t!("sys-update-error-dialog", error = error))
        .set_level(rfd::MessageLevel::Error)
        .set_buttons(rfd::MessageButtons::Ok)
        .show();
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    use std::io::{Read, Write};
    use std::net::TcpListener;
    use std::path::Path;

    /// 배포 파일과 같은 모양의 압축 파일. 안의 실행 파일은 `content`다.
    #[cfg(windows)]
    fn archive(root: &Path, content: &[u8]) -> Vec<u8> {
        let path = root.join("overmax.zip");
        let mut zip = zip::ZipWriter::new(fs::File::create(&path).unwrap());
        zip.start_file(
            BIN_PATH_IN_ARCHIVE,
            zip::write::SimpleFileOptions::default(),
        )
        .unwrap();
        zip.write_all(content).unwrap();
        zip.finish().unwrap();
        fs::read(path).unwrap()
    }

    #[cfg(not(windows))]
    fn archive(root: &Path, content: &[u8]) -> Vec<u8> {
        use std::os::unix::fs::PermissionsExt;
        let bin = root.join("payload").join(BIN_PATH_IN_ARCHIVE);
        fs::create_dir_all(bin.parent().unwrap()).unwrap();
        fs::write(&bin, content).unwrap();
        fs::set_permissions(&bin, fs::Permissions::from_mode(0o755)).unwrap();
        let path = root.join("overmax.tar.gz");
        run_tar(&["-czf"], &path, &root.join("payload"), Some("overmax"));
        fs::read(path).unwrap()
    }

    #[cfg(not(windows))]
    fn run_tar(args: &[&str], archive: &Path, dir: &Path, entry: Option<&str>) {
        let mut tar = std::process::Command::new("tar");
        tar.args(args).arg(archive).arg("-C").arg(dir).args(entry);
        assert!(tar.status().unwrap().success());
    }

    /// 새 실행 파일의 내용과 그것을 담은 배포 파일. Linux 배포 스크립트
    /// (`scripts/package-linux.sh`)는 실제 배포 파일을 환경 변수로 준다.
    fn packaged(root: &Path) -> (Vec<u8>, Vec<u8>) {
        #[cfg(not(windows))]
        if let Some(path) = std::env::var_os("OVERMAX_LINUX_UPDATE_SMOKE_ARCHIVE") {
            run_tar(&["-xzf"], Path::new(&path), root, None);
            let content = fs::read(root.join(BIN_PATH_IN_ARCHIVE)).unwrap();
            return (content, fs::read(path).unwrap());
        }
        let content = b"new-binary".to_vec();
        let packed = archive(root, &content);
        (content, packed)
    }

    fn release(base: &str, version: &str) -> serde_json::Value {
        let settings = AppUpdateSettings::default();
        let asset = |name: String| serde_json::json!({"name": name, "url": format!("{base}/asset/{version}")});
        serde_json::json!({
            "tag_name": format!("v{version}"),
            "name": version,
            "created_at": "2026-08-11T00:00:00Z",
            "assets": [asset(settings.asset_name), asset(settings.linux_asset_name)],
        })
    }

    /// 릴리스 서버를 흉내 낸다. `versions`는 새것부터이고 `latest`는 최신 정식 버전이다.
    fn serve(
        versions: &'static [&'static str],
        latest: &'static str,
        asset: impl Fn(&str) -> Vec<u8> + Send + 'static,
    ) -> String {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let base = format!("http://{}", listener.local_addr().unwrap());
        let url = base.clone();
        std::thread::spawn(move || {
            for stream in listener.incoming() {
                let mut stream = stream.unwrap();
                let mut request = [0u8; 4096];
                let read = stream.read(&mut request).unwrap();
                let request = String::from_utf8_lossy(&request[..read]).into_owned();
                let path = request.split(' ').nth(1).unwrap();
                let body = if let Some(version) = path.strip_prefix("/asset/") {
                    asset(version)
                } else if path.ends_with("/releases/latest") {
                    release(&url, latest).to_string().into_bytes()
                } else if let Some((_, version)) = path.split_once("/releases/tags/v") {
                    release(&url, version).to_string().into_bytes()
                } else {
                    let all: Vec<_> = versions.iter().map(|v| release(&url, v)).collect();
                    serde_json::Value::from(all).to_string().into_bytes()
                };
                let length = body.len();
                write!(
                    stream,
                    "HTTP/1.1 200 OK\r\nContent-Length: {length}\r\nConnection: close\r\n\r\n"
                )
                .unwrap();
                stream.write_all(&body).unwrap();
            }
        });
        base
    }

    fn builder(base: &str, current: &str, bin: &Path) -> UpdateBuilder {
        let mut builder = updater(&AppUpdateSettings::default(), current);
        builder.with_url(base).bin_install_path(bin);
        builder
    }

    #[test]
    fn asks_only_about_a_newer_official_release() {
        let base = serve(&[], "0.3.3", |_| Vec::new());
        for (current, expected) in [
            ("0.3.2", Some("0.3.3")),
            // 미리보기를 쓰는 사람에게는 정식 버전이 새것이고, 그보다 낮은 버전은 아니다.
            ("0.3.3-preview1", Some("0.3.3")),
            ("0.3.3", None),
            ("0.3.4-preview1", None),
            ("0.4.0", None),
        ] {
            let builder = builder(&base, current, Path::new("unused"));
            let newer = newer_version(&builder, current).unwrap();
            assert_eq!(newer.as_deref(), expected, "{current}");
        }
    }

    #[test]
    fn a_silent_server_does_not_hold_the_app() {
        // 접속은 되지만 아무도 답하지 않는다.
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let base = format!("http://{}", listener.local_addr().unwrap());
        let builder = builder(&base, "0.4.2", Path::new("unused"));
        let started = std::time::Instant::now();
        assert!(newer_version_within(Duration::from_millis(100), builder, "0.4.2").is_err());
        assert!(started.elapsed() < Duration::from_secs(5));
    }

    #[test]
    fn update_replaces_only_the_program() {
        let root = tempfile::tempdir().unwrap();
        let (expected, packed) = packaged(root.path());

        let installed = root.path().join("install");
        fs::create_dir_all(installed.join("cache")).unwrap();
        let bin = installed.join("overmax");
        fs::write(&bin, b"old-binary").unwrap();
        fs::write(installed.join("settings.user.json"), b"user-settings").unwrap();
        fs::write(installed.join("cache/record.db"), b"user-records").unwrap();

        // 물어본 것은 0.5.0이다. 가까운 0.4.3도, 더 새것인 미리보기도 설치하면 안 된다.
        let versions = &["0.6.0-preview1", "0.5.0", "0.4.3"];
        let base = serve(versions, "0.5.0", move |version| {
            assert_eq!(version, "0.5.0");
            packed.clone()
        });
        let builder = builder(&base, "0.4.2", &bin);
        let latest = newer_version(&builder, "0.4.2").unwrap().unwrap();
        assert!(install(builder, &latest).unwrap());

        assert_eq!(fs::read(&bin).unwrap(), expected);
        #[cfg(not(windows))]
        {
            use std::os::unix::fs::PermissionsExt;
            assert_ne!(fs::metadata(&bin).unwrap().permissions().mode() & 0o111, 0);
        }
        let kept = |path: &str| fs::read(installed.join(path)).unwrap();
        assert_eq!(kept("settings.user.json"), b"user-settings");
        assert_eq!(kept("cache/record.db"), b"user-records");
    }
}

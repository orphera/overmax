use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::Arc;
use std::time::{Duration, SystemTime};

use crate::community::client::VArchiveDB;
use crate::community::sheet_meta::{
    AssistMeta, GoldMeta, PatternMetaEntry, PatternSheetMeta, PatternSheetMetaItem,
};
use crate::config::paths::AppPaths;
use crate::config::settings::{Settings, VArchiveSettings};
use crate::gateway::asset_download::{
    download_asset_bytes, download_asset_text, fetch_github_release_asset_url,
};
use crate::replace_file::replace_file;
use crate::store::image_index::ImageIndexDb;
use overmax_core::{Difficulty, Mode};
use serde::de::DeserializeOwned;

const IMAGE_DB_OWNER: &str = "orphera";
const IMAGE_DB_REPO: &str = "overmax-image-db";
const IMAGE_DB_ASSET: &str = "image_index.db";
const IMAGE_DB_VERSION: &str = "image_db_version.txt";
const SHEET_ID: &str = "1ks1dwJyNjkAXYtQ_6UZIeNOCGOmhf2jMbakpTcJm9rw";
const DAY: Duration = Duration::from_secs(60 * 60 * 24);

const SHEET_GIDS: &[(Mode, &str)] = &[
    (Mode::B4, "979055934"),
    (Mode::B5, "112529029"),
    (Mode::B6, "2010625608"),
    (Mode::B8, "1833696991"),
];

type BoxError = Box<dyn std::error::Error + Send + Sync>;
type LogFn<'a> = &'a mut dyn FnMut(String);

/// 뒤에서 새로 받은 것. 바뀌지 않은 것은 `None`.
struct CacheUpdate {
    data: Option<(VArchiveDB, PatternSheetMeta)>,
    /// `image_index.db` 파일이 새 버전으로 교체됨 (이미 메모리에 로드된 인덱스는 낡은 상태)
    image_index: bool,
}
/// `StartupCacheManager::poll_updates`가 이번 호출에서 반영한 갱신 종류.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct PolledUpdates {
    /// `varchive_db` 또는 `sheet_meta`가 교체됨
    pub data: bool,
    /// `image_index.db`가 교체됨 — 호출자가 인덱스 소비자에게 재로드를 알려야 함
    pub image_index: bool,
}

pub struct StartupCacheManager {
    rx: Receiver<CacheUpdate>,
}

impl StartupCacheManager {
    pub fn init(paths: &AppPaths, settings: &Settings, log_tx: Sender<String>) -> Self {
        let paths = paths.clone();
        let settings = settings.clone();
        let (tx, rx) = mpsc::channel();
        let mut log = move |msg| {
            let _ = log_tx.send(msg);
        };

        if !has_all_required_caches(&paths) {
            refresh_startup_caches(&paths, &settings, &mut log);
        } else {
            std::thread::spawn(move || {
                let _ = tx.send(refresh_startup_caches(&paths, &settings, &mut log));
            });
        }

        Self { rx }
    }
    pub fn poll_updates(
        &self,
        varchive_db: &mut Arc<VArchiveDB>,
        sheet_meta: &mut Arc<PatternSheetMeta>,
    ) -> PolledUpdates {
        let mut polled = PolledUpdates::default();
        while let Ok(update) = self.rx.try_recv() {
            if let Some((songs, meta)) = update.data {
                *varchive_db = Arc::new(songs);
                *sheet_meta = Arc::new(meta);
                polled.data = true;
            }
            polled.image_index |= update.image_index;
        }
        polled
    }
}

fn has_all_required_caches(paths: &AppPaths) -> bool {
    is_valid_file(&paths.songs_json())
        && is_valid_file(&paths.dlcs_json())
        && is_valid_file(&paths.pattern_meta_json())
        && is_valid_file(&paths.image_index_db())
}

fn is_valid_file(path: &Path) -> bool {
    path.exists()
        && std::fs::metadata(path)
            .map(|m| m.len() > 0)
            .unwrap_or(false)
}

/// 받은 것을 읽을 수 있을 때만 파일을 바꾼다. 실패하면 옛 파일과 옛 시각이 남아
/// 다음에 켤 때 다시 받는다. 읽을 수 없는 파일은 없는 파일과 같다.
fn refresh_startup_caches(paths: &AppPaths, settings: &Settings, log: LogFn<'_>) -> CacheUpdate {
    let varchive = &settings.varchive;
    let (songs, new_songs) =
        refresh_list(&paths.songs_json(), &varchive.songs_api_url, varchive, log);
    let (dlcs, new_dlcs) = refresh_list(&paths.dlcs_json(), &varchive.dlcs_api_url, varchive, log);
    let db = VArchiveDB { songs, dlcs };

    let meta_path = paths.pattern_meta_json();
    let new_meta = refresh_pattern_meta(&meta_path, &db, log);
    let image_index = refresh_image_index(&paths.image_index_db(), log);
    CacheUpdate {
        data: (new_songs || new_dlcs || new_meta)
            .then(|| (db, PatternSheetMeta::load_cache(meta_path))),
        image_index,
    }
}

/// 목록 파일을 필요하면 새로 받는다. 지금 쓸 목록과 바뀌었는지를 돌려준다.
fn refresh_list<T: DeserializeOwned>(
    path: &Path,
    url: &str,
    settings: &VArchiveSettings,
    log: LogFn<'_>,
) -> (Vec<T>, bool) {
    let current = std::fs::read(path)
        .ok()
        .and_then(|bytes| parse_list(&bytes).ok());
    let ttl = Duration::from_secs(settings.cache_ttl_sec);
    if current.is_some() && !is_stale(path, ttl) {
        return (current.unwrap_or_default(), false);
    }
    let name = path.file_name().unwrap_or_default().to_string_lossy();
    let timeout = Duration::from_secs(settings.download_timeout_sec);
    let received = download_asset_bytes(url, Some(timeout)).and_then(|bytes| {
        let list = parse_list(&bytes)?;
        replace_file(path, &bytes)?;
        Ok(list)
    });
    match received {
        Ok(list) => {
            log(format!("[Cache] {name} 갱신 완료"));
            (list, true)
        }
        Err(e) => {
            log(format!("[Cache] {name} 갱신 실패: {e}"));
            (current.unwrap_or_default(), false)
        }
    }
}

fn parse_list<T: DeserializeOwned>(bytes: &[u8]) -> Result<Vec<T>, BoxError> {
    let list: Vec<T> = serde_json::from_slice(bytes)?;
    if list.is_empty() {
        return Err("빈 목록".into());
    }
    Ok(list)
}

fn refresh_pattern_meta(path: &Path, varchive_db: &VArchiveDB, log: LogFn<'_>) -> bool {
    let readable =
        std::fs::read(path).is_ok_and(|bytes| parse_list::<PatternMetaEntry>(&bytes).is_ok());
    if readable && !is_stale(path, DAY) {
        return false;
    }
    let received = fetch_pattern_meta(varchive_db)
        .and_then(|entries| Ok(replace_file(path, &serde_json::to_vec_pretty(&entries)?)?));
    match &received {
        Ok(()) => log("[Cache] pattern_meta.json 갱신 완료".into()),
        Err(e) => log(format!("[Cache] pattern_meta.json 갱신 실패: {e}")),
    }
    received.is_ok()
}

/// 시트 넷을 모두 읽어야 성공이다. 하나라도 빠지면 그 모드의 메모가 사라진다.
fn fetch_pattern_meta(varchive_db: &VArchiveDB) -> Result<Vec<PatternMetaEntry>, BoxError> {
    if varchive_db.songs.is_empty() {
        return Err("곡 목록이 없어 메모를 곡에 붙일 수 없음".into());
    }
    let mut entries = Vec::new();
    for (mode, gid) in SHEET_GIDS {
        let csv = download_asset_text(&sheet_csv_url(gid), Some(Duration::from_secs(10)))
            .map_err(|e| format!("{mode}: {e}"))?;
        let found = sheet_entries(*mode, &csv, varchive_db);
        if found.is_empty() {
            return Err(format!("{mode}: 시트에서 메모를 찾지 못함").into());
        }
        entries.extend(found);
    }
    Ok(entries)
}

fn refresh_image_index(path: &Path, log: LogFn<'_>) -> bool {
    let Ok((tag, url)) =
        fetch_github_release_asset_url(IMAGE_DB_OWNER, IMAGE_DB_REPO, IMAGE_DB_ASSET)
    else {
        log("[ImageDBUpdater] 릴리즈 정보 조회 실패".into());
        return false;
    };
    if local_version(path).as_deref() == Some(tag.as_str()) && check_image_index(path).is_ok() {
        log(format!("[ImageDBUpdater] 최신 버전 유지 중: {tag}"));
        return false;
    }
    let received = download_asset_bytes(&url, Some(Duration::from_secs(60)))
        .and_then(|bytes| replace_image_index(path, &bytes));
    match &received {
        Ok(()) => {
            let _ = std::fs::write(version_path(path), &tag);
            log(format!("[ImageDBUpdater] 업데이트 완료: {tag}"));
        }
        Err(e) => log(format!("[ImageDBUpdater] 다운로드 실패: {e}")),
    }
    received.is_ok()
}

fn replace_image_index(path: &Path, bytes: &[u8]) -> Result<(), BoxError> {
    // SQLite는 파일만 읽으므로, 옆에 두고 읽어 본 뒤에 바꾼다.
    let candidate = path.with_extension("new");
    replace_file(&candidate, bytes)?;
    let checked = check_image_index(&candidate);
    let _ = std::fs::remove_file(&candidate);
    checked?;
    Ok(replace_file(path, bytes)?)
}

fn check_image_index(path: &Path) -> Result<(), BoxError> {
    match ImageIndexDb::new(path, 0.0).load()? {
        0 => Err("빈 이미지 인덱스".into()),
        _ => Ok(()),
    }
}
fn is_stale(path: &Path, ttl: Duration) -> bool {
    let Ok(meta) = std::fs::metadata(path) else {
        return true;
    };
    let Ok(modified) = meta.modified() else {
        return true;
    };
    SystemTime::now().duration_since(modified).unwrap_or(ttl) >= ttl
}

fn local_version(db_path: &Path) -> Option<String> {
    std::fs::read_to_string(version_path(db_path))
        .ok()
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
}

fn version_path(db_path: &Path) -> PathBuf {
    db_path
        .parent()
        .unwrap_or_else(|| Path::new("."))
        .join(IMAGE_DB_VERSION)
}

fn sheet_csv_url(gid: &str) -> String {
    format!("https://docs.google.com/spreadsheets/d/{SHEET_ID}/gviz/tq?tqx=out:csv&gid={gid}")
}

fn sheet_entries(mode: Mode, csv: &str, varchive_db: &VArchiveDB) -> Vec<PatternMetaEntry> {
    let rows = parse_csv(csv);
    let Some((headers, rows)) = rows.split_first() else {
        return Vec::new();
    };
    rows.iter()
        .filter_map(|row| sheet_entry(mode, &row_map(headers, row), varchive_db))
        .collect()
}

/// 메모가 없거나 곡을 찾지 못한 줄은 `None`.
fn sheet_entry(
    mode: Mode,
    values: &HashMap<String, String>,
    varchive_db: &VArchiveDB,
) -> Option<PatternMetaEntry> {
    let title = pick(values, &["곡명", "Title"]);
    let diff = Difficulty::from_str(&pick(values, &["난이도", "Diff"]))?;
    let meta = pattern_meta_value(mode, values);
    if meta == PatternSheetMetaItem::default() {
        return None;
    }
    let level = pick(values, &["레벨", "Level"])
        .parse::<f64>()
        .map(|level| level as u32)
        .ok();
    let category = pick(values, &["카테고리", "Category"]);
    let song = varchive_db.find_best_match(&title, mode, diff, level, &category, &meta.note)?;
    Some(PatternMetaEntry {
        song_id: song.title,
        mode,
        diff,
        meta,
    })
}
fn pattern_meta_value(mode: Mode, values: &HashMap<String, String>) -> PatternSheetMetaItem {
    let raw_gold = pick(values, &["황배 여부", "황배여부"]);
    let gold = if raw_gold.is_empty() {
        GoldMeta::None
    } else if raw_gold.contains("[H]") {
        GoldMeta::HalfRandom
    } else if raw_gold.contains("[M]") {
        GoldMeta::MaxRandom
    } else {
        GoldMeta::Random
    };

    let note = pick(values, &["비고", "Note"]);
    let mut keypart = false;

    if mode == Mode::B8 {
        let raw_keypart = pick(values, &["키파트 위주", "키파트위주"]);
        if !raw_keypart.is_empty() {
            keypart = true;
        }
    }

    let raw_assist = pick(values, &["보조 키 여부", "보조키여부"]);
    let assist_key = if raw_assist.contains("❌") {
        AssistMeta::Used
    } else if raw_assist.contains("⚠️") || raw_assist.starts_with("⚠") {
        AssistMeta::Caution
    } else if raw_assist.contains("✅") {
        AssistMeta::NotUsed
    } else {
        AssistMeta::None
    };

    PatternSheetMetaItem {
        gold,
        note,
        assist_key,
        keypart,
    }
}

fn pick(values: &HashMap<String, String>, keys: &[&str]) -> String {
    keys.iter()
        .find_map(|key| values.get(*key).map(|v| v.trim().to_string()))
        .unwrap_or_default()
}

fn row_map(headers: &[String], row: &[String]) -> HashMap<String, String> {
    headers.iter().cloned().zip(row.iter().cloned()).collect()
}

fn parse_csv(input: &str) -> Vec<Vec<String>> {
    let mut rows = Vec::new();
    let mut row = Vec::new();
    let mut cell = String::new();
    let mut chars = input.chars().peekable();
    let mut quoted = false;
    while let Some(ch) = chars.next() {
        match ch {
            '"' if quoted && chars.peek() == Some(&'"') => {
                cell.push('"');
                chars.next();
            }
            '"' => quoted = !quoted,
            ',' if !quoted => push_cell(&mut row, &mut cell),
            '\n' if !quoted => push_row(&mut rows, &mut row, &mut cell),
            '\r' if !quoted => {}
            _ => cell.push(ch),
        }
    }
    push_row(&mut rows, &mut row, &mut cell);
    rows
}

fn push_cell(row: &mut Vec<String>, cell: &mut String) {
    row.push(std::mem::take(cell));
}

fn push_row(rows: &mut Vec<Vec<String>>, row: &mut Vec<String>, cell: &mut String) {
    push_cell(row, cell);
    if row.iter().any(|v| !v.is_empty()) {
        rows.push(std::mem::take(row));
    } else {
        row.clear();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn csv_parser_handles_quoted_commas() {
        let rows = parse_csv("곡명,난이도,비고\n\"A, B\",SC,\"변속, 급감속\"\n");

        assert_eq!(rows[1][0], "A, B");
        assert_eq!(rows[1][2], "변속, 급감속");
    }

    /// 정해 둔 답을 차례로 주는 서버. 주소를 돌려준다.
    fn serve(answers: &'static [&'static str]) -> String {
        use std::io::{Read, Write};
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}/list.json", listener.local_addr().unwrap());
        std::thread::spawn(move || {
            for body in answers {
                let (mut stream, _) = listener.accept().unwrap();
                let _ = stream.read(&mut [0; 2048]);
                let _ = write!(
                    stream,
                    "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                    body.len()
                );
            }
        });
        url
    }

    #[test]
    fn a_list_is_replaced_only_by_one_that_can_be_read() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("list.json");
        let url = serve(&["<html>login</html>", "", "[]", "[2]", "[3]"]);
        let mut settings = VArchiveSettings {
            cache_ttl_sec: 0,
            ..Default::default()
        };
        std::fs::write(&path, "[1]").unwrap();

        let mut logs = Vec::new();
        for _ in 0..3 {
            let got = refresh_list::<i32>(&path, &url, &settings, &mut |m| logs.push(m));
            assert_eq!(got, (vec![1], false));
            assert_eq!(std::fs::read_to_string(&path).unwrap(), "[1]");
        }
        let got = refresh_list::<i32>(&path, &url, &settings, &mut |m| logs.push(m));
        assert_eq!(got, (vec![2], true));
        assert_eq!(logs.len(), 4);

        // 새 파일이면 묻지 않고, 새 파일이라도 읽을 수 없으면 묻는다.
        settings.cache_ttl_sec = 3600;
        let got = refresh_list::<i32>(&path, &url, &settings, &mut |m| logs.push(m));
        assert_eq!(got, (vec![2], false));
        std::fs::write(&path, "[2").unwrap();
        let got = refresh_list::<i32>(&path, &url, &settings, &mut |m| logs.push(m));
        assert_eq!(got, (vec![3], true));
    }

    #[test]
    fn an_image_index_that_cannot_be_read_does_not_replace_the_old_one() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("image_index.db");
        std::fs::write(&path, "old").unwrap();
        assert!(replace_image_index(&path, b"<html>login</html>").is_err());
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "old");
        assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 1);
    }

    #[test]
    fn sheet_meta_merge_matches_python_cache_shape() {
        let mut db = VArchiveDB::new();
        let mut patterns: [[Option<crate::community::client::PatternInfo>; 4]; 4] =
            Default::default();
        patterns[Mode::B5 as usize][Difficulty::SC as usize] =
            Some(crate::community::client::PatternInfo {
                level: Some(12),
                floor_name: None,
            });

        db.songs.push(crate::community::client::Song {
            title: "1".into(),
            name: "Love ☆ Panic".into(),
            composer: Arc::from("ESTi"),
            dlc_code: Arc::from(""),
            patterns,
        });

        let entries = sheet_entries(
            Mode::B5,
            "곡명,난이도,황배 여부,비고,보조 키 여부\n없는 곡,SC,O,,\nLove ☆ Panic,NM,,,\nLove ☆ Panic,SC,O,개인차,❌\n",
            &db,
        );

        assert_eq!(entries.len(), 1);
        assert_eq!(
            (
                entries[0].song_id.as_str(),
                entries[0].mode,
                entries[0].diff
            ),
            ("1", Mode::B5, Difficulty::SC)
        );
        assert_eq!(
            &entries[0].meta,
            &PatternSheetMetaItem {
                gold: GoldMeta::Random,
                note: "개인차".into(),
                assist_key: AssistMeta::Used,
                keypart: false,
            }
        );
    }
}

//! RecordDB 모듈 진입점 및 데이터 구조체, 코어 CRUD, 커넥션 풀, 플레이 이벤트 로깅 책임.
use overmax_core::{Difficulty, Mode, RecordKey, RecordValue, VerifiedPlayEvent};
use rusqlite::{params, Connection, OptionalExtension, Result, Row, ToSql};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

#[derive(Debug, Clone)]
pub struct RawSyncCandidateRow {
    pub song_id: i32,
    pub button_mode: Mode,
    pub difficulty: Difficulty,
    pub local_rate: f64,
    pub local_mc: bool,
    pub varchive_rate: Option<f64>,
    pub varchive_mc: Option<bool>,
}

/// `local`이 V-Archive에 올릴 만한 기록인지: 없던 기록, 더 높은 Rate, 새 MAX COMBO.
/// 화면에 보이는 0.01% 단위로 비교한다. 소수를 빼서 비교하면 0.01 차이가 0.00999…가 되기도 한다.
pub fn needs_upload(local: RecordValue, varchive: Option<RecordValue>) -> bool {
    let hundredths = |rate: f32| (f64::from(rate) * 100.0).round();
    let (rate, max_combo) = local;
    rate > 0.0
        && varchive.is_none_or(|(v_rate, v_max_combo)| {
            hundredths(rate) > hundredths(v_rate) || (max_combo && !v_max_combo)
        })
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct VArchiveTop50Summary {
    /// 50위 곡의 레이팅 (50개 미만인 경우 가장 낮은 곡의 레이팅 또는 0.0)
    pub cutoff_rating: f64,
    /// 1위 ~ 50위 곡들의 순위 맵 (RecordKey -> 1-based rank)
    pub rank_map: std::collections::HashMap<RecordKey, usize>,
    /// 1위 ~ 50위 곡들의 레이팅 맵 (RecordKey -> Performance / V-Archive Rating)
    pub rating_map: std::collections::HashMap<RecordKey, f64>,
    /// 1위 ~ 50위 곡들의 정확도 맵 (RecordKey -> Rate %)
    pub rate_map: std::collections::HashMap<RecordKey, f64>,
    /// 모드 내 등록된 유효 레이팅(rating > 0) 곡 수
    pub total_recorded_count: usize,
}

#[derive(Debug, Clone, PartialEq)]
pub struct RecentRecordEntry {
    pub song_id: i32,
    pub button_mode: Mode,
    pub difficulty: Difficulty,
    pub rate: f64,
    pub is_max_combo: bool,
    pub updated_at: i64,
}

pub struct RecordDB {
    db_path: PathBuf,
    steam_id: Mutex<String>,
    /// 쓰고 난 연결. 여는 데 0.4ms가 들어 다시 쓴다.
    idle: Mutex<Vec<Connection>>,
    pub is_ready: bool,
}

mod queries;
mod schema;
mod sync;
mod upload_history;

pub use upload_history::{UploadHistoryRecord, UPLOAD_HISTORY_LIMIT};

const NOT_READY: &str = "record DB is not initialized";

impl RecordDB {
    const UNKNOWN_STEAM_ID: &'static str = "__unknown__";

    pub fn new(db_path: impl AsRef<Path>, steam_id: Option<&str>) -> Self {
        Self {
            db_path: db_path.as_ref().to_path_buf(),
            steam_id: Mutex::new(Self::normalize_steam_id(steam_id)),
            idle: Mutex::default(),
            is_ready: false,
        }
    }

    fn normalize_steam_id(steam_id: Option<&str>) -> String {
        match steam_id {
            Some(s) if !s.trim().is_empty() => s.trim().to_string(),
            _ => Self::UNKNOWN_STEAM_ID.to_string(),
        }
    }

    fn mask_id(&self, steam_id: &str) -> String {
        if steam_id == Self::UNKNOWN_STEAM_ID {
            return steam_id.to_string();
        }
        if steam_id.len() <= 8 {
            return "***".to_string();
        }
        format!("{}...{}", &steam_id[..4], &steam_id[steam_id.len() - 4..])
    }

    /// Internal connection factory ensuring WAL mode, busy timeout, and synchronous settings.
    pub fn open_conn(&self) -> Result<Connection> {
        let conn = Connection::open(&self.db_path)?;
        conn.execute_batch(
            "PRAGMA journal_mode = WAL;
             PRAGMA busy_timeout = 5000;
             PRAGMA synchronous = NORMAL;",
        )?;
        Ok(conn)
    }

    /// 쉬는 연결로 `f`를 실행한다. 다른 연결이 쓰는 중이면 SQLite가 `busy_timeout`까지 기다린다.
    fn with_conn<T>(
        &self,
        f: impl FnOnce(&Connection) -> Result<T>,
    ) -> std::result::Result<T, String> {
        if !self.is_ready {
            return Err(NOT_READY.to_string());
        }
        let idle = overmax_core::lock_or_recover(&self.idle).pop();
        let conn = idle
            .map_or_else(|| self.open_conn(), Ok)
            .map_err(|e| e.to_string())?;
        let result = f(&conn).map_err(|e| e.to_string());
        overmax_core::lock_or_recover(&self.idle).push(conn);
        result
    }

    /// `steam_id`(`?1`)와 `rest`(`?2`부터)로 조회한다. `read`가 읽지 못한 줄은 그 줄만 건너뛴다.
    fn rows<T>(
        &self,
        steam_id: &str,
        sql: &str,
        rest: &[&dyn ToSql],
        read: impl Fn(&Row) -> Option<T>,
    ) -> Vec<T> {
        let mut params: Vec<&dyn ToSql> = vec![&steam_id];
        params.extend(rest);
        self.with_conn(|conn| {
            conn.prepare_cached(sql)?
                .query_map(&*params, |row| Ok(read(row)))?
                .filter_map(Result::transpose)
                .collect()
        })
        .unwrap_or_default()
    }

    fn is_known(steam_id: &str) -> bool {
        !steam_id.is_empty() && steam_id != Self::UNKNOWN_STEAM_ID
    }

    pub fn set_steam_id(&self, steam_id: Option<&str>) -> (bool, String, String) {
        let new_sid = Self::normalize_steam_id(steam_id);
        let mut guard = overmax_core::lock_or_recover(&self.steam_id);
        let old_sid = guard.clone();
        let changed = old_sid != new_sid;
        *guard = new_sid.clone();
        (changed, self.mask_id(&old_sid), self.mask_id(&new_sid))
    }

    pub fn get_steam_id(&self) -> String {
        overmax_core::lock_or_recover(&self.steam_id).clone()
    }

    pub fn upsert(
        &self,
        song_id: i32,
        button_mode: Mode,
        difficulty: Difficulty,
        rate: f64,
        is_max_combo: bool,
        only_if_improved: bool,
    ) -> bool {
        self.try_upsert(
            song_id,
            button_mode,
            difficulty,
            rate,
            is_max_combo,
            only_if_improved,
        )
        .unwrap_or(false)
    }

    /// `upsert`와 같되 저장 실패(DB 미준비·SQLite 오류)를 `Err`로 구분한다.
    /// `Ok(false)`는 기존 기록과 같거나 개선이 아니어서 쓰지 않았음을 뜻한다.
    pub fn try_upsert(
        &self,
        song_id: i32,
        button_mode: Mode,
        difficulty: Difficulty,
        rate: f64,
        is_max_combo: bool,
        only_if_improved: bool,
    ) -> std::result::Result<bool, String> {
        let button_mode = button_mode.as_str();
        let difficulty = difficulty.as_str();
        let sid = song_id.to_string();
        let steam_id = self.get_steam_id();
        let is_max_combo_int = if is_max_combo { 1 } else { 0 };

        self.with_conn(|conn| {
            let mut existing_rate: Option<f64> = None;
            let mut existing_max_combo: Option<i32> = None;

            let query_res = conn.query_row(
                "SELECT rate, is_max_combo FROM records 
                 WHERE steam_id = ?1 AND song_id = ?2 AND button_mode = ?3 AND difficulty = ?4",
                params![steam_id, sid, button_mode, difficulty],
                |row| {
                    let r: Option<f64> = row.get(0).ok();
                    let mc: Option<i32> = row.get(1).ok();
                    Ok((r, mc))
                },
            );

            if let Ok((r, mc)) = query_res {
                existing_rate = r;
                existing_max_combo = mc;
            }

            let mut final_rate = rate;
            let mut final_max_combo = is_max_combo_int;

            if only_if_improved {
                let should_update_rate = existing_rate.is_none_or(|ext_r| rate > ext_r);
                let should_update_combo =
                    existing_max_combo.is_none_or(|ext_mc| is_max_combo_int > ext_mc);

                if !should_update_rate && !should_update_combo {
                    return Ok(false);
                }

                final_rate = existing_rate.map_or(rate, |ext_r| rate.max(ext_r));
                final_max_combo = existing_max_combo
                    .map_or(is_max_combo_int, |ext_mc| is_max_combo_int.max(ext_mc));
            } else {
                // 선곡창(only_if_improved = false) 탐색 시:
                // 기존 기록과 rate 및 is_max_combo가 완전히 동일하다면 updated_at을 오염시키지 않고 즉시 반환
                if let (Some(ext_r), Some(ext_mc)) = (existing_rate, existing_max_combo) {
                    if (ext_r - rate).abs() < 0.001 && ext_mc == is_max_combo_int {
                        return Ok(false);
                    }
                }
            }

            conn.execute(
                "INSERT INTO records (
                    steam_id, song_id, button_mode, difficulty, rate, is_max_combo
                )
                VALUES (?1, ?2, ?3, ?4, ?5, ?6)
                ON CONFLICT(steam_id, song_id, button_mode, difficulty) DO UPDATE SET
                    rate          = excluded.rate,
                    is_max_combo  = excluded.is_max_combo,
                    updated_at    = CAST(strftime('%s', 'now') AS INTEGER)",
                params![
                    steam_id,
                    sid,
                    button_mode,
                    difficulty,
                    final_rate,
                    final_max_combo
                ],
            )?;
            Ok(true)
        })
    }

    pub fn delete(&self, song_id: i32, button_mode: Mode, difficulty: Difficulty) -> bool {
        self.try_delete(song_id, button_mode, difficulty)
            .unwrap_or(false)
    }

    /// `delete`와 같되 삭제 실패를 `Err`로 구분한다. `Ok(false)`는 지울 기록이 없었음을 뜻한다.
    pub fn try_delete(
        &self,
        song_id: i32,
        button_mode: Mode,
        difficulty: Difficulty,
    ) -> std::result::Result<bool, String> {
        self.with_conn(|conn| {
            let rows = conn.execute(
                "DELETE FROM records WHERE steam_id=?1 AND song_id=?2 AND button_mode=?3 AND difficulty=?4",
                params![
                    self.get_steam_id(),
                    song_id.to_string(),
                    button_mode.as_str(),
                    difficulty.as_str()
                ],
            )?;
            Ok(rows > 0)
        })
    }

    /// 결과창에서 발생한 플레이 이벤트를 45초 디바운스 가드 하에 play_events 테이블에 누적 기록한다.
    pub fn insert_play_event(&self, event: &VerifiedPlayEvent, now_unix: i64) -> bool {
        if !event.is_result_screen || event.rate < 0.01 {
            return false;
        }

        let steam_id = self.get_steam_id();
        if !Self::is_known(&steam_id) {
            return false;
        }

        let song_id_str = event.song_id.to_string();
        let button_mode = event.mode.as_str();
        let diff_str = event.diff.as_str();
        let debounce_window = (now_unix - 45).max(0);

        self.with_conn(|conn| {
            // 45초 이내 동일 패턴 디바운스 가드 (레벨업/언락 팝업 재진입 방지)
            // 단, 연출 지연으로 MAX COMBO가 뒤늦게 감지되었거나 Rate가 개선된 경우 기존 행을 즉시 UPDATE한다.
            let recent: Option<(i64, f64, bool)> = conn
                .prepare_cached(
                    "SELECT id, rate, is_max_combo FROM play_events
                     WHERE steam_id = ?1 AND song_id = ?2 AND button_mode = ?3 AND difficulty = ?4
                       AND played_at >= ?5
                     ORDER BY played_at DESC
                     LIMIT 1",
                )?
                .query_row(
                    params![
                        steam_id,
                        song_id_str,
                        button_mode,
                        diff_str,
                        debounce_window
                    ],
                    |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
                )
                .optional()?;

            if let Some((id, rate, max_combo)) = recent {
                let improved =
                    (event.is_max_combo && !max_combo) || f64::from(event.rate) > rate + 0.001;
                if improved {
                    conn.prepare_cached(
                        "UPDATE play_events SET rate = ?1, is_max_combo = ?2 WHERE id = ?3",
                    )?
                    .execute(params![
                        rate.max(event.rate.into()),
                        max_combo || event.is_max_combo,
                        id
                    ])?;
                }
                return Ok(improved);
            }

            let mut insert_stmt = conn.prepare_cached(
                "INSERT INTO play_events (steam_id, song_id, button_mode, difficulty, rate, is_max_combo, played_at)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
            )?;
            insert_stmt.execute(rusqlite::params![
                steam_id,
                song_id_str,
                button_mode,
                diff_str,
                event.rate,
                event.is_max_combo,
                now_unix,
            ])?;
            Ok(true)
        })
        .unwrap_or(false)
    }
}

#[cfg(test)]
mod tests;

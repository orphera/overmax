//! `RecordDB`의 조회. 조회마다 SQL과 한 줄을 읽는 법만 적고, 나머지는 `rows`가 한다.
use super::*;
use rusqlite::types::FromSql;
use std::collections::HashSet;

fn col<T: FromSql>(row: &Row, index: usize) -> Option<T> {
    row.get(index).ok()
}

/// 앞의 세 칸(`song_id, button_mode, difficulty`)
fn key(row: &Row) -> Option<RecordKey> {
    Some((
        col::<String>(row, 0)?.parse().ok()?,
        Mode::from_str(&col::<String>(row, 1)?)?,
        Difficulty::from_str(&col::<String>(row, 2)?)?,
    ))
}

/// Rate와 MAX COMBO가 `index`부터 두 칸
fn value(row: &Row, index: usize) -> Option<RecordValue> {
    Some((col::<f64>(row, index)? as f32, col(row, index + 1)?))
}

/// 앞의 세 칸 뒤에 Rate, MAX COMBO, 시각
fn entry(row: &Row) -> Option<RecentRecordEntry> {
    let (song_id, button_mode, difficulty) = key(row)?;
    Some(RecentRecordEntry {
        song_id,
        button_mode,
        difficulty,
        rate: col(row, 3)?,
        is_max_combo: col(row, 4)?,
        updated_at: col(row, 5)?,
    })
}

/// `song_id IN (SELECT value FROM json_each(?))`에 넣을 값. 곡 수가 달라도 SQL은 하나다.
fn json_list(song_ids: &[i32]) -> String {
    let ids: Vec<String> = song_ids.iter().map(|id| format!("\"{id}\"")).collect();
    format!("[{}]", ids.join(","))
}

impl RecordDB {
    pub fn get(
        &self,
        song_id: i32,
        button_mode: Mode,
        difficulty: Difficulty,
    ) -> Option<RecordValue> {
        self.rows(
            &self.get_steam_id(),
            "SELECT rate, is_max_combo FROM records
             WHERE steam_id = ?1 AND song_id = ?2 AND button_mode = ?3 AND difficulty = ?4",
            &[
                &song_id.to_string(),
                &button_mode.as_str(),
                &difficulty.as_str(),
            ],
            |row| value(row, 0),
        )
        .pop()
    }

    pub fn get_rate_map(&self, song_ids: &[i32]) -> HashMap<RecordKey, RecordValue> {
        self.rows(
            &self.get_steam_id(),
            "SELECT song_id, button_mode, difficulty, rate, is_max_combo FROM records
             WHERE steam_id = ?1 AND song_id IN (SELECT value FROM json_each(?2))",
            &[&json_list(song_ids)],
            |row| Some((key(row)?, value(row, 3)?)),
        )
        .into_iter()
        .collect()
    }

    pub fn get_updated_at_map(&self, song_ids: &[i32]) -> HashMap<RecordKey, i64> {
        self.rows(
            &self.get_steam_id(),
            "SELECT song_id, button_mode, difficulty, updated_at FROM records
             WHERE steam_id = ?1 AND song_id IN (SELECT value FROM json_each(?2))",
            &[&json_list(song_ids)],
            |row| Some((key(row)?, col(row, 3)?)),
        )
        .into_iter()
        .collect()
    }

    pub fn get_varchive_rating_map(&self, song_ids: &[i32]) -> HashMap<RecordKey, f64> {
        self.rows(
            &self.get_steam_id(),
            "SELECT song_id, button_mode, difficulty, rating FROM varchive_records
             WHERE steam_id = ?1 AND song_id IN (SELECT value FROM json_each(?2)) AND rating > 0",
            &[&json_list(song_ids)],
            |row| Some((key(row)?, col(row, 3)?)),
        )
        .into_iter()
        .collect()
    }

    /// 사용자의 모든 플레이/동기화 이력(records, varchive_records, play_events)에 등장하는 모든 song_id 집합을 반환한다.
    /// 보유 DLC 자동 추론에 사용된다.
    pub fn get_all_recorded_song_ids(&self, steam_id: &str) -> HashSet<i32> {
        self.rows(
            steam_id,
            "SELECT song_id FROM records WHERE steam_id = ?1
             UNION SELECT song_id FROM varchive_records WHERE steam_id = ?1
             UNION SELECT song_id FROM play_events WHERE steam_id = ?1",
            &[],
            |row| col::<String>(row, 0)?.parse().ok(),
        )
        .into_iter()
        .collect()
    }

    /// 결과창에서 끝까지 플레이한 기록(`play_events`)을 최신순으로 조회한다.
    /// `records.updated_at`은 선곡창에서 곡을 훑기만 해도 바뀌므로 쓰지 않는다.
    pub fn get_recent_records(
        &self,
        steam_id: &str,
        mode: Mode,
        limit: usize,
    ) -> Vec<RecentRecordEntry> {
        self.rows(
            steam_id,
            "SELECT song_id, button_mode, difficulty, rate, is_max_combo, played_at
             FROM play_events
             WHERE steam_id = ?1 AND button_mode = ?2
             ORDER BY played_at DESC LIMIT ?3",
            &[&mode.as_str(), &(limit as i64)],
            entry,
        )
    }

    /// 특정 버튼 모드의 모든 유효 로컬 기록(`records` 테이블, rate > 0)을 조회한다.
    /// V-Archive 연동이 없을 때 로컬 Top-50 fallback을 산출하기 위해 사용된다.
    pub fn get_local_records_by_mode(&self, steam_id: &str, mode: Mode) -> Vec<RecentRecordEntry> {
        if !Self::is_known(steam_id) {
            return Vec::new();
        }
        self.rows(
            steam_id,
            "SELECT song_id, button_mode, difficulty, rate, is_max_combo, updated_at
             FROM records
             WHERE steam_id = ?1 AND button_mode = ?2 AND rate > 0",
            &[&mode.as_str()],
            entry,
        )
    }

    pub fn load_varchive_records(&self, steam_id: &str) -> HashMap<RecordKey, RecordValue> {
        self.rows(
            steam_id,
            "SELECT song_id, button_mode, difficulty, score, max_combo
             FROM varchive_records WHERE steam_id = ?1",
            &[],
            |row| Some((key(row)?, value(row, 3)?)),
        )
        .into_iter()
        .collect()
    }

    /// 로컬 기록 가운데 V-Archive에 올릴 것 (`needs_upload`).
    pub fn query_sync_candidates(&self, steam_id: &str) -> Vec<RawSyncCandidateRow> {
        if !Self::is_known(steam_id) {
            return Vec::new();
        }
        self.rows(
            steam_id,
            "SELECT r.song_id, r.button_mode, r.difficulty, r.rate, r.is_max_combo, v.score, v.max_combo
             FROM records r
             LEFT JOIN varchive_records v USING (steam_id, song_id, button_mode, difficulty)
             WHERE r.steam_id = ?1",
            &[],
            |row| {
                let (song_id, button_mode, difficulty) = key(row)?;
                let (local_rate, local_mc): (f64, bool) = (col(row, 3)?, col(row, 4)?);
                let (varchive_rate, varchive_mc) = (col::<f64>(row, 5), col(row, 6));
                let varchive = varchive_rate.map(|rate| (rate as f32, varchive_mc == Some(true)));
                needs_upload((local_rate as f32, local_mc), varchive).then_some(
                    RawSyncCandidateRow {
                        song_id,
                        button_mode,
                        difficulty,
                        local_rate,
                        local_mc,
                        varchive_rate,
                        varchive_mc,
                    },
                )
            },
        )
    }

    pub fn get_latest_updated_at_from_db(&self, steam_id: &str, mode: Mode) -> Option<String> {
        self.rows(
            steam_id,
            "SELECT updated_at FROM varchive_records
             WHERE steam_id = ?1 AND button_mode = ?2 AND updated_at > ''
             ORDER BY updated_at DESC LIMIT 1",
            &[&mode.as_str()],
            |row| col(row, 0),
        )
        .pop()
    }

    pub fn get_varchive_top50_summary(&self, steam_id: &str, mode: Mode) -> VArchiveTop50Summary {
        let top = self.rows(
            steam_id,
            "SELECT song_id, button_mode, difficulty, rating, score FROM varchive_records
             WHERE steam_id = ?1 AND button_mode = ?2 AND rating > 0
             ORDER BY rating DESC LIMIT 50",
            &[&mode.as_str()],
            |row| Some((key(row)?, col::<f64>(row, 3)?, col::<f64>(row, 4)?)),
        );
        VArchiveTop50Summary {
            cutoff_rating: top.last().map_or(0.0, |(_, rating, _)| *rating),
            rank_map: top.iter().zip(1..).map(|(t, rank)| (t.0, rank)).collect(),
            rating_map: top.iter().map(|t| (t.0, t.1)).collect(),
            rate_map: top.iter().map(|t| (t.0, t.2)).collect(),
            total_recorded_count: top.len(),
        }
    }
}

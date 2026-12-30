//! `RecordDB`의 V-Archive 동기화 병합 책임.
use super::*;

impl RecordDB {
    pub fn merge_varchive_fetched_records(
        &self,
        steam_id: &str,
        mode: Mode,
        data: &serde_json::Value,
        clear_first: bool,
    ) -> Result<(), String> {
        let records = data
            .get("records")
            .and_then(|r| r.as_array())
            .ok_or("records field missing or not an array")?;
        // 읽을 수 없는 기록은 그 줄만 건너뛴다.
        let records: Vec<_> = records.iter().filter_map(song_and_difficulty).collect();
        // 서버가 잠깐 빈 목록을 줄 때가 있다. 그때 지우면 공식 Top 50이 통째로 사라진다.
        if records.is_empty() {
            return Ok(());
        }

        self.with_conn(|conn| {
            let tx = conn.unchecked_transaction()?;
            if clear_first {
                tx.execute(
                    "DELETE FROM varchive_records WHERE steam_id = ?1 AND button_mode = ?2",
                    params![steam_id, mode.as_str()],
                )?;
            }
            // 새 기록에 없는 항목은 있던 값을 둔다. 업로드 직후의 기록에는 레이팅이 없다.
            let mut insert = tx.prepare_cached(
                "INSERT INTO varchive_records (steam_id, song_id, button_mode, difficulty, raw_data)
                 VALUES (?1, ?2, ?3, ?4, ?5)
                 ON CONFLICT DO UPDATE SET raw_data = json_patch(raw_data, excluded.raw_data)",
            )?;
            for (song_id, difficulty, raw_data) in records {
                insert.execute(params![
                    steam_id,
                    song_id.to_string(),
                    mode.as_str(),
                    difficulty,
                    raw_data
                ])?;
            }
            drop(insert);
            tx.commit()
        })
    }
}

/// 저장할 곡 번호, 난이도, 원문
fn song_and_difficulty(record: &serde_json::Value) -> Option<(i32, &str, String)> {
    let song_id = match record.get("title")? {
        serde_json::Value::String(s) => s.parse().ok()?,
        number => i32::try_from(number.as_i64()?).ok()?,
    };
    let difficulty = record.get("pattern")?.as_str()?;
    Difficulty::from_str(difficulty)?;
    Some((song_id, difficulty, record.to_string()))
}

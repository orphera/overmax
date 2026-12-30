//! `RecordDB`의 표와, 옛 DB·옛 JSON 캐시에서 옮겨 오는 일.
use super::*;
use std::fs;

const SCHEMA: &str = "
CREATE TABLE IF NOT EXISTS records (
    steam_id      TEXT NOT NULL,
    song_id       TEXT NOT NULL,
    button_mode   TEXT NOT NULL,
    difficulty    TEXT NOT NULL,
    rate          REAL NOT NULL,
    is_max_combo  INTEGER NOT NULL DEFAULT 0,
    updated_at    INTEGER NOT NULL DEFAULT (strftime('%s', 'now')),
    PRIMARY KEY (steam_id, song_id, button_mode, difficulty)
);
CREATE INDEX IF NOT EXISTS idx_records_recent ON records (steam_id, button_mode, updated_at DESC);

CREATE TABLE IF NOT EXISTS varchive_records (
    steam_id      TEXT NOT NULL,
    song_id       TEXT NOT NULL,
    button_mode   TEXT NOT NULL,
    difficulty    TEXT NOT NULL,
    raw_data      TEXT NOT NULL,
    score         REAL GENERATED ALWAYS AS (json_extract(raw_data, '$.score')) STORED,
    max_combo     INTEGER GENERATED ALWAYS AS (json_extract(raw_data, '$.maxCombo')) STORED,
    updated_at    TEXT GENERATED ALWAYS AS (json_extract(raw_data, '$.updatedAt')) STORED,
    rating        REAL GENERATED ALWAYS AS (json_extract(raw_data, '$.rating')) STORED,
    PRIMARY KEY (steam_id, song_id, button_mode, difficulty)
);
CREATE INDEX IF NOT EXISTS idx_varchive_updated_at ON varchive_records (steam_id, button_mode, updated_at DESC);
CREATE INDEX IF NOT EXISTS idx_varchive_rating ON varchive_records (rating);
CREATE INDEX IF NOT EXISTS idx_varchive_top50 ON varchive_records (steam_id, button_mode, rating DESC);

CREATE TABLE IF NOT EXISTS play_events (
    id            INTEGER PRIMARY KEY AUTOINCREMENT,
    steam_id      TEXT NOT NULL,
    song_id       TEXT NOT NULL,
    button_mode   TEXT NOT NULL,
    difficulty    TEXT NOT NULL,
    rate          REAL NOT NULL,
    is_max_combo  INTEGER NOT NULL DEFAULT 0,
    played_at     INTEGER NOT NULL DEFAULT (strftime('%s', 'now'))
);
CREATE INDEX IF NOT EXISTS idx_play_events_recent ON play_events (steam_id, button_mode, played_at DESC);

CREATE TABLE IF NOT EXISTS upload_history (
    id             INTEGER PRIMARY KEY AUTOINCREMENT,
    steam_id       TEXT NOT NULL,
    uploaded_at    INTEGER NOT NULL,
    song_name      TEXT NOT NULL,
    pattern        TEXT NOT NULL,
    rate           REAL NOT NULL,
    rate_delta     REAL,
    top50_rank     INTEGER,
    is_max_combo   INTEGER NOT NULL DEFAULT 0,
    prev_max_combo INTEGER,
    success        INTEGER NOT NULL DEFAULT 0,
    message        TEXT NOT NULL DEFAULT ''
);
CREATE INDEX IF NOT EXISTS idx_upload_history_recent ON upload_history (steam_id, id DESC);
";

/// 표가 생긴 뒤에 더해진 열. 옛 DB에는 없으므로 더한다. 표를 새로 만들면 사용자의 기록이 사라진다.
const ADDED_COLUMNS: [(&str, &str, &str); 4] = [
    ("records", "is_max_combo", "INTEGER NOT NULL DEFAULT 0"),
    ("upload_history", "rate_delta", "REAL"),
    ("upload_history", "top50_rank", "INTEGER"),
    ("upload_history", "prev_max_combo", "INTEGER"),
];

fn create_schema(conn: &Connection) -> Result<()> {
    conn.execute_batch(SCHEMA)?;
    for (table, column, kind) in ADDED_COLUMNS {
        let exists: bool = conn.query_row(
            "SELECT COUNT(*) FROM pragma_table_info(?1) WHERE name = ?2",
            [table, column],
            |row| row.get(0),
        )?;
        if !exists {
            conn.execute_batch(&format!("ALTER TABLE {table} ADD COLUMN {column} {kind}"))?;
        }
    }
    Ok(())
}

impl RecordDB {
    /// 실패하면 `is_ready`가 `false`로 남고, 조회와 저장은 하지 않는다.
    pub fn initialize(&mut self) -> bool {
        if let Some(parent) = self.db_path.parent() {
            let _ = fs::create_dir_all(parent);
        }
        self.is_ready = self
            .open_conn()
            .and_then(|conn| create_schema(&conn))
            .is_ok();
        self.is_ready
    }
    pub fn migrate_json_cache_to_db(&self, cache_root: &Path) -> Result<(), String> {
        if !self.is_ready {
            return Err("DB is not ready".to_string());
        }
        let steam_id = self.get_steam_id();
        let user_dir = cache_root.join(&steam_id);
        if !user_dir.exists() {
            return Ok(());
        }

        for mode in Mode::ALL {
            let button = mode.button_count();
            let path = user_dir.join(format!("{button}.json"));
            if path.exists() {
                let text = fs::read_to_string(&path).map_err(|e| e.to_string())?;
                if let Ok(data) = serde_json::from_str::<serde_json::Value>(&text) {
                    if let Err(e) =
                        self.merge_varchive_fetched_records(&steam_id, mode, &data, true)
                    {
                        return Err(format!("Failed to migrate {button}.json: {e}"));
                    }
                }
                let backup_path = user_dir.join(format!("{button}.json.bak"));
                let _ = fs::rename(&path, &backup_path);
            }
        }
        Ok(())
    }
}

use crate::service::jacket_matcher::JacketMatcher;
use rusqlite::types::ValueRef;
use rusqlite::{Connection, OpenFlags, Result};
use std::path::{Path, PathBuf};
use std::sync::Arc;

#[derive(Clone, Debug, PartialEq)]
pub struct ImageMatch {
    pub image_id: String,
    pub similarity: f32,
}

#[derive(Clone, Debug)]
pub struct ImageEntry {
    pub image_id: String,
    pub phash: u64,
    pub dhash: u64,
    pub ahash: u64,
    pub grid_hist: [u8; 384],
}

#[derive(Clone, Debug)]
pub struct ImageIndexDb {
    db_path: PathBuf,
    similarity_threshold: f32,
    entries: Arc<Vec<ImageEntry>>,
}

impl ImageIndexDb {
    pub fn new(db_path: impl AsRef<Path>, similarity_threshold: f32) -> Self {
        Self {
            db_path: db_path.as_ref().to_path_buf(),
            similarity_threshold,
            entries: Arc::new(Vec::new()),
        }
    }

    pub fn entries(&self) -> &[ImageEntry] {
        &self.entries
    }

    pub fn matcher(&self) -> JacketMatcher {
        JacketMatcher::new(self.entries.clone(), self.similarity_threshold)
    }

    pub fn load(&mut self) -> Result<usize> {
        // 쓰기로 열면 없는 파일이 0바이트로 생겨, 내려받기가 이미 있는 것으로 본다.
        let conn = Connection::open_with_flags(&self.db_path, OpenFlags::SQLITE_OPEN_READ_ONLY)?;
        let loaded = load_entries(&conn)?;
        let len = loaded.len();
        self.entries = Arc::new(loaded);
        Ok(len)
    }

    pub fn is_ready(&self) -> bool {
        !self.entries.is_empty()
    }
}

fn load_entries(conn: &Connection) -> Result<Vec<ImageEntry>> {
    let mut stmt = conn.prepare(
        "SELECT image_id, phash, dhash, ahash, metadata
         FROM images
         WHERE id IN (SELECT MAX(id) FROM images GROUP BY image_id)
         ORDER BY id ASC",
    )?;
    let rows = stmt.query_map([], row_to_entry)?;
    Ok(rows.filter_map(Result::ok).collect())
}

fn row_to_entry(row: &rusqlite::Row<'_>) -> Result<ImageEntry> {
    let image_id = value_to_string(row.get_ref(0)?)?;
    let phash: String = row.get(1)?;
    let dhash: String = row.get(2)?;
    let ahash: String = row.get(3)?;
    let metadata: Option<String> = row.get(4)?;
    parse_entry(image_id, &phash, &dhash, &ahash, metadata.as_deref())
        .ok_or_else(|| rusqlite::Error::InvalidQuery)
}

fn value_to_string(value: ValueRef<'_>) -> Result<String> {
    match value {
        ValueRef::Integer(value) => Ok(value.to_string()),
        ValueRef::Text(value) => Ok(String::from_utf8_lossy(value).to_string()),
        _ => Err(rusqlite::Error::InvalidQuery),
    }
}

/// 읽을 수 없는 것이 하나라도 있으면 `None`.
fn parse_entry(
    image_id: String,
    phash: &str,
    dhash: &str,
    ahash: &str,
    metadata: Option<&str>,
) -> Option<ImageEntry> {
    Some(ImageEntry {
        image_id,
        phash: parse_hash(phash)?,
        dhash: parse_hash(dhash)?,
        ahash: parse_hash(ahash)?,
        grid_hist: parse_histogram(metadata?)?,
    })
}

fn parse_histogram(metadata: &str) -> Option<[u8; 384]> {
    #[derive(serde::Deserialize)]
    struct Metadata {
        histogram: Vec<u8>,
    }
    let metadata: Metadata = serde_json::from_str(metadata).ok()?;
    metadata.histogram.try_into().ok()
}
fn parse_hash(value: &str) -> Option<u64> {
    u64::from_str_radix(value, 16).ok()
}

#[cfg(test)]
mod tests {
    use super::ImageIndexDb;
    use rusqlite::{params, Connection};
    use std::fs;
    use std::path::PathBuf;

    #[test]
    fn loads_latest_distinct_image_rows() {
        let db_path = make_db("duplicates");
        let conn = create_images_db(&db_path);
        insert_image(&conn, "song-a", "1");
        insert_image(&conn, "song-a", "2");
        insert_image(&conn, "song-b", "3");

        let mut db = ImageIndexDb::new(&db_path, 0.7);
        assert_eq!(db.load().unwrap(), 2);
        assert_eq!(db.entries[0].image_id, "song-a");
        assert_eq!(db.entries[0].phash, 2);
        assert_eq!(db.entries[1].image_id, "song-b");
    }

    #[test]
    fn a_missing_index_is_not_created() {
        let db_path = make_db("missing");
        assert!(ImageIndexDb::new(&db_path, 0.7).load().is_err());
        assert!(!db_path.exists());
    }

    #[test]
    fn empty_db_returns_no_match() {
        let db_path = make_db("empty");
        create_images_db(&db_path);

        let mut db = ImageIndexDb::new(&db_path, 0.7);
        assert_eq!(db.load().unwrap(), 0);
        assert!(!db.is_ready());
        assert!(db
            .matcher()
            .match_jacket(&[0; 8 * 8 * 4], 8, 8, 4)
            .is_none());
    }

    #[test]
    fn rows_without_a_histogram_are_left_out() {
        let db_path = make_db("no-histogram");
        let conn = create_images_db(&db_path);
        insert_image(&conn, "whole", "1");
        insert_row(&conn, "none", ["2"; 3].map(String::from), None);
        insert_row(&conn, "short", ["3"; 3].map(String::from), Some(&[0; 10]));

        let mut db = ImageIndexDb::new(&db_path, 0.7);
        assert_eq!(db.load().unwrap(), 1);
        assert_eq!(db.entries[0].image_id, "whole");
    }

    #[test]
    fn searches_cached_entries_without_db_io() {
        let db_path = make_db("search");
        let conn = create_images_db(&db_path);
        let image = gradient_image();
        let (phash, dhash, ahash) = overmax_cv::compute_image_hashes(&image, 8, 8, 1).unwrap();
        let bgra: Vec<u8> = image.iter().flat_map(|&v| [v, v, v, 255]).collect();
        let histogram = overmax_cv::compute_grid_histogram(&bgra, 8, 8, 4).unwrap();
        insert_row(
            &conn,
            "target",
            [phash, dhash, ahash].map(|h| format!("{h:016x}")),
            Some(&histogram),
        );
        insert_image(&conn, "other", "ffffffffffffffff");
        drop(conn);

        let mut db = ImageIndexDb::new(&db_path, 0.7);
        db.load().unwrap();
        fs::remove_file(&db_path).unwrap();

        let found = db.matcher().match_jacket(&bgra, 8, 8, 4).unwrap();
        assert_eq!(found.image_id, "target");
        assert!(found.similarity >= 0.99);
    }

    fn make_db(name: &str) -> PathBuf {
        let dir =
            std::env::temp_dir().join(format!("overmax-image-index-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        dir.join("image_index.db")
    }

    fn create_images_db(path: &PathBuf) -> Connection {
        let conn = Connection::open(path).unwrap();
        conn.execute(
            "CREATE TABLE images (
                id INTEGER PRIMARY KEY AUTOINCREMENT,
                image_id TEXT NOT NULL,
                phash TEXT NOT NULL,
                dhash TEXT NOT NULL,
                ahash TEXT NOT NULL,
                hog BLOB NOT NULL,
                orb BLOB,
                metadata TEXT
            )",
            [],
        )
        .unwrap();
        conn
    }

    fn insert_image(conn: &Connection, image_id: &str, hash: &str) {
        insert_row(conn, image_id, [hash; 3].map(String::from), Some(&[0; 384]));
    }

    fn insert_row(
        conn: &Connection,
        image_id: &str,
        [phash, dhash, ahash]: [String; 3],
        histogram: Option<&[u8]>,
    ) {
        let metadata = histogram.map(|h| serde_json::json!({ "histogram": h }).to_string());
        conn.execute(
            "INSERT INTO images (image_id, phash, dhash, ahash, hog, metadata)
             VALUES (?1, ?2, ?3, ?4, x'', ?5)",
            params![image_id, phash, dhash, ahash, metadata],
        )
        .unwrap();
    }
    fn gradient_image() -> Vec<u8> {
        (0..64).map(|idx| (idx * 4) as u8).collect()
    }
}

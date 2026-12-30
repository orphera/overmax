use super::*;
use std::sync::Arc;
use std::thread;

/// 2026-04-24 Python 구현(`95048ec8^`)의 레거시 records 스키마.
/// `is_max_combo` 컬럼만 없고 나머지 컬럼은 현행과 동일하다.
const LEGACY_RECORDS_DDL: &str = "
    CREATE TABLE records (
        steam_id    TEXT NOT NULL,
        song_id     TEXT NOT NULL,
        button_mode TEXT NOT NULL,
        difficulty  TEXT NOT NULL,
        rate        REAL NOT NULL,
        updated_at  INTEGER NOT NULL DEFAULT (strftime('%s', 'now')),
        PRIMARY KEY (steam_id, song_id, button_mode, difficulty)
    );";

fn seed_legacy_db(db_path: &Path, rows: usize) {
    let conn = Connection::open(db_path).unwrap();
    conn.execute_batch(LEGACY_RECORDS_DDL).unwrap();
    for i in 0..rows {
        conn.execute(
            "INSERT INTO records (steam_id, song_id, button_mode, difficulty, rate)
             VALUES (?1, ?2, ?3, ?4, ?5)",
            params![
                "76561198000000001",
                (1000 + i).to_string(),
                Mode::B4.as_str(),
                Difficulty::MX.as_str(),
                90.0 + i as f64
            ],
        )
        .unwrap();
    }
}

#[test]
fn legacy_records_migration_preserves_existing_rows() {
    let temp_dir = tempfile::tempdir().unwrap();
    let db_path = temp_dir.path().join("legacy_record.db");
    const ROWS: usize = 50;
    seed_legacy_db(&db_path, ROWS);

    let mut db = RecordDB::new(&db_path, Some("76561198000000001"));
    assert!(db.initialize(), "레거시 DB 초기화 실패");

    // 마이그레이션은 성공 응답만 돌려주고 행을 지우면 안 된다.
    let count: i64 = db
        .open_conn()
        .unwrap()
        .query_row("SELECT COUNT(*) FROM records", [], |r| r.get(0))
        .unwrap();
    assert_eq!(count, ROWS as i64, "레거시 기록이 삭제됨");

    // 기존 행이 조회되고, 추가된 컬럼은 기본값으로 채워진다.
    let rec = db
        .get(1000, Mode::B4, Difficulty::MX)
        .expect("레거시 행 조회 실패");
    assert!((rec.0 - 90.0).abs() < 1e-4, "레거시 값 훼손: {}", rec.0);
    assert!(!rec.1, "is_max_combo 기본값이 0 이어야 함");
}

#[test]
fn legacy_migrated_db_accepts_upsert_with_max_combo() {
    let temp_dir = tempfile::tempdir().unwrap();
    let db_path = temp_dir.path().join("legacy_upsert.db");
    seed_legacy_db(&db_path, 1);

    let mut db = RecordDB::new(&db_path, Some("76561198000000001"));
    assert!(db.initialize());

    // 신규 행은 is_max_combo=true 로 기록되어야 한다(기본값 0 에 머무르지 않음).
    assert!(db.upsert(7777, Mode::B6, Difficulty::HD, 99.5, true, false));
    let rec = db
        .get(7777, Mode::B6, Difficulty::HD)
        .expect("신규 행 저장 실패");
    assert!(rec.1, "is_max_combo=true 가 보존되지 않음");
}

/// 마이그레이션(ALTER TABLE)이 실패하면 초기화도 실패로 보고해야 한다.
/// 과거에는 실패를 삼키고 is_ready=true 가 되어, 이후 is_max_combo 를 쓰는
/// 모든 조회/기록이 "성공" 경로에서 조용히 실패했다.
#[test]
fn initialize_reports_failure_when_migration_cannot_alter() {
    let temp_dir = tempfile::tempdir().unwrap();
    let db_path = temp_dir.path().join("locked_migration.db");

    // 현행 스키마(테이블·인덱스 전부)를 만든 뒤 is_max_combo 만 제거해
    // 마이그레이션 대상인 레거시 records 형태로 만든다.
    assert!(RecordDB::new(&db_path, None).initialize());
    Connection::open(&db_path)
        .unwrap()
        .execute("ALTER TABLE records DROP COLUMN is_max_combo", [])
        .unwrap();

    // 다른 연결이 쓰기 잠금을 쥐고 있으면 ALTER 는 busy_timeout 후 실패한다.
    // CREATE ... IF NOT EXISTS 는 전부 no-op 이라 잠금 없이 통과한다.
    let locker = Connection::open(&db_path).unwrap();
    locker.execute_batch("BEGIN IMMEDIATE").unwrap();

    let mut db = RecordDB::new(&db_path, None);
    assert!(!db.initialize(), "ALTER 실패를 삼키고 초기화 성공을 보고함");
    assert!(!db.is_ready);

    // 잠금이 풀리면 다시 초기화해 정상적으로 마이그레이션된다.
    locker.execute_batch("ROLLBACK").unwrap();
    assert!(db.initialize());
    assert!(db.is_ready);
    assert!(db.upsert(1, Mode::B4, Difficulty::MX, 99.0, true, false));
    assert!(db.get(1, Mode::B4, Difficulty::MX).unwrap().1);
}

#[test]
fn test_concurrent_record_db_writes() {
    let temp_dir = tempfile::tempdir().unwrap();
    let db_path = temp_dir.path().join("concurrent_record.db");
    let mut db = RecordDB::new(&db_path, Some("76561198000000001"));
    assert!(db.initialize());
    let db = Arc::new(db);

    let mut handles = Vec::new();
    // 8 concurrent writer threads
    for t_idx in 0..8 {
        let db_clone = db.clone();
        handles.push(thread::spawn(move || {
            for i in 0..20 {
                let song_id = t_idx * 100 + i;
                let success = db_clone.upsert(
                    song_id,
                    Mode::B4,
                    Difficulty::MX,
                    99.50 + (i as f64 * 0.01),
                    true,
                    false,
                );
                assert!(
                    success,
                    "Thread {} failed to upsert song {}",
                    t_idx, song_id
                );
            }
        }));
    }

    // 4 concurrent reader threads
    for _ in 0..4 {
        let db_clone = db.clone();
        handles.push(thread::spawn(move || {
            for _ in 0..20 {
                let map = db_clone.get_rate_map(&[1, 2, 100, 200, 300]);
                let _ = map.len();
                thread::sleep(std::time::Duration::from_millis(1));
            }
        }));
    }

    for h in handles {
        h.join().unwrap();
    }

    let ids: Vec<i32> = (0..8 * 100).collect();
    assert_eq!(db.get_rate_map(&ids).len(), 8 * 20);
}

#[test]
fn test_get_updated_at_map() {
    let temp_dir = tempfile::tempdir().unwrap();
    let db_path = temp_dir.path().join("record_updated_at.db");
    let mut db = RecordDB::new(&db_path, Some("76561198000000001"));
    assert!(db.initialize());

    let before = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_secs() as i64;

    assert!(db.upsert(101, Mode::B4, Difficulty::NM, 98.5, false, false));
    assert!(db.upsert(102, Mode::B6, Difficulty::HD, 99.0, true, false));

    let map = db.get_updated_at_map(&[101, 102, 999]);
    assert_eq!(map.len(), 2);
    let updated_101 = map.get(&(101, Mode::B4, Difficulty::NM)).copied().unwrap();
    let updated_102 = map.get(&(102, Mode::B6, Difficulty::HD)).copied().unwrap();
    assert!(updated_101 >= before);
    assert!(updated_102 >= before);
}

#[test]
fn test_get_varchive_top50_summary_and_rating_map() {
    let temp_dir = tempfile::tempdir().unwrap();
    let db_path = temp_dir.path().join("record_varchive_top50.db");
    let mut db = RecordDB::new(&db_path, Some("76561198000000001"));
    assert!(db.initialize());

    let conn = db.open_conn().unwrap();
    for i in 1..=55 {
        let json = serde_json::json!({
            "score": 99.0 + (i as f64 * 0.01),
            "maxCombo": true,
            "updatedAt": "2026-08-21T00:00:00.000Z",
            "rating": 100.0 + (i as f64 * 1.0),
        });
        conn.execute(
            "INSERT INTO varchive_records (steam_id, song_id, button_mode, difficulty, raw_data)
             VALUES (?1, ?2, ?3, ?4, ?5)",
            rusqlite::params![
                "76561198000000001",
                i.to_string(),
                "4B",
                "SC",
                json.to_string(),
            ],
        )
        .unwrap();
    }

    let summary = db.get_varchive_top50_summary("76561198000000001", Mode::B4);
    assert_eq!(summary.total_recorded_count, 50);
    assert_eq!(summary.rank_map.len(), 50);
    assert_eq!(
        summary.rank_map.get(&(55, Mode::B4, Difficulty::SC)),
        Some(&1)
    );
    assert_eq!(
        summary.rank_map.get(&(6, Mode::B4, Difficulty::SC)),
        Some(&50)
    );
    assert_eq!(summary.cutoff_rating, 106.0);
    assert_eq!(summary.rank_map.get(&(5, Mode::B4, Difficulty::SC)), None);

    let rating_map = summary.rating_map;
    assert_eq!(rating_map.len(), 55, "순위 밖의 레이팅도 있다");
    assert_eq!(
        rating_map.get(&(55, Mode::B4, Difficulty::SC)),
        Some(&155.0)
    );
    assert_eq!(rating_map.get(&(6, Mode::B4, Difficulty::SC)), Some(&106.0));
    assert_eq!(rating_map.get(&(5, Mode::B4, Difficulty::SC)), Some(&105.0));
}

/// 서버가 일시적으로 빈 목록을 주면 전체 조회가 기존 Top-50 캐시를
/// 지워 버리면 안 된다. 빈 배열이면 기존 캐시를 보존하고 정상 종료한다.
#[test]
fn varchive_empty_merge_preserves_existing_cache() {
    let temp_dir = tempfile::tempdir().unwrap();
    let db_path = temp_dir.path().join("varchive_empty_merge.db");
    let mut db = RecordDB::new(&db_path, Some("76561198000000001"));
    assert!(db.initialize());

    let payload = serde_json::json!({
        "records": [
            {
                "title": "1234",
                "pattern": "SC",
                "score": 99.5,
                "maxCombo": true,
                "updatedAt": "2026-08-21T00:00:00.000Z",
                "rating": 155.0,
            }
        ]
    });
    db.merge_varchive_fetched_records("76561198000000001", Mode::B4, &payload, true)
        .unwrap();

    let ratings = || {
        db.get_varchive_top50_summary("76561198000000001", Mode::B4)
            .rating_map
    };
    let before = ratings();
    assert_eq!(before.len(), 1, "초기 병합 실패");
    assert_eq!(before.get(&(1234, Mode::B4, Difficulty::SC)), Some(&155.0));

    // 서버가 빈 배열을 반환하는 상황(일시적 장애/레이트 한도 등)
    let empty = serde_json::json!({ "records": [] });
    db.merge_varchive_fetched_records("76561198000000001", Mode::B4, &empty, true)
        .unwrap();

    let after = ratings();
    assert_eq!(
        after.len(),
        1,
        "빈 응답으로 캐시가 소실됨(공식 Top-50 랭크/레이팅 전량 손실)"
    );
    assert_eq!(after.get(&(1234, Mode::B4, Difficulty::SC)), Some(&155.0));
}

/// 숫자가 아닌 title 이나 알 수 없는 pattern 은 저장하지 않는다.
/// 저장하면 읽기 경로에서 song_id 0(실존 곡 "비상 ~Stay With Me~")으로 매핑된다.
#[test]
fn varchive_merge_skips_invalid_song_id_and_difficulty() {
    let temp_dir = tempfile::tempdir().unwrap();
    let db_path = temp_dir.path().join("varchive_invalid.db");
    let steam = "76561198000000001";
    let mut db = RecordDB::new(&db_path, Some(steam));
    assert!(db.initialize());

    let payload = serde_json::json!({
        "records": [
            { "title": "abc", "pattern": "SC", "score": 99.0, "maxCombo": true,
              "updatedAt": "2026-08-21T00:00:00.000Z", "rating": 150.0 },
            { "title": "42", "pattern": "XX", "score": 98.0, "maxCombo": false,
              "updatedAt": "2026-08-21T00:00:00.000Z", "rating": 140.0 },
            { "title": 7, "pattern": "MX", "score": 97.0, "maxCombo": false,
              "updatedAt": "2026-08-21T00:00:00.000Z", "rating": 130.0 }
        ]
    });
    db.merge_varchive_fetched_records(steam, Mode::B4, &payload, true)
        .unwrap();

    let stored: Vec<(String, String)> = {
        let conn = db.open_conn().unwrap();
        let mut stmt = conn
            .prepare("SELECT song_id, difficulty FROM varchive_records ORDER BY song_id")
            .unwrap();
        stmt.query_map([], |r| Ok((r.get(0)?, r.get(1)?)))
            .unwrap()
            .map(|r| r.unwrap())
            .collect()
    };
    assert_eq!(stored, vec![("7".to_string(), "MX".to_string())]);

    let map = db.load_varchive_records(steam);
    assert!(
        !map.keys().any(|(sid, _, _)| *sid == 0),
        "잘못된 title 이 song_id 0 으로 매핑됨"
    );
    assert!(map.contains_key(&(7, Mode::B4, Difficulty::MX)));
}

/// 쓰기 검증 이전에 이미 저장된 잘못된 행도 읽기에서 song_id 0 으로
/// 둔갑하면 안 된다(기존 사용자 DB 호환).
#[test]
fn load_varchive_records_skips_stored_unparsable_song_id() {
    let temp_dir = tempfile::tempdir().unwrap();
    let db_path = temp_dir.path().join("varchive_legacy_invalid.db");
    let steam = "76561198000000001";
    let mut db = RecordDB::new(&db_path, Some(steam));
    assert!(db.initialize());

    let raw = r#"{"title":"abc","pattern":"SC","score":99.0,"maxCombo":true,"updatedAt":"2026-08-21T00:00:00.000Z","rating":150.0}"#;
    db.open_conn()
        .unwrap()
        .execute(
            "INSERT INTO varchive_records (steam_id, song_id, button_mode, difficulty, raw_data)
             VALUES (?1, 'abc', ?2, 'SC', ?3)",
            params![steam, Mode::B4.as_str(), raw],
        )
        .unwrap();

    let map = db.load_varchive_records(steam);
    assert!(
        !map.contains_key(&(0, Mode::B4, Difficulty::SC)),
        "저장된 잘못된 title 이 song_id 0 으로 매핑됨"
    );
}

/// 업로드 뒤 서버에서 다시 읽지 못하면 레이팅과 시각이 없는 기록을 대신 넣는다.
#[test]
fn a_record_without_rating_keeps_the_known_rating() {
    let steam = "76561198000000001";
    let dir = tempfile::tempdir().unwrap();
    let mut db = RecordDB::new(dir.path().join("record.db"), Some(steam));
    assert!(db.initialize());
    let merge = |record: serde_json::Value| {
        let data = serde_json::json!({ "records": [record] });
        db.merge_varchive_fetched_records(steam, Mode::B4, &data, false)
            .unwrap();
    };
    let latest = || db.get_latest_updated_at_from_db(steam, Mode::B4);
    // 이전 버전은 시각을 빈 글자로 저장했다. 그것을 기준으로 증분 조회를 하면 안 된다.
    merge(
        serde_json::json!({"title": 2, "pattern": "SC", "score": 90.0, "maxCombo": 0, "updatedAt": ""}),
    );
    assert_eq!(latest(), None);

    let at = "2026-08-21T00:00:00.000Z";
    merge(
        serde_json::json!({"title": 1, "pattern": "SC", "score": 98.0, "maxCombo": 0, "updatedAt": at, "rating": 150.0}),
    );
    merge(serde_json::json!({"title": 1, "pattern": "SC", "score": 99.0, "maxCombo": true}));

    let key = (1, Mode::B4, Difficulty::SC);
    assert_eq!(db.load_varchive_records(steam)[&key], (99.0, true));
    let top = db.get_varchive_top50_summary(steam, Mode::B4);
    assert_eq!((top.rank_map[&key], top.rating_map[&key]), (1, 150.0));
    assert_eq!(latest().as_deref(), Some(at));
}

#[test]
fn an_unreadable_varchive_record_is_skipped_alone() {
    let steam = "76561198000000001";
    let dir = tempfile::tempdir().unwrap();
    let mut db = RecordDB::new(dir.path().join("record.db"), Some(steam));
    assert!(db.initialize());
    let good = serde_json::json!({"title": 1, "pattern": "SC", "score": 99.0, "maxCombo": 1, "rating": 150.0});
    let bad = [
        serde_json::json!({"pattern": "SC", "score": 99.0}),
        serde_json::json!({"title": 2, "score": 99.0}),
        serde_json::json!({"title": 3, "pattern": "SC", "score": null, "maxCombo": null}),
        serde_json::json!("text"),
    ];
    let mut records = bad.to_vec();
    records.push(good);
    let merge = |records: &[serde_json::Value]| {
        let data = serde_json::json!({ "records": records });
        db.merge_varchive_fetched_records(steam, Mode::B4, &data, true)
            .unwrap();
        db.load_varchive_records(steam)
    };
    let expected = HashMap::from([((1, Mode::B4, Difficulty::SC), (99.0, true))]);
    assert_eq!(merge(&records), expected);
    // 읽을 수 있는 기록이 하나도 없으면 있던 것을 지우지 않는다.
    assert_eq!(merge(&bad[..2]), expected);
}

/// 비어 있지 않은 갱신은 기존 목록을 대체해야 한다(기존 동작 유지).
#[test]
fn varchive_non_empty_merge_replaces_previous_entries() {
    let temp_dir = tempfile::tempdir().unwrap();
    let db_path = temp_dir.path().join("varchive_replace.db");
    let mut db = RecordDB::new(&db_path, Some("76561198000000001"));
    assert!(db.initialize());

    let first = serde_json::json!({
        "records": [{
            "title": "111", "pattern": "SC", "score": 98.0,
            "maxCombo": false, "updatedAt": "2026-08-21T00:00:00.000Z",
            "rating": 150.0,
        }]
    });
    db.merge_varchive_fetched_records("76561198000000001", Mode::B4, &first, true)
        .unwrap();

    let second = serde_json::json!({
        "records": [{
            "title": "222", "pattern": "SC", "score": 99.0,
            "maxCombo": true, "updatedAt": "2026-08-22T00:00:00.000Z",
            "rating": 151.0,
        }]
    });
    db.merge_varchive_fetched_records("76561198000000001", Mode::B4, &second, true)
        .unwrap();

    let map = db
        .get_varchive_top50_summary("76561198000000001", Mode::B4)
        .rating_map;
    assert!(
        !map.contains_key(&(111, Mode::B4, Difficulty::SC)),
        "전체 조회가 기존 항목을 대체해야 함"
    );
    assert_eq!(map.get(&(222, Mode::B4, Difficulty::SC)), Some(&151.0));
}

#[test]
fn test_get_recent_records() {
    let temp_dir = tempfile::tempdir().unwrap();
    let db_path = temp_dir.path().join("record_recent.db");
    let mut db = RecordDB::new(&db_path, Some("76561198000000001"));
    assert!(db.initialize());

    let conn = db.open_conn().unwrap();
    for i in 1..=5 {
        conn.execute(
            "INSERT INTO play_events (steam_id, song_id, button_mode, difficulty, rate, is_max_combo, played_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
            rusqlite::params![
                "76561198000000001",
                i.to_string(),
                "4B",
                "NM",
                98.0 + (i as f64 * 0.2),
                1,
                1000 + i * 10,
            ],
        ).unwrap();
    }

    let recent = db.get_recent_records("76561198000000001", Mode::B4, 3);
    assert_eq!(recent.len(), 3);
    assert_eq!(recent[0].song_id, 5);
    assert_eq!(recent[0].updated_at, 1050);
    assert_eq!(recent[1].song_id, 4);
    assert_eq!(recent[2].song_id, 3);
}

#[test]
fn test_play_events_logging_and_deduplication() {
    let temp_dir = tempfile::tempdir().unwrap();
    let db_path = temp_dir.path().join("record_play_events.db");
    let mut db = RecordDB::new(&db_path, Some("76561198000000001"));
    assert!(db.initialize());

    let event1 = VerifiedPlayEvent {
        song_id: 100,
        mode: Mode::B4,
        diff: Difficulty::SC,
        rate: 98.5,
        is_max_combo: true,
        is_result_screen: true,
    };

    // 1. 정상 결과창 이벤트 로깅 성공
    assert!(db.insert_play_event(&event1, 1000));

    // 2. 45초 이내 동일 패턴 재진입 (레벨업 팝업 가림 후 복귀) -> 디바운스 차단 (false)
    let dup_event = VerifiedPlayEvent {
        song_id: 100,
        mode: Mode::B4,
        diff: Difficulty::SC,
        rate: 98.5,
        is_max_combo: true,
        is_result_screen: true,
    };
    assert!(!db.insert_play_event(&dup_event, 1010)); // 10초 후 재진입 시도

    // 3. 45초 초과 후 다음 판 플레이 -> 삽입 성공
    let next_event = VerifiedPlayEvent {
        song_id: 100,
        mode: Mode::B4,
        diff: Difficulty::SC,
        rate: 99.0,
        is_max_combo: true,
        is_result_screen: true,
    };
    assert!(db.insert_play_event(&next_event, 1060)); // 60초 후 플레이

    // 4. 선곡 화면 이벤트는 play_events 삽입 거부
    let song_select_event = VerifiedPlayEvent {
        song_id: 101,
        mode: Mode::B4,
        diff: Difficulty::NM,
        rate: 99.9,
        is_max_combo: true,
        is_result_screen: false,
    };
    assert!(!db.insert_play_event(&song_select_event, 1100));

    // 5. MAX COMBO 연출 지연으로 45초 내에 뒤늦게 is_max_combo = true가 들어온 경우: In-place UPDATE 성공
    // 처음 1200초에 MC false로 들어갔다고 가정할 때, 1201초에 MC true로 오면 update 성공
    let pre_mc_event = VerifiedPlayEvent {
        song_id: 200,
        mode: Mode::B4,
        diff: Difficulty::SC,
        rate: 98.0,
        is_max_combo: false,
        is_result_screen: true,
    };
    assert!(db.insert_play_event(&pre_mc_event, 1200));
    let post_mc_event = VerifiedPlayEvent {
        song_id: 200,
        mode: Mode::B4,
        diff: Difficulty::SC,
        rate: 98.0,
        is_max_combo: true,
        is_result_screen: true,
    };
    assert!(db.insert_play_event(&post_mc_event, 1201)); // In-place UPDATE로 true 반환

    // 6. get_recent_records가 play_events에서 최신 상태를 조회하는지 검증 (MC가 1로 갱신됨)
    let recent = db.get_recent_records("76561198000000001", Mode::B4, 10);
    assert_eq!(recent.len(), 3);
    assert_eq!(recent[0].song_id, 200);
    assert!(recent[0].is_max_combo); // MC가 true로 갱신되었음
    assert_eq!(recent[1].song_id, 100);
    assert_eq!(recent[1].updated_at, 1060);
    assert_eq!(recent[2].song_id, 100);
    assert_eq!(recent[2].updated_at, 1000);
}

/// play_events가 limit 미만일 때 records로 보충하되 중복 제거하는 fallback 검증.
///
/// 테스트 시나리오:
/// play_events(실제 완주 로그)만을 100% 조회하며,
/// 선곡창 휠 스크롤로 오염될 수 있는 records 테이블의 허위 레코드는 끌어오지 않음을 검증한다.
#[test]
fn test_recent_records_exclusive_play_events_without_records_pollution() {
    let temp_dir = tempfile::tempdir().unwrap();
    let db_path = temp_dir.path().join("record_fallback.db");
    let mut db = RecordDB::new(&db_path, Some("76561198000000001"));
    assert!(db.initialize());

    let conn = db.open_conn().unwrap();

    // records 테이블: 5건 (갱신 시각 기준 정렬)
    // 곡 100(SC)은 play_events에도 존재 → 중복 제거 대상
    for &(sid, diff, rate, ts) in &[
        (100, "SC", 97.5, 900), // play_events와 중복 (스킵 대상)
        (200, "NM", 96.0, 800),
        (201, "NM", 95.5, 700),
        (202, "NM", 95.0, 600),
        (203, "NM", 94.0, 500),
    ] {
        conn.execute(
            "INSERT INTO records (steam_id, song_id, button_mode, difficulty, rate, is_max_combo, updated_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
            rusqlite::params![
                "76561198000000001",
                sid.to_string(),
                "4B",
                diff,
                rate,
                0,
                ts,
            ],
        )
        .unwrap();
    }

    // play_events 테이블: 2건 (실제 플레이 이력)
    for (sid, diff, rate, ts) in [(100, "SC", 98.5, 2000), (101, "SC", 97.0, 1900)] {
        conn.execute(
            "INSERT INTO play_events (steam_id, song_id, button_mode, difficulty, rate, is_max_combo, played_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
            rusqlite::params![
                "76561198000000001",
                sid.to_string(),
                "4B",
                diff,
                rate,
                0,
                ts,
            ],
        )
        .unwrap();
    }
    drop(conn);

    // play_events 테이블의 실제 완주 기록만 정확하게 반환함을 검증
    // records 테이블(선곡창 휠 스크롤 오염)은 세션 이력으로 끌어오지 않음
    let recent = db.get_recent_records("76561198000000001", Mode::B4, 5);
    assert_eq!(recent.len(), 2);
    assert_eq!(recent[0].song_id, 100);
    assert_eq!(recent[0].updated_at, 2000); // play_events의 played_at
    assert_eq!(recent[1].song_id, 101);
    assert_eq!(recent[1].updated_at, 1900);

    // limit=1일 때 최신 1건만 반환
    let recent_small = db.get_recent_records("76561198000000001", Mode::B4, 1);
    assert_eq!(recent_small.len(), 1);
    assert_eq!(recent_small[0].song_id, 100);

    // play_events가 없는 모드는 0건 반환 (records 테이블의 허위 레코드를 끌어오지 않음)
    let recent_6b = db.get_recent_records("76561198000000001", Mode::B6, 5);
    assert_eq!(recent_6b.len(), 0);
}

#[test]
fn test_song_select_browsing_preserves_records_updated_at() {
    let temp_dir = tempfile::tempdir().unwrap();
    let db_path = temp_dir.path().join("record_updated_at.db");
    let mut db = RecordDB::new(&db_path, Some("76561198000000001"));
    assert!(db.initialize());

    let conn = db.open_conn().unwrap();
    let old_timestamp = 1700000000i64; // 과거 시각

    // 1. 과거 기록 삽입 (rate: 98.5%, is_max_combo: 0, updated_at: 1700000000)
    conn.execute(
        "INSERT INTO records (steam_id, song_id, button_mode, difficulty, rate, is_max_combo, updated_at)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
        rusqlite::params![
            "76561198000000001",
            "100",
            "4B",
            "SC",
            98.5,
            0,
            old_timestamp,
        ],
    )
    .unwrap();
    drop(conn);

    // 2. 선곡창(only_if_improved = false)에서 동일한 값으로 upsert 호출
    let updated = db.upsert(100, Mode::B4, Difficulty::SC, 98.5, false, false);
    assert!(!updated, "동일한 기록 재방문 시 쓰기를 스킵해야 함");

    // 3. updated_at이 과거 시각 그대로 보존되었는지 검증
    let conn = db.open_conn().unwrap();
    let current_ts: i64 = conn
        .query_row(
            "SELECT updated_at FROM records WHERE steam_id = '76561198000000001' AND song_id = '100'",
            [],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(
        current_ts, old_timestamp,
        "선곡창 탐색으로 기존 updated_at이 오염되지 않아야 함"
    );

    // 4. 점수가 개선된 경우(98.5 -> 99.0)에는 updated_at이 현재로 갱신됨을 검증
    let improved = db.upsert(100, Mode::B4, Difficulty::SC, 99.0, false, false);
    assert!(improved);

    let new_ts: i64 = conn
        .query_row(
            "SELECT updated_at FROM records WHERE steam_id = '76561198000000001' AND song_id = '100'",
            [],
            |row| row.get(0),
        )
        .unwrap();
    assert!(
        new_ts > old_timestamp,
        "실제 점수 개선 시에는 updated_at이 갱신되어야 함"
    );
}

#[test]
fn upsert_keeps_the_better_value_or_takes_the_screen() {
    let dir = tempfile::tempdir().unwrap();
    let mut db = RecordDB::new(dir.path().join("record.db"), None);
    assert!(db.initialize());
    let save = |rate, max_combo, only_if_improved| {
        let saved = db.upsert(
            1,
            Mode::B4,
            Difficulty::SC,
            rate,
            max_combo,
            only_if_improved,
        );
        (saved, db.get(1, Mode::B4, Difficulty::SC).unwrap())
    };
    assert_eq!(save(98.0, false, true), (true, (98.0, false)));
    // 결과창: 하나라도 나아지면 저장하고, 나은 쪽을 남긴다.
    assert_eq!(save(97.0, false, true), (false, (98.0, false)));
    assert_eq!(save(97.0, true, true), (true, (98.0, true)));
    assert_eq!(save(99.0, false, true), (true, (99.0, true)));
    // 선곡창: 화면의 값이 맞다. 0.001보다 작은 차이는 같은 값이다.
    assert_eq!(save(99.0005, true, false), (false, (99.0, true)));
    assert_eq!(save(97.0, false, false), (true, (97.0, false)));
}

#[test]
fn a_record_better_by_one_step_needs_upload() {
    for step in 9000..10000 {
        let rate = |step: i32| step as f32 / 100.0;
        let varchive = Some((rate(step), true));
        assert!(needs_upload((rate(step + 1), false), varchive), "{step}");
        assert!(!needs_upload((rate(step), true), varchive), "{step}");
        assert!(!needs_upload((rate(step - 1), true), varchive), "{step}");
    }
    assert!(needs_upload((95.0, true), Some((99.0, false))));
    assert!(needs_upload((95.0, false), None));
    assert!(!needs_upload((0.0, false), None));
}

#[test]
fn sync_candidates_follow_needs_upload() {
    let steam = "76561198000000001";
    let dir = tempfile::tempdir().unwrap();
    let mut db = RecordDB::new(dir.path().join("record.db"), Some(steam));
    assert!(db.initialize());
    // (곡, 로컬, V-Archive): 0.01 높음, 같음, 낮음
    let songs = [(1, 99.02f32, 99.01), (2, 99.02, 99.02), (3, 99.0, 99.02)];
    let records: Vec<_> = songs
        .iter()
        .map(|(id, _, score)| {
            serde_json::json!({"title": id, "pattern": "SC", "score": score, "maxCombo": false})
        })
        .collect();
    let payload = serde_json::json!({ "records": records });
    db.merge_varchive_fetched_records(steam, Mode::B4, &payload, false)
        .unwrap();
    for (id, local, _) in songs {
        db.upsert(id, Mode::B4, Difficulty::SC, local.into(), false, false);
    }
    db.upsert(4, Mode::B4, Difficulty::SC, 90.0, false, false);

    let mut found: Vec<i32> = db
        .query_sync_candidates(steam)
        .iter()
        .map(|row| row.song_id)
        .collect();
    found.sort();
    assert_eq!(found, [1, 4]);
}

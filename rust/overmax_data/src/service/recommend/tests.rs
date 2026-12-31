use std::collections::HashMap;
use std::sync::Arc;
use std::time::Duration;

use overmax_core::{Difficulty, Mode};

use crate::community::client::VArchiveDB;
use crate::service::recommend::local::LocalFloorRecommender;
use crate::service::recommend::scoring::{
    calculate_performance_rating, derive_recommend_reason, derive_recommended_level,
    derive_skill_profile, floor_to_pad_level, pad_level_to_floor, retry_priority,
    session_flow_score, top50_boundary_score, GaussianSkill, SessionPlayInfo, SessionTrend,
    SessionTrendState, SkillProfile,
};
use crate::service::recommend::strategy::{now_unix, shuffle_new_songs};
use crate::service::recommend::{
    ProviderCacheReader, RecommendContext, RecommendReasonKind, RecommendResult, RecommendStrategy,
    Recommender, VaryDim,
};
use crate::service::record_manager::RecordManager;

fn ctx(song_id: i32) -> RecommendContext {
    RecommendContext {
        song_id,
        button_mode: Mode::B4,
        difficulty: Difficulty::SC,
        max_results: 6,
        v_id: None,
        strategy: RecommendStrategy::Smart,
        target_rate: 99.0,
    }
}

/// 4B SC가 모두 같은 층인 곡들.
fn same_floor_songs(songs: &[(i32, &str)]) -> Arc<VArchiveDB> {
    let songs = songs.iter().map(|(id, name)| {
        serde_json::json!({
            "name": name,
            "title": id.to_string(),
            "composer": "Artist",
            "dlcCode": "RV",
            "patterns": { "4B": { "SC": { "level": 14, "floorName": "14.2" } } }
        })
    });
    let mut vdb = VArchiveDB::new();
    vdb.songs = songs.map(|s| serde_json::from_value(s).unwrap()).collect();
    Arc::new(vdb)
}

fn no_records(dir: &std::path::Path) -> Arc<RecordManager> {
    let db = crate::store::record_db::RecordDB::new(dir.join("record.db"), None);
    Arc::new(RecordManager::new(Arc::new(db)))
}

#[test]
fn external_recommendations_replace_the_local_list() {
    let dir = tempfile::tempdir().unwrap();
    let songs = [(1, "One"), (101, "Song 101"), (102, "Song 102")];
    let recommender = Recommender::new(same_floor_songs(&songs), no_records(dir.path()));
    let with_provider = |ttl| {
        let reader = ProviderCacheReader::new(dir.path(), vec![VaryDim::Mode], ttl);
        recommender.clone().with_provider(reader)
    };
    let names = |result: RecommendResult| -> Vec<String> {
        result.entries.into_iter().map(|e| e.song_name).collect()
    };
    let local = names(recommender.recommend(&ctx(1)));
    assert_eq!(local.len(), 2);
    assert!(local.iter().all(|name| name.starts_with("Song 10")));
    let provided = with_provider(Duration::from_secs(3600));
    assert_eq!(
        names(provided.recommend(&ctx(1))),
        local,
        "받은 파일이 없다"
    );

    let received = r#"{
        "protocol": "overmax-recommend/1",
        "entries": [
            { "song_id": 1, "mode": "4B", "diff": "HD" },
            { "song_id": 999, "mode": "4B", "diff": "SC", "score": 99.0 },
            { "song_id": 102, "mode": "4B", "diff": "SC", "score": 98.5, "reason": "인기곡" }
        ]
    }"#;
    std::fs::write(dir.path().join("B4.json"), received).unwrap();
    let result = provided.recommend(&ctx(1));
    assert_eq!(result.entries[0].score, Some(98.5));
    let reason = result.entries[0].reason.as_ref().unwrap();
    assert_eq!(reason.kind, RecommendReasonKind::Provider);
    assert_eq!(reason.detail, "인기곡");
    assert!(
        result.entries[0].floor_name.is_some(),
        "난이도 이름은 곡 목록의 것이다"
    );
    assert_eq!(result.entries[1].reason, None);
    assert_eq!(result.total_count, 3, "평균은 로컬에서 구한다");
    assert_eq!(names(result), ["Song 102", "One"], "모르는 곡은 빠진다");
    let expired = with_provider(Duration::ZERO);
    assert_eq!(
        names(expired.recommend(&ctx(1))),
        ["Song 102", "One"],
        "새 답이 올 때까지 앞의 결과를 보여 준다"
    );

    let mut one = ctx(1);
    one.max_results = 1;
    assert_eq!(names(provided.recommend(&one)), ["Song 102"]);

    let updated = provided.with_varchive_db(same_floor_songs(&[(1, "One"), (102, "New name")]));
    assert_eq!(names(updated.recommend(&ctx(1))), ["New name", "One"]);
}
#[test]
fn test_smart_recommend_false_sorts_by_classic_rate_and_omits_reason() {
    let mut vdb = VArchiveDB::new();
    let song1 = serde_json::json!({
        "name": "Song 1",
        "title": "1",
        "composer": "Artist A",
        "dlcCode": "RV",
        "patterns": {
            "4B": {
                "SC": {
                    "level": 13,
                    "floorName": "13.0"
                }
            }
        }
    });
    let song2 = serde_json::json!({
        "name": "Song 2",
        "title": "2",
        "composer": "Artist B",
        "dlcCode": "RV",
        "patterns": {
            "4B": {
                "SC": {
                    "level": 13,
                    "floorName": "13.0"
                }
            }
        }
    });
    let song3 = serde_json::json!({
        "name": "Song 3",
        "title": "3",
        "composer": "Artist C",
        "dlcCode": "RV",
        "patterns": {
            "4B": {
                "SC": {
                    "level": 13,
                    "floorName": "13.0"
                }
            }
        }
    });
    vdb.songs = vec![
        serde_json::from_value(song1).unwrap(),
        serde_json::from_value(song2).unwrap(),
        serde_json::from_value(song3).unwrap(),
    ];

    let temp_dir = std::env::temp_dir().join("overmax_test_classic_sort");
    let _ = std::fs::create_dir_all(&temp_dir);
    let db_path = temp_dir.join("record.db");
    let mut db = crate::store::record_db::RecordDB::new(&db_path, None);
    assert!(db.initialize());
    db.upsert(2, Mode::B4, Difficulty::SC, 95.0, false, false);
    db.upsert(3, Mode::B4, Difficulty::SC, 99.0, false, false);

    let rdb = Arc::new(RecordManager::new(Arc::new(db)));
    let recommender = Recommender::new(Arc::new(vdb), rdb);

    let ctx = RecommendContext {
        song_id: 1,
        button_mode: Mode::B4,
        difficulty: Difficulty::SC,
        max_results: 10,
        v_id: None,
        strategy: RecommendStrategy::Classic,
        target_rate: 99.0,
    };

    let entries = recommender.recommend(&ctx).entries;
    assert_eq!(entries.len(), 2);
    assert_eq!(entries[0].song_id, 2);
    assert_eq!(entries[0].rate, Some(95.0));
    assert_eq!(entries[0].reason, None);

    assert_eq!(entries[1].song_id, 3);
    assert_eq!(entries[1].rate, Some(99.0));
    assert_eq!(entries[1].reason, None);

    let _ = std::fs::remove_dir_all(&temp_dir);
}

/// 새 곡은 점수가 같다. 늘 곡 목록의 앞쪽만 나오면 안 되고, 같은 화면에서 바뀌어도 안 된다.
#[test]
fn new_songs_take_turns() {
    let dir = tempfile::tempdir().unwrap();
    let songs: Vec<(i32, &str)> = (0..40).map(|id| (id, "Song")).collect();
    let mut db = crate::store::record_db::RecordDB::new(dir.path().join("record.db"), None);
    assert!(db.initialize());
    db.upsert(5, Mode::B4, Difficulty::SC, 95.0, false, false);
    let records = Arc::new(RecordManager::new(Arc::new(db)));
    let local = LocalFloorRecommender::new(same_floor_songs(&songs), records);
    let order = |picked: i32, day: i64| -> Vec<i32> {
        let ctx = ctx(picked);
        let mut candidates = local.same_floor(&ctx);
        shuffle_new_songs(&ctx, day, &mut candidates);
        candidates.iter().map(|c| c.song_id).collect()
    };

    let first = order(1, 100);
    assert_eq!(order(1, 100), first, "같은 화면");
    assert_ne!(order(2, 100), first, "다른 곡을 고름");
    assert_ne!(order(1, 101), first, "다음 날");
    assert_eq!(first[5], 5, "기록이 있는 곡은 제자리다");

    let shown: std::collections::HashSet<i32> = (0..40)
        .flat_map(|picked| order(picked, 100).into_iter().take(5))
        .collect();
    assert!(shown.len() > 30, "{} of 39", shown.len());
}

/// 새 곡은 사유가 있는 곡에 자리를 내주지만 3곡은 남는다. 사유가 없는 곡에는 내주지 않는다.
#[test]
fn new_songs_give_way_to_songs_with_a_reason() {
    let songs: Vec<(i32, &str)> = (0..40).map(|id| (id, "Song")).collect();
    // 95%는 재도전(4.5점)이라 새 곡(5점)보다 낮고, 99.5%는 추천할 이유가 없다.
    for (retry, no_reason, new_songs) in [(0, 5, 6), (1, 5, 5), (3, 5, 3), (5, 0, 3)] {
        let dir = tempfile::tempdir().unwrap();
        let mut db = crate::store::record_db::RecordDB::new(dir.path().join("record.db"), None);
        assert!(db.initialize());
        let long_ago = now_unix() - 30 * 86_400;
        for id in 1..=retry + no_reason {
            let rate = if id <= retry { 95.0 } else { 99.5 };
            db.upsert(id, Mode::B4, Difficulty::SC, rate, false, false);
        }
        let conn = db.open_conn().unwrap();
        conn.execute("UPDATE records SET updated_at = ?1", [long_ago])
            .unwrap();
        conn.execute("DELETE FROM play_events", []).unwrap();
        drop(conn);
        let records = Arc::new(RecordManager::new(Arc::new(db)));
        records.refresh();
        let entries = Recommender::new(same_floor_songs(&songs), records)
            .recommend(&ctx(0))
            .entries;

        assert_eq!(entries.len(), 6);
        let kinds = |kind| {
            let reason = |e: &&crate::service::recommend::RecommendEntry| {
                e.reason.as_ref().map(|r| r.kind) == Some(kind)
            };
            entries.iter().filter(reason).count()
        };
        assert_eq!(kinds(RecommendReasonKind::Unplayed), new_songs);
        assert_eq!(kinds(RecommendReasonKind::Retry), 6 - new_songs);
    }
}

#[test]
fn an_unknown_song_has_no_average() {
    let dir = tempfile::tempdir().unwrap();
    let recommender = Recommender::new(same_floor_songs(&[]), no_records(dir.path()));
    let result = recommender.recommend(&ctx(1));
    assert_eq!(result.avg_rate, -1.0);
}

#[test]
fn test_derive_recommended_level() {
    let now = 100000;
    let profile_15 = SkillProfile {
        sc: GaussianSkill::new(14.8, 1.0, 50),
        pad: GaussianSkill::new(15.0, 1.0, 0),
    };
    let empty_profile = SkillProfile {
        sc: GaussianSkill::new(0.0, 1.5, 0),
        pad: GaussianSkill::new(0.0, 2.0, 0),
    };

    // 1. Top 50 기반 초기 권장 레벨 (세션 0판): SC 14.8 -> SC 15
    assert_eq!(
        derive_recommended_level(None, &[], Difficulty::SC, &profile_15, 99.0),
        Some("SC 15".to_string())
    );

    // 2. [사용자 제보 버그 검증] Top 50 SC 15 유저가 세션 첫 판으로 손풀기 SC 5.0을 플레이했을 때
    //    권장 레벨이 SC 5로 급락하지 않고 Top 50 앵커(SC 15)로 완벽 방어됨을 검증!
    let warmup_single_play = vec![SessionPlayInfo {
        rating: 66.0, // 5.0층 99.8%
        floor: 5.0,
        rate: 99.8,
        diff: Difficulty::SC,
        is_max_combo: true,
        updated_at: now - 100,
    }];
    let warmup_single_state = SessionTrendState {
        trend: SessionTrend::Steady,
        avg_rating: 66.0,
    };
    let rec_level_warmup_guard = derive_recommended_level(
        Some(&warmup_single_state),
        &warmup_single_play,
        Difficulty::SC,
        &profile_15,
        99.0,
    );
    assert_eq!(
        rec_level_warmup_guard,
        Some("SC 15".to_string()),
        "Single warmup play (SC 5) must NOT drag recommended level down from Top 50 anchor (SC 15)"
    );

    // 3. 실전곡 1판(SC 14.0) 추가 시 스근한 블렌딩 (75% Top 50 + 25% Session -> 14.6 -> SC 15)
    let mixed_plays = vec![
        SessionPlayInfo {
            rating: 180.0,
            floor: 14.0,
            rate: 98.0,
            diff: Difficulty::SC,
            is_max_combo: false,
            updated_at: now - 50,
        },
        SessionPlayInfo {
            rating: 66.0,
            floor: 5.0,
            rate: 99.8,
            diff: Difficulty::SC,
            is_max_combo: true,
            updated_at: now - 300,
        },
    ];
    let mixed_state = SessionTrendState {
        trend: SessionTrend::Steady,
        avg_rating: 180.0,
    };
    assert_eq!(
        derive_recommended_level(
            Some(&mixed_state),
            &mixed_plays,
            Difficulty::SC,
            &profile_15,
            99.0,
        ),
        Some("SC 15".to_string())
    );

    // 4. 주력 플레이 4판 누적 시 세션 데이터 100% 반영 + Climbing 모멘텀 (+0.3)
    let session_4_plays = vec![
        SessionPlayInfo {
            rating: 174.8,
            floor: 13.8,
            rate: 99.0,
            diff: Difficulty::SC,
            is_max_combo: false,
            updated_at: now - 50,
        },
        SessionPlayInfo {
            rating: 174.8,
            floor: 13.8,
            rate: 99.0,
            diff: Difficulty::SC,
            is_max_combo: false,
            updated_at: now - 150,
        },
        SessionPlayInfo {
            rating: 174.8,
            floor: 13.8,
            rate: 99.0,
            diff: Difficulty::SC,
            is_max_combo: false,
            updated_at: now - 250,
        },
        SessionPlayInfo {
            rating: 174.8,
            floor: 13.8,
            rate: 99.0,
            diff: Difficulty::SC,
            is_max_combo: false,
            updated_at: now - 350,
        },
    ];
    let climbing_state = SessionTrendState {
        trend: SessionTrend::Climbing,
        avg_rating: 174.8,
    };
    assert_eq!(
        derive_recommended_level(
            Some(&climbing_state),
            &session_4_plays,
            Difficulty::SC,
            &profile_15,
            99.0,
        ),
        Some("SC 14".to_string()) // 13.8 + 0.3 = 14.1 -> SC 14
    );

    // 5. Top 50 기록이 없는 경우
    assert_eq!(
        derive_recommended_level(None, &[], Difficulty::SC, &empty_profile, 99.0),
        None
    );

    // 6. Top 50 기록이 없고 세션 기록만 1판 있을 때
    let one_play = |floor| {
        let play = SessionPlayInfo {
            rating: calculate_performance_rating(floor, 99.0),
            floor,
            rate: 99.0,
            diff: Difficulty::MX,
            is_max_combo: false,
            updated_at: now - 100,
        };
        derive_recommended_level(None, &[play], Difficulty::MX, &empty_profile, 99.0).unwrap()
    };
    assert_eq!(one_play(2.3), "12 (SC 2)");
    assert_eq!(one_play(7.0), "14 (SC 7)");
    assert_eq!(
        one_play(pad_level_to_floor(8)),
        "8",
        "10 이하는 SC를 함께 적지 않는다"
    );
}

#[test]
fn retry_priority_weights_gap_by_recency_and_grace_period() {
    let now = 1_000_000i64;

    assert_eq!(retry_priority(99.5, None, now), 0.0);
    assert!((retry_priority(95.0, None, now) - 4.5).abs() < 1e-6);
    assert!((retry_priority(91.0, None, now) - 8.5).abs() < 1e-6);

    let played_1h_ago = now - 3600;
    assert_eq!(retry_priority(91.0, Some(played_1h_ago), now), 0.0);

    let played_6h_ago = now - 6 * 3600;
    assert_eq!(retry_priority(91.0, Some(played_6h_ago), now), 0.0);

    let played_12h_ago = now - 12 * 3600;
    assert_eq!(retry_priority(91.0, Some(played_12h_ago), now), 0.0);

    let played_7d_ago = now - (7 * 86400 + 12 * 3600);
    let p_7d = retry_priority(91.0, Some(played_7d_ago), now);
    assert!((p_7d - (8.5 * 0.5)).abs() < 0.05);

    let played_15d_ago = now - 15 * 86400;
    let p_15d = retry_priority(91.0, Some(played_15d_ago), now);
    assert!((p_15d - 8.5).abs() < 1e-6);

    let played_60d_ago = now - 60 * 86400;
    let p_60d = retry_priority(91.0, Some(played_60d_ago), now);
    assert!((p_60d - 8.5).abs() < 1e-6);
}

#[test]
fn test_top50_boundary_score_cases() {
    let cutoff = 175.0;

    assert_eq!(top50_boundary_score(Some(174.5), None, cutoff, 40), 0.0);
    assert_eq!(top50_boundary_score(Some(174.5), None, 0.0, 50), 0.0);

    assert_eq!(top50_boundary_score(Some(180.0), Some(41), cutoff, 50), 3.0);
    assert_eq!(top50_boundary_score(Some(175.0), Some(50), cutoff, 50), 5.0);
    assert_eq!(top50_boundary_score(Some(190.0), Some(10), cutoff, 50), 0.0);
    assert_eq!(top50_boundary_score(Some(175.0), Some(10), cutoff, 50), 0.0);

    let near_cutoff = top50_boundary_score(Some(174.8), None, cutoff, 50);
    assert!(
        near_cutoff > 5.0 && near_cutoff <= 6.0,
        "delta 0.2 should be near max bonus, got {}",
        near_cutoff
    );

    let mid_cutoff = top50_boundary_score(Some(174.0), None, cutoff, 50);
    assert!(
        (mid_cutoff - 3.0).abs() < 0.1,
        "delta 1.0 should be half bonus (3.0), got {}",
        mid_cutoff
    );

    assert_eq!(top50_boundary_score(Some(172.5), None, cutoff, 50), 0.0);
    assert_eq!(top50_boundary_score(Some(176.0), None, cutoff, 50), 0.0);
}

#[test]
fn test_session_flow_score_and_timeout() {
    let now = 1_000_000i64;

    // 13층 97.5%의 레이팅은 138.7, 98.5%는 156.0이다.
    let flow = |rate, avg_rating, trend| {
        let state = SessionTrendState { trend, avg_rating };
        session_flow_score(13.0, rate, &state)
    };
    assert_eq!(flow(98.5, 156.0, SessionTrend::Steady), 3.0);
    assert_eq!(flow(98.5, 161.0, SessionTrend::Steady), 0.0);
    assert_eq!(flow(98.5, 162.0, SessionTrend::Climbing), 4.0);
    assert_eq!(flow(98.5, 156.0, SessionTrend::Climbing), 0.0);
    assert_eq!(flow(98.5, 140.0, SessionTrend::Recovery), 4.0);
    assert_eq!(flow(98.5, 156.0, SessionTrend::Recovery), 0.0);
    let expired_plays = vec![SessionPlayInfo {
        rating: 160.0,
        floor: 13.0,
        rate: 98.0,
        diff: Difficulty::SC,
        is_max_combo: false,
        updated_at: now - 5 * 3600,
    }];
    assert_eq!(SessionTrend::analyze_session(&expired_plays, now), None);

    let active_plays = vec![SessionPlayInfo {
        rating: 160.0,
        floor: 13.0,
        rate: 98.0,
        diff: Difficulty::SC,
        is_max_combo: false,
        updated_at: now - 2 * 3600,
    }];
    assert!(SessionTrend::analyze_session(&active_plays, now).is_some());
}

#[test]
fn test_recommend_reason_multi_signal_convergence() {
    let skill = GaussianSkill::new(12.0, 1.0, 50);

    let r_attack = derive_recommend_reason(
        1.0,
        5.5,
        2.0,
        None,
        Some(SessionTrend::Climbing),
        12.5,
        &skill,
    );
    assert_eq!(
        r_attack.map(|r| r.kind),
        Some(RecommendReasonKind::Top50Attack)
    );

    let r_defend = derive_recommend_reason(
        2.0,
        4.5,
        3.0,
        Some(45),
        Some(SessionTrend::Climbing),
        12.5,
        &skill,
    );
    assert_eq!(
        r_defend.map(|r| r.kind),
        Some(RecommendReasonKind::Top50Defend)
    );

    let r_retry = derive_recommend_reason(
        8.5,
        0.0,
        2.0,
        None,
        Some(SessionTrend::Steady),
        12.0,
        &skill,
    );
    assert_eq!(r_retry.map(|r| r.kind), Some(RecommendReasonKind::Retry));

    let r_climb = derive_recommend_reason(
        0.5,
        0.0,
        4.0,
        None,
        Some(SessionTrend::Climbing),
        12.5,
        &skill,
    );
    assert_eq!(r_climb.map(|r| r.kind), Some(RecommendReasonKind::Climbing));

    // Recovery zone (10.0 <= 12.0 - 0.8*1.0 = 11.2)
    let r_recovery = derive_recommend_reason(
        0.5,
        0.0,
        4.0,
        None,
        Some(SessionTrend::Recovery),
        10.0,
        &skill,
    );
    assert_eq!(
        r_recovery.map(|r| r.kind),
        Some(RecommendReasonKind::Recovery)
    );

    let r_none = derive_recommend_reason(
        0.2,
        0.0,
        0.5,
        None,
        Some(SessionTrend::Steady),
        12.0,
        &skill,
    );
    assert_eq!(r_none, None);
}

#[test]
fn test_derive_recommend_reason() {
    let skill = GaussianSkill::new(12.0, 1.0, 50);

    let top_attack_reason = derive_recommend_reason(0.0, 5.0, 0.0, None, None, 12.0, &skill);
    assert_eq!(
        top_attack_reason.as_ref().map(|r| r.kind),
        Some(RecommendReasonKind::Top50Attack)
    );

    let top_defend_reason = derive_recommend_reason(0.0, 4.0, 0.0, Some(45), None, 12.0, &skill);
    assert_eq!(
        top_defend_reason.as_ref().map(|r| r.kind),
        Some(RecommendReasonKind::Top50Defend)
    );

    let climbing_reason = derive_recommend_reason(
        0.0,
        0.0,
        3.5,
        None,
        Some(SessionTrend::Climbing),
        12.5,
        &skill,
    );
    assert_eq!(
        climbing_reason.as_ref().map(|r| r.kind),
        Some(RecommendReasonKind::Climbing)
    );

    // Recovery on low floor (10.0) -> Recovery reason
    let recovery_reason = derive_recommend_reason(
        0.0,
        0.0,
        3.5,
        None,
        Some(SessionTrend::Recovery),
        10.0,
        &skill,
    );
    assert_eq!(
        recovery_reason.as_ref().map(|r| r.kind),
        Some(RecommendReasonKind::Recovery)
    );

    let retry_reason = derive_recommend_reason(5.0, 0.0, 0.0, None, None, 12.0, &skill);
    assert_eq!(
        retry_reason.as_ref().map(|r| r.kind),
        Some(RecommendReasonKind::Retry)
    );

    let low_score_reason = derive_recommend_reason(1.0, 1.2, 0.5, None, None, 12.0, &skill);
    assert_eq!(low_score_reason, None);
}

#[test]
fn test_recovery_reason_gating_blocks_high_floor_rest_badge() {
    // 플레이어 스킬: mu = 12.0, sigma = 1.0 (Recovery zone: Floor <= 11.2)
    let skill = GaussianSkill::new(12.0, 1.0, 50);

    // [버그 제보 시나리오]: 세션 트렌드가 Recovery일 때, 고난도 곡(Floor 14.0)을 조회하는 상황
    // 14.0층은 고난도이므로 flow_score가 아무리 높아도 REST 뱃지가 발동되면 안 됨!
    let high_floor_reason_no_retry = derive_recommend_reason(
        0.0,                          // retry_score
        0.0,                          // top50_score
        4.0,                          // flow_score (높음)
        None,                         // rank
        Some(SessionTrend::Recovery), // trend = Recovery
        14.0,                         // cand_floor (고난도!)
        &skill,
    );
    assert_eq!(
        high_floor_reason_no_retry, None,
        "High floor (14.0) MUST NOT receive REST badge even when session trend is Recovery!"
    );

    // 만약 고난도 곡에 과거 미흡 기록이 있어 retry_score가 높다면, REST 대신 TRY로 안전하게 전환되어야 함
    let high_floor_reason_with_retry = derive_recommend_reason(
        3.5,                          // retry_score (충분함)
        0.0,                          // top50_score
        4.0,                          // flow_score
        None,                         // rank
        Some(SessionTrend::Recovery), // trend = Recovery
        14.0,                         // cand_floor
        &skill,
    );
    assert_eq!(
        high_floor_reason_with_retry.map(|r| r.kind),
        Some(RecommendReasonKind::Retry),
        "High floor during Recovery should gracefully fallback to Retry reason if retry_score is eligible"
    );
}

#[test]
fn test_score_scale_ranges_and_dominance() {
    let now = 1_000_000i64;

    let strong_retry = retry_priority(90.0, Some(now - 30 * 86400), now);
    assert!((strong_retry - 9.5).abs() < 1e-6);

    let mid_retry = retry_priority(95.0, Some(now - 30 * 86400), now);
    assert!((mid_retry - 4.5).abs() < 1e-6);

    let same_day_retry = retry_priority(90.0, Some(now - 3600), now);
    assert_eq!(same_day_retry, 0.0);

    let max_attack = top50_boundary_score(Some(175.0), None, 175.0, 50);
    assert!((max_attack - 6.0).abs() < 1e-6);

    let max_defend = top50_boundary_score(Some(175.0), Some(50), 175.0, 50);
    assert!((max_defend - 5.0).abs() < 1e-6);

    let climbing_state = SessionTrendState {
        trend: SessionTrend::Climbing,
        avg_rating: 162.0,
    };
    let max_flow = session_flow_score(13.0, 98.5, &climbing_state);
    assert!((max_flow - 4.0).abs() < 1e-6);

    assert!(
        strong_retry > max_attack,
        "Strong Retry (9.5) > Top-50 Attack Max (6.0)"
    );
    assert!(
        max_attack > mid_retry,
        "Top-50 Attack Max (6.0) > Mid Retry (4.5)"
    );
    assert!(
        mid_retry > max_flow,
        "Mid Retry (4.5) > Pure Flow Max (4.0)"
    );
    assert!(
        max_attack + max_flow > strong_retry,
        "Combined Attack+Flow (10.0) > Strong Retry (9.5)"
    );
}

#[test]
fn test_performance_rating_realistic_distribution() {
    let low_standard = calculate_performance_rating(3.0, 99.5);
    assert!(
        low_standard > 35.0 && low_standard < 45.0,
        "floor 3 rate 99.5% expected 35~45, got {}",
        low_standard
    );

    let mid_high = calculate_performance_rating(8.0, 99.8);
    assert!(
        mid_high > 100.0 && mid_high < 110.0,
        "floor 8 rate 99.8% expected 100~110, got {}",
        mid_high
    );

    let high_standard = calculate_performance_rating(13.0, 97.0);
    assert!(
        high_standard > 120.0 && high_standard < 140.0,
        "floor 13 rate 97% expected 120~140, got {}",
        high_standard
    );

    let max = calculate_performance_rating(15.0, 100.0);
    assert!((max - 200.0).abs() < 0.01);

    let retry_target = calculate_performance_rating(13.0, 90.0);
    assert!(
        retry_target > 60.0 && retry_target < 80.0,
        "floor 13 rate 90% expected 60~80, got {}",
        retry_target
    );

    assert_eq!(calculate_performance_rating(0.0, 99.0), 0.0);
    assert_eq!(calculate_performance_rating(13.0, 0.0), 0.0);
}

#[test]
fn test_session_trend_various_patterns() {
    let now = 1_000_000i64;

    let gradual_climb = vec![
        SessionPlayInfo {
            rating: 170.0,
            floor: 13.0,
            rate: 99.0,
            diff: Difficulty::SC,
            is_max_combo: false,
            updated_at: now - 300,
        },
        SessionPlayInfo {
            rating: 155.0,
            floor: 12.0,
            rate: 99.0,
            diff: Difficulty::SC,
            is_max_combo: false,
            updated_at: now - 600,
        },
        SessionPlayInfo {
            rating: 105.0,
            floor: 8.0,
            rate: 99.8,
            diff: Difficulty::SC,
            is_max_combo: true,
            updated_at: now - 900,
        },
    ];
    let state = SessionTrend::analyze_session(&gradual_climb, now);
    assert_eq!(
        state.as_ref().map(|s| s.trend),
        Some(SessionTrend::Climbing)
    );
    let avg = state.as_ref().unwrap().avg_rating;
    assert!(
        (avg - 162.5).abs() < 0.1,
        "avg_rating expected 162.5, got {}",
        avg
    );

    let declining = vec![
        SessionPlayInfo {
            rating: 102.0,
            floor: 14.0,
            rate: 88.0,
            diff: Difficulty::SC,
            is_max_combo: false,
            updated_at: now - 300,
        },
        SessionPlayInfo {
            rating: 160.0,
            floor: 13.0,
            rate: 98.0,
            diff: Difficulty::SC,
            is_max_combo: false,
            updated_at: now - 600,
        },
        SessionPlayInfo {
            rating: 155.0,
            floor: 12.0,
            rate: 99.0,
            diff: Difficulty::SC,
            is_max_combo: false,
            updated_at: now - 900,
        },
    ];
    let state = SessionTrend::analyze_session(&declining, now);
    assert_eq!(
        state.as_ref().map(|s| s.trend),
        Some(SessionTrend::Recovery)
    );

    let steady = vec![
        SessionPlayInfo {
            rating: 162.0,
            floor: 13.0,
            rate: 98.5,
            diff: Difficulty::SC,
            is_max_combo: false,
            updated_at: now - 300,
        },
        SessionPlayInfo {
            rating: 160.0,
            floor: 13.0,
            rate: 98.0,
            diff: Difficulty::SC,
            is_max_combo: false,
            updated_at: now - 600,
        },
        SessionPlayInfo {
            rating: 159.0,
            floor: 13.0,
            rate: 97.8,
            diff: Difficulty::SC,
            is_max_combo: false,
            updated_at: now - 900,
        },
    ];
    let state = SessionTrend::analyze_session(&steady, now);
    assert_eq!(state.as_ref().map(|s| s.trend), Some(SessionTrend::Steady));

    // 12층을 99.9%로 두 번 친 뒤 같은 층을 못 치면, 얼마나 못 쳤든 저조다.
    let play = |floor, rate, ago| SessionPlayInfo {
        rating: calculate_performance_rating(floor, rate),
        floor,
        rate,
        diff: Difficulty::SC,
        is_max_combo: false,
        updated_at: now - ago,
    };
    let trend_after = |floor, rate| {
        let plays = [
            play(floor, rate, 60),
            play(12.0, 99.9, 600),
            play(12.0, 99.9, 900),
        ];
        SessionTrend::analyze_session(&plays, now).map(|s| s.trend)
    };
    for rate in [98.0, 97.3, 97.0, 96.5, 90.0] {
        assert_eq!(
            trend_after(12.0, rate),
            Some(SessionTrend::Recovery),
            "{rate}"
        );
    }
    assert_eq!(trend_after(12.0, 99.5), Some(SessionTrend::Steady));
    // 낮은 층의 손풀기는 정확도로 본다.
    assert_eq!(trend_after(9.0, 98.0), Some(SessionTrend::Steady));
    assert_eq!(trend_after(9.0, 96.0), Some(SessionTrend::Recovery));

    let mc_climb = vec![
        SessionPlayInfo {
            rating: 162.0,
            floor: 13.0,
            rate: 98.5,
            diff: Difficulty::SC,
            is_max_combo: true,
            updated_at: now - 300,
        },
        SessionPlayInfo {
            rating: 160.0,
            floor: 13.0,
            rate: 98.0,
            diff: Difficulty::SC,
            is_max_combo: false,
            updated_at: now - 600,
        },
    ];
    let state = SessionTrend::analyze_session(&mc_climb, now);
    assert_eq!(
        state.as_ref().map(|s| s.trend),
        Some(SessionTrend::Climbing)
    );
}

#[test]
fn test_candidate_ranking_integration_multi_signal_hierarchy() {
    let now = now_unix();

    let mut vdb = VArchiveDB::new();
    let make_song = |id: i32, name: &str, floor_str: Option<&str>, dlc: &str| {
        let patterns = if let Some(f) = floor_str {
            serde_json::json!({
                "4B": {
                    "SC": {
                        "level": 13,
                        "floorName": f
                    }
                }
            })
        } else {
            serde_json::json!({
                "4B": {
                    "SC": {
                        "level": 13
                    }
                }
            })
        };
        serde_json::json!({
            "name": name,
            "title": id.to_string(),
            "composer": "Artist",
            "dlcCode": dlc,
            "patterns": patterns
        })
    };

    vdb.songs = vec![
        serde_json::from_value(make_song(0, "Current Song", Some("13.0"), "RV")).unwrap(),
        serde_json::from_value(make_song(1, "Combo (Top50+Flow)", Some("13.0"), "RV")).unwrap(),
        serde_json::from_value(make_song(2, "Strong Retry", Some("13.0"), "RV")).unwrap(),
        serde_json::from_value(make_song(3, "Mid Retry", Some("13.0"), "RV")).unwrap(),
        serde_json::from_value(make_song(4, "Pure Flow", Some("13.0"), "RV")).unwrap(),
        serde_json::from_value(make_song(5, "Weak Signal", Some("13.0"), "RV")).unwrap(),
        serde_json::from_value(make_song(6, "Unplayed Regular", Some("13.0"), "RV")).unwrap(),
        serde_json::from_value(make_song(7, "Unplayed New Target", Some("13.0"), "P1")).unwrap(),
        serde_json::from_value(make_song(
            8,
            "Unowned DLC Song",
            Some("13.0"),
            "UNOWNED_COLLAB",
        ))
        .unwrap(),
        serde_json::from_value(make_song(999, "Session Core", Some("14.0"), "RV")).unwrap(),
        serde_json::from_value(make_song(998, "Session Core", Some("14.0"), "RV")).unwrap(),
        serde_json::from_value(make_song(997, "Session Warmup", Some("10.0"), "RV")).unwrap(),
    ];
    vdb.songs
        .extend((101..=149).map(|id| {
            serde_json::from_value(make_song(id, "Top 50", Some("12.0"), "RV")).unwrap()
        }));

    let temp_dir = tempfile::tempdir().unwrap();
    let db_path = temp_dir.path().join("rec_ranking_integration.db");
    let steam_id = "76561198000000001";
    let mut db = crate::store::record_db::RecordDB::new(&db_path, Some(steam_id));
    assert!(db.initialize());

    let conn = db.open_conn().unwrap();

    for i in 101..=149 {
        let rating = 160.0 + ((i - 101) as f64 * 0.2);
        let json = serde_json::json!({
            "score": 99.0,
            "maxCombo": true,
            "updatedAt": "2026-08-01T00:00:00.000Z",
            "rating": rating,
        });
        conn.execute(
            "INSERT INTO varchive_records (steam_id, song_id, button_mode, difficulty, raw_data)
             VALUES (?1, ?2, ?3, ?4, ?5)",
            rusqlite::params![steam_id, i.to_string(), "4B", "SC", json.to_string()],
        )
        .unwrap();
    }

    let json_song4 = serde_json::json!({
        "score": 99.5,
        "maxCombo": true,
        "updatedAt": "2026-08-01T00:00:00.000Z",
        "rating": 172.0,
    });
    conn.execute(
        "INSERT INTO varchive_records (steam_id, song_id, button_mode, difficulty, raw_data)
         VALUES (?1, ?2, ?3, ?4, ?5)",
        rusqlite::params![steam_id, "4", "4B", "SC", json_song4.to_string()],
    )
    .unwrap();

    let json_song1 = serde_json::json!({
        "score": 98.5,
        "maxCombo": false,
        "updatedAt": "2026-08-01T00:00:00.000Z",
        "rating": 159.8,
    });
    conn.execute(
        "INSERT INTO varchive_records (steam_id, song_id, button_mode, difficulty, raw_data)
         VALUES (?1, ?2, ?3, ?4, ?5)",
        rusqlite::params![steam_id, "1", "4B", "SC", json_song1.to_string()],
    )
    .unwrap();

    let session_events = [
        (999, "SC", 99.5, now - 300),
        (998, "SC", 98.5, now - 600),
        (997, "SC", 99.8, now - 900),
    ];
    for (sid, diff, rate, ts) in session_events {
        conn.execute(
            "INSERT INTO play_events (steam_id, song_id, button_mode, difficulty, rate, is_max_combo, played_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
            rusqlite::params![steam_id, sid.to_string(), "4B", diff, rate, 0, ts],
        ).unwrap();
    }

    let long_ago = now - 15 * 86400;
    let older = now - 5 * 3600;
    let records = [
        (1, 98.5, long_ago),
        (2, 91.0, long_ago),
        (3, 95.0, long_ago),
        (4, 99.5, long_ago),
        (5, 100.0, older),
    ];
    for (sid, rate, ts) in records {
        conn.execute(
            "INSERT INTO records (steam_id, song_id, button_mode, difficulty, rate, is_max_combo, updated_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
            rusqlite::params![steam_id, sid.to_string(), "4B", "SC", rate, 0, ts],
        ).unwrap();
    }
    drop(conn);

    let rdb = Arc::new(RecordManager::new(Arc::new(db)));
    rdb.refresh();
    let recommender = Recommender::new(Arc::new(vdb), rdb);

    let ctx = RecommendContext {
        song_id: 0,
        button_mode: Mode::B4,
        difficulty: Difficulty::SC,
        max_results: 10,
        v_id: None,
        strategy: RecommendStrategy::Smart,
        target_rate: 99.0,
    };

    let entries = recommender.recommend(&ctx).entries;

    assert_eq!(
        entries.len(),
        7,
        "Total 7 candidates (Song 0 and unowned Song 8 excluded)"
    );

    let mut order: Vec<_> = entries
        .iter()
        .map(|e| (e.song_id, e.reason.as_ref().map(|r| r.kind)))
        .collect();
    order[2..4].sort_by_key(|(song_id, _)| *song_id); // 새 곡끼리의 순서는 날마다 다르다
    assert_eq!(
        order,
        [
            (2, Some(RecommendReasonKind::Retry)),
            (1, Some(RecommendReasonKind::Top50Attack)),
            (6, Some(RecommendReasonKind::Unplayed)),
            (7, Some(RecommendReasonKind::Unplayed)),
            (3, Some(RecommendReasonKind::Retry)),
            (4, Some(RecommendReasonKind::Climbing)),
            (5, None),
        ]
    );
}

#[test]
fn test_gaussian_skill_zones() {
    let skill = GaussianSkill::new(12.0, 1.0, 50);

    // mu = 12.0, sigma = 1.0
    // Recovery: Floor <= 12.0 - 0.8*1.0 = 11.2
    assert!(skill.is_recovery_zone(11.2));
    assert!(skill.is_recovery_zone(10.0));
    assert!(!skill.is_recovery_zone(11.3));
    assert!(!skill.is_recovery_zone(14.0)); // 고난도는 절대 recovery 아님!
}

#[test]
fn test_skill_profile_estimation_and_cross_track_fallback() {
    let mut rank_map = HashMap::new();
    // 4B SC 5곡 (Floor: 12.0, 12.2, 12.4, 12.6, 12.8) -> Mean = 12.4
    for i in 1..=5 {
        rank_map.insert((i, Mode::B4, Difficulty::SC), i as usize);
    }
    let rate_map = rank_map.keys().map(|key| (*key, 99.0)).collect();

    let top50 = crate::store::record_db::VArchiveTop50Summary {
        total_recorded_count: 5,
        cutoff_rating: 175.0,
        rank_map,
        rating_map: HashMap::new(),
        rate_map,
    };

    let find_floor = |sid: i32, _m: Mode, _d: Difficulty| -> f64 {
        match sid {
            1 => 12.0,
            2 => 12.2,
            3 => 12.4,
            4 => 12.6,
            5 => 12.8,
            _ => 0.0,
        }
    };

    let profile = derive_skill_profile(&top50, &find_floor, Mode::B4, 99.0);

    // SC Profile
    assert_eq!(profile.sc.sample_count, 5);
    assert!((profile.sc.mu - 12.4).abs() < 0.001);
    assert!(profile.sc.sigma >= 0.8 && profile.sc.sigma <= 2.5);

    // NM/HD/MX 기록이 없으면 SC와 같은 실력으로 본다.
    assert_eq!(profile.pad, profile.sc);
}

#[test]
fn test_8b_end_of_moonlight_scenario_gating_and_footer() {
    let steam_id = "test_user_8b";
    let now = 1787325000i64;

    let mut vdb = VArchiveDB::new();
    let make_8b_song = |id: i32, name: &str, floor_str: &str, level: i32| {
        serde_json::json!({
            "name": name,
            "title": id.to_string(),
            "composer": "Artist",
            "dlcCode": "RV",
            "patterns": {
                "8B": {
                    "SC": {
                        "level": level,
                        "floorName": floor_str
                    }
                }
            }
        })
    };

    vdb.songs = vec![
        serde_json::from_value(make_8b_song(115, "End of the Moonlight", "9.3", 9)).unwrap(),
        serde_json::from_value(make_8b_song(118, "Extreme Z4", "11.2", 11)).unwrap(),
        serde_json::from_value(make_8b_song(119, "FEAR", "11.1", 11)).unwrap(),
        serde_json::from_value(make_8b_song(156, "Ya! Party!", "12.2", 12)).unwrap(),
        serde_json::from_value(make_8b_song(136, "NB RANGER", "12.2", 12)).unwrap(),
        serde_json::from_value(make_8b_song(10, "Easy Warmup", "5.0", 5)).unwrap(),
    ];

    let temp_dir = tempfile::tempdir().unwrap();
    let db_path = temp_dir.path().join("rec_8b_scenario.db");
    let mut db = crate::store::record_db::RecordDB::new(&db_path, Some(steam_id));
    assert!(db.initialize());

    let conn = db.open_conn().unwrap();

    // Top 50에 118(11.2), 119(11.1), 156(12.2), 136(12.1) 등이 등록됨 -> 실력 mu ~ 11.6
    let top_records = [(118, 142.0), (119, 141.0), (156, 155.0), (136, 153.0)];
    for (sid, rating) in top_records {
        let json = serde_json::json!({
            "score": 99.0,
            "maxCombo": true,
            "updatedAt": "2026-08-01T00:00:00.000Z",
            "rating": rating,
        });
        conn.execute(
            "INSERT INTO varchive_records (steam_id, song_id, button_mode, difficulty, raw_data)
             VALUES (?1, ?2, ?3, ?4, ?5)",
            rusqlite::params![steam_id, sid.to_string(), "8B", "SC", json.to_string()],
        )
        .unwrap();
    }

    // 최근 플레이 세션:
    // 1. FEAR (11.1층) 99.73% MC (Rating ~147.0)
    // 2. End of Moonlight (9.3층) 99.57% No MC (Rating ~121.3) -> 상대 성과 급락으로 Recovery 트렌드 유발!
    let session_events = [
        (119, "8B", "SC", 99.73, 1, now - 300),
        (115, "8B", "SC", 99.57, 0, now - 100),
    ];
    for (sid, mode, diff, rate, mc, ts) in session_events {
        conn.execute(
            "INSERT INTO play_events (steam_id, song_id, button_mode, difficulty, rate, is_max_combo, played_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
            rusqlite::params![steam_id, sid.to_string(), mode, diff, rate, mc, ts],
        ).unwrap();
    }

    // 과거 고난도 곡 기록들 (Ya! Party 99.01%)
    conn.execute(
        "INSERT INTO records (steam_id, song_id, button_mode, difficulty, rate, is_max_combo, updated_at)
         VALUES (?1, '156', '8B', 'SC', 99.01, 0, ?2)",
        rusqlite::params![steam_id, now - 50],
    ).unwrap();

    drop(conn);

    let rdb = Arc::new(RecordManager::new(Arc::new(db)));
    rdb.refresh();
    let recommender = Recommender::new(Arc::new(vdb), rdb);

    // [검증 1]: 사용자가 고난도 곡 (Ya! Party! 8B SC 12.2) 위에 커서를 두고 추천을 조회할 때
    let ctx_high = RecommendContext {
        song_id: 156,
        button_mode: Mode::B8,
        difficulty: Difficulty::SC,
        max_results: 10,
        v_id: None,
        strategy: RecommendStrategy::Smart,
        target_rate: 99.0,
    };
    let high = recommender.recommend(&ctx_high).entries;
    for entry in &high {
        if let Some(reason) = &entry.reason {
            assert_ne!(
                reason.kind,
                RecommendReasonKind::Recovery,
                "Song {} (Floor {:?}) MUST NOT have Recovery(REST) badge on high level screen!",
                entry.song_id,
                entry.floor_name
            );
        }
    }

    // [검증 2]: Footer 추천 레벨은 커서 위치에 무관하게 SC 11 또는 SC 12로 일관되게 표시
    let footer_high = recommender.recommend(&ctx_high);
    assert_eq!(
        footer_high.recommended_level,
        Some("SC 11".to_string()).or(Some("SC 12".to_string()))
    );

    // [검증 3]: 저난도 손풀기 곡 (Floor 5.0)을 볼 때도 Footer 추천 레벨은 동일하게 유지
    let ctx_low = RecommendContext {
        song_id: 10,
        button_mode: Mode::B8,
        difficulty: Difficulty::SC,
        max_results: 10,
        v_id: None,
        strategy: RecommendStrategy::Smart,
        target_rate: 99.0,
    };
    let footer_low = recommender.recommend(&ctx_low);
    assert_eq!(
        footer_low.recommended_level, footer_high.recommended_level,
        "Footer level MUST NOT change between low and high cursor selections!"
    );
}

#[test]
fn test_pad_patterns_maintain_consistent_footer_level_across_nm_hd_mx() {
    let steam_id = "test_user_pad";
    let _now = 1787325000i64;

    let mut vdb = VArchiveDB::new();
    // Song 1: NM 4 (공식만), HD 8 (공식만), MX 12 (공식만), SC 12 (12.2)
    // Song 2: NM 5 (공식만), HD 9 (비공식 3.2), MX 13 (비공식 5.1), SC 11 (11.1)
    let make_full_song = |id: i32, name: &str| {
        serde_json::json!({
            "name": name,
            "title": id.to_string(),
            "composer": "Artist",
            "dlcCode": "RV",
            "patterns": {
                "4B": {
                    "NM": { "level": 4 },
                    "HD": { "level": if id == 1 { 8 } else { 9 }, "floorName": if id == 2 { Some("3.2") } else { None } },
                    "MX": { "level": if id == 1 { 12 } else { 13 }, "floorName": if id == 2 { Some("5.1") } else { None } },
                    "SC": { "level": if id == 1 { 12 } else { 11 }, "floorName": if id == 1 { "12.2" } else { "11.1" } }
                }
            }
        })
    };

    vdb.songs = vec![
        serde_json::from_value(make_full_song(1, "Song 1")).unwrap(),
        serde_json::from_value(make_full_song(2, "Song 2")).unwrap(),
    ];

    let temp_dir = tempfile::tempdir().unwrap();
    let db_path = temp_dir.path().join("rec_pad_consistency.db");
    let mut db = crate::store::record_db::RecordDB::new(&db_path, Some(steam_id));
    assert!(db.initialize());

    let conn = db.open_conn().unwrap();
    // Top 50에 SC 12.2 기록 (Rating 154.5) -> SC 실력 mu ~ 12.2, Pad 실력도 같다
    let json = serde_json::json!({
        "score": 99.5,
        "maxCombo": true,
        "updatedAt": "2026-08-01T00:00:00.000Z",
        "rating": 154.5,
    });
    conn.execute(
        "INSERT INTO varchive_records (steam_id, song_id, button_mode, difficulty, raw_data)
         VALUES (?1, '1', '4B', 'SC', ?2)",
        rusqlite::params![steam_id, json.to_string()],
    )
    .unwrap();
    drop(conn);

    let rdb = Arc::new(RecordManager::new(Arc::new(db)));
    rdb.refresh();
    let recommender = Recommender::new(Arc::new(vdb), rdb);

    // 1. SC 커서 조회 -> "SC 12"
    let ctx_sc1 = RecommendContext {
        song_id: 1,
        button_mode: Mode::B4,
        difficulty: Difficulty::SC,
        max_results: 6,
        v_id: None,
        strategy: RecommendStrategy::Smart,
        target_rate: 99.0,
    };
    let footer_sc1 = recommender.recommend(&ctx_sc1);
    assert_eq!(footer_sc1.recommended_level, Some("SC 12".to_string()));

    // 2. 패드 패턴 NM 조회 (Song 1 NM - 공식 레벨 4) -> Pad 추천 "15"
    let ctx_nm = RecommendContext {
        song_id: 1,
        button_mode: Mode::B4,
        difficulty: Difficulty::NM,
        max_results: 6,
        v_id: None,
        strategy: RecommendStrategy::Smart,
        target_rate: 99.0,
    };
    let footer_nm = recommender.recommend(&ctx_nm);

    // 3. 패드 패턴 HD 조회 (Song 2 HD - 비공식 floor 3.2 존재) -> Pad 추천 동일하게 "15" 유지!
    let ctx_hd = RecommendContext {
        song_id: 2,
        button_mode: Mode::B4,
        difficulty: Difficulty::HD,
        max_results: 6,
        v_id: None,
        strategy: RecommendStrategy::Smart,
        target_rate: 99.0,
    };
    let footer_hd = recommender.recommend(&ctx_hd);

    // 4. 패드 패턴 MX 조회 (Song 2 MX - 비공식 floor 5.1 존재) -> Pad 추천 동일하게 "15" 유지!
    let ctx_mx = RecommendContext {
        song_id: 2,
        button_mode: Mode::B4,
        difficulty: Difficulty::MX,
        max_results: 6,
        v_id: None,
        strategy: RecommendStrategy::Smart,
        target_rate: 99.0,
    };
    let footer_mx = recommender.recommend(&ctx_mx);

    // [핵심 검증]: NM, HD, MX 어느 패턴을 가리키든 Pad 추천 레벨은 100% 동일하게 일관성 유지!
    assert_eq!(
        footer_nm.recommended_level,
        Some("15 (SC 12)".to_string()),
        "NM cursor recommendation"
    );
    assert_eq!(
        footer_hd.recommended_level, footer_nm.recommended_level,
        "HD cursor MUST match NM recommendation"
    );
    assert_eq!(
        footer_mx.recommended_level, footer_nm.recommended_level,
        "MX cursor MUST match NM recommendation"
    );
}

#[test]
fn test_local_top50_fallback_when_varchive_unconnected() {
    let steam_id = "test_user_offline";
    let now = 1787325000i64;

    let mut vdb = VArchiveDB::new();
    let make_song = |id: i32, name: &str, floor_str: &str, level: i32| {
        serde_json::json!({
            "name": name,
            "title": id.to_string(),
            "composer": "Artist",
            "dlcCode": "RV",
            "patterns": {
                "4B": {
                    "SC": {
                        "level": level,
                        "floorName": floor_str
                    }
                }
            }
        })
    };

    vdb.songs = vec![
        serde_json::from_value(make_song(1, "Song 1 (SC 12.2)", "12.2", 12)).unwrap(),
        serde_json::from_value(make_song(2, "Song 2 (SC 12.0)", "12.0", 12)).unwrap(),
        serde_json::from_value(make_song(3, "Song 3 (SC 11.5)", "11.5", 11)).unwrap(),
    ];

    let temp_dir = tempfile::tempdir().unwrap();
    let db_path = temp_dir.path().join("rec_local_top50_fallback.db");
    let mut db = crate::store::record_db::RecordDB::new(&db_path, Some(steam_id));
    assert!(db.initialize());

    let conn = db.open_conn().unwrap();
    // V-Archive 기록은 0건인 상태에서 로컬 `records` 테이블에만 플레이 기록 저장
    let records = [
        (1, "4B", "SC", 99.60, now - 5000), // Rating ~ 176.4
        (2, "4B", "SC", 99.40, now - 4000), // Rating ~ 172.0
        (3, "4B", "SC", 99.10, now - 3000), // Rating ~ 164.5
    ];
    for (sid, mode, diff, rate, ts) in records {
        conn.execute(
            "INSERT INTO records (steam_id, song_id, button_mode, difficulty, rate, is_max_combo, updated_at)
             VALUES (?1, ?2, ?3, ?4, ?5, 1, ?6)",
            rusqlite::params![steam_id, sid.to_string(), mode, diff, rate, ts],
        ).unwrap();
    }
    drop(conn);

    let rdb = Arc::new(RecordManager::new(Arc::new(db)));
    rdb.refresh();

    // 1. RecordManager의 get_top50_summary 검증
    let find_floor = |sid: i32, _m: Mode, _d: Difficulty| match sid {
        1 => 12.2,
        2 => 12.0,
        3 => 11.5,
        _ => 0.0,
    };
    let summary = rdb.get_top50_summary(Mode::B4, find_floor);
    assert_eq!(summary.total_recorded_count, 3);
    assert_eq!(
        summary.rank_map.get(&(1, Mode::B4, Difficulty::SC)),
        Some(&1)
    );
    assert_eq!(
        summary.rank_map.get(&(2, Mode::B4, Difficulty::SC)),
        Some(&2)
    );
    assert_eq!(
        summary.rank_map.get(&(3, Mode::B4, Difficulty::SC)),
        Some(&3)
    );
    assert!(summary.cutoff_rating > 110.0);

    // 2. LocalFloorRecommender: V-Archive 연동 및 당일 세션 플레이(play_events)가 0건이어도 즉시 추천 레벨 산출!
    let recommender = Recommender::new(Arc::new(vdb), rdb);
    let ctx = RecommendContext {
        song_id: 1,
        button_mode: Mode::B4,
        difficulty: Difficulty::SC,
        max_results: 6,
        v_id: None,
        strategy: RecommendStrategy::Smart,
        target_rate: 99.0,
    };
    let footer = recommender.recommend(&ctx);
    assert_eq!(
        footer.recommended_level,
        Some("SC 12".to_string()),
        "Offline/Unlinked user MUST immediately get recommended level from local records Top-50!"
    );
}

#[test]
fn a_few_varchive_records_do_not_hide_the_local_ones() {
    let steam_id = "test_user_precedence";
    let now = 1787325000i64;

    let mut vdb = VArchiveDB::new();
    let make_song = |id: i32, name: &str, floor_str: &str, level: i32| {
        serde_json::json!({
            "name": name,
            "title": id.to_string(),
            "composer": "Artist",
            "dlcCode": "RV",
            "patterns": {
                "4B": {
                    "SC": {
                        "level": level,
                        "floorName": floor_str
                    }
                }
            }
        })
    };

    vdb.songs = vec![
        serde_json::from_value(make_song(1, "Song 1", "12.2", 12)).unwrap(),
        serde_json::from_value(make_song(2, "Song 2", "15.0", 15)).unwrap(),
    ];

    let temp_dir = tempfile::tempdir().unwrap();
    let db_path = temp_dir.path().join("rec_top50_precedence.db");
    let mut db = crate::store::record_db::RecordDB::new(&db_path, Some(steam_id));
    assert!(db.initialize());

    let conn = db.open_conn().unwrap();
    // 로컬 records에는 Song 1 (Rating 176.4) 저장
    conn.execute(
        "INSERT INTO records (steam_id, song_id, button_mode, difficulty, rate, is_max_combo, updated_at)
         VALUES (?1, '1', '4B', 'SC', 99.60, 1, ?2)",
        rusqlite::params![steam_id, now - 5000],
    ).unwrap();

    // V-Archive records에는 Song 2 (Rating 195.0) 저장
    let varchive_json = serde_json::json!({
        "score": 99.8,
        "maxCombo": true,
        "updatedAt": "2026-08-01T00:00:00.000Z",
        "rating": 195.0,
    });
    conn.execute(
        "INSERT INTO varchive_records (steam_id, song_id, button_mode, difficulty, raw_data)
         VALUES (?1, '2', '4B', 'SC', ?2)",
        rusqlite::params![steam_id, varchive_json.to_string()],
    )
    .unwrap();
    drop(conn);

    let rdb = Arc::new(RecordManager::new(Arc::new(db)));
    rdb.refresh();

    let find_floor = |sid: i32, _m: Mode, _d: Difficulty| match sid {
        1 => 12.2,
        2 => 15.0,
        _ => 0.0,
    };
    let summary = rdb.get_top50_summary(Mode::B4, find_floor);

    assert_eq!(summary.total_recorded_count, 2);
    let rank = |song_id| summary.rank_map[&(song_id, Mode::B4, Difficulty::SC)];
    assert_eq!((rank(2), rank(1)), (1, 2));
    // V-Archive의 레이팅(195)이 아니라 같은 식으로 계산한 값끼리 견준다.
    let rating = summary.rating_map[&(2, Mode::B4, Difficulty::SC)];
    assert!((rating - calculate_performance_rating(15.0, 99.8)).abs() < 0.01);
}

/// V-Archive를 쓰지 않아도 순위 바로 밖의 곡에 TOP이 붙는다.
#[test]
fn local_records_alone_can_show_the_top50_badge() {
    let ids: Vec<i32> = (0..=52).collect();
    let songs: Vec<(i32, &str)> = ids.iter().map(|id| (*id, "Song")).collect();
    let dir = tempfile::tempdir().unwrap();
    let mut db = crate::store::record_db::RecordDB::new(dir.path().join("record.db"), Some("1"));
    assert!(db.initialize());
    for id in &ids[1..] {
        let rate = if *id <= 50 { 99.6 } else { 99.55 };
        db.upsert(*id, Mode::B4, Difficulty::SC, rate, false, false);
    }
    let records = Arc::new(RecordManager::new(Arc::new(db)));
    let entries = Recommender::new(same_floor_songs(&songs), records)
        .recommend(&ctx(0))
        .entries;
    let kind = |id| {
        let entry = entries.iter().find(|e| e.song_id == id)?;
        entry.reason.as_ref().map(|r| r.kind)
    };
    assert_eq!(kind(51), Some(RecommendReasonKind::Top50Attack));
    assert_eq!(kind(52), Some(RecommendReasonKind::Top50Attack));
    assert_eq!(kind(50), Some(RecommendReasonKind::Top50Defend));
}

#[test]
fn test_skill_profile_estimation_uses_effective_floor_from_performance_rating() {
    let mut rank_map = HashMap::new();
    let mut rate_map = HashMap::new();

    // 1. SC 12 (12.0층) 100.0% 달성 -> Rating = 160.0 -> Effective Floor = 12.63
    rank_map.insert((1, Mode::B4, Difficulty::SC), 1);
    rate_map.insert((1, Mode::B4, Difficulty::SC), 100.0);

    // 2. SC 15 (15.0층) 95.0% 달성 -> Rating = 130.0 -> Effective Floor = 10.26 (판정 붕괴곡 하향 환산)
    rank_map.insert((2, Mode::B4, Difficulty::SC), 2);
    rate_map.insert((2, Mode::B4, Difficulty::SC), 95.0);

    // 3. SC 11 (11.0층) 99.5% 달성 -> Rating = 143.0 -> Effective Floor = 11.29 (주력 성과 인정)
    rank_map.insert((3, Mode::B4, Difficulty::SC), 3);
    rate_map.insert((3, Mode::B4, Difficulty::SC), 99.5);

    let top50 = crate::store::record_db::VArchiveTop50Summary {
        total_recorded_count: 3,
        cutoff_rating: 130.0,
        rank_map,
        rating_map: HashMap::new(),
        rate_map,
    };

    let find_floor = |sid: i32, _m: Mode, _d: Difficulty| match sid {
        1 => 12.0,
        2 => 15.0,
        3 => 11.0,
        _ => 0.0,
    };

    let profile = derive_skill_profile(&top50, &find_floor, Mode::B4, 99.0);

    // 1. 단순 Floor 산술 평균: (12.0 + 15.0 + 11.0) / 3 = 12.67
    // 2. Rating 기반 Effective Floor 평균: (12.63 + 10.26 + 11.29) / 3 = 11.39
    // SC 15를 95%로 간신히 친 것은 실력으로 과대 반영되지 않고, 실질 평균 11.39 부근으로 정확히 수렴함을 검증!
    assert_eq!(profile.sc.sample_count, 3);
    assert!((profile.sc.mu - 11.39).abs() < 0.05);

    // 하단 푸터 권장 레벨 도출 시에도 "SC 11"로 안정적으로 도출됨 (액면 13으로 뻥튀기 방지)
    let footer_level = derive_recommended_level(None, &[], Difficulty::SC, &profile, 99.0);
    assert_eq!(footer_level, Some("SC 11".to_string()));
}

/// NM/HD/MX만 99%로 친 사람의 권장 레벨은 친 레벨이다. 층이 있든 없든 같다.
#[test]
fn recommended_pad_level_is_the_level_that_was_played() {
    let songs = [
        (1, 15, Some("9.2")),
        (2, 13, Some("4.2")),
        (3, 13, None),
        (4, 10, None),
        (5, 6, None),
    ];
    for (id, level, floor_name) in songs {
        let song = serde_json::json!({
            "name": "Song", "title": id.to_string(), "composer": "Artist", "dlcCode": "RV",
            "patterns": { "4B": { "MX": { "level": level, "floorName": floor_name } } }
        });
        let mut vdb = VArchiveDB::new();
        vdb.songs = vec![serde_json::from_value(song).unwrap()];
        let dir = tempfile::tempdir().unwrap();
        let mut db =
            crate::store::record_db::RecordDB::new(dir.path().join("record.db"), Some("1"));
        assert!(db.initialize());
        db.upsert(id, Mode::B4, Difficulty::MX, 99.0, false, false);
        let recommender =
            Recommender::new(Arc::new(vdb), Arc::new(RecordManager::new(Arc::new(db))));
        let mut ctx = ctx(id);
        ctx.difficulty = Difficulty::MX;
        let shown = recommender.recommend(&ctx).recommended_level.unwrap();
        assert_eq!(
            shown.split(' ').next(),
            Some(level.to_string().as_str()),
            "{shown}"
        );
    }
}

#[test]
fn test_varchive_unofficial_floor_offsets_and_pad_integration() {
    // 1. 비공식 난이도 .1 (-0.3), .2 (0.0), .3 (+0.3) 오프셋 파싱 검증
    let str_13_2: std::sync::Arc<str> = "13.2".into();
    let str_13_1: std::sync::Arc<str> = "13.1".into();
    let str_13_3: std::sync::Arc<str> = "13.3".into();

    assert!(
        (LocalFloorRecommender::parse_floor_value(Some(&str_13_2)).unwrap() - 13.0).abs() < 1e-6
    );
    assert!(
        (LocalFloorRecommender::parse_floor_value(Some(&str_13_1)).unwrap() - 12.7).abs() < 1e-6
    );
    assert!(
        (LocalFloorRecommender::parse_floor_value(Some(&str_13_3)).unwrap() - 13.3).abs() < 1e-6
    );

    // 2. 공식 레벨을 층으로 바꿨다가 되돌리면 그대로다.
    for level in 1..=15 {
        assert_eq!(floor_to_pad_level(pad_level_to_floor(level)), level);
    }
    let empty_profile = SkillProfile {
        sc: GaussianSkill::DEFAULT_SC,
        pad: GaussianSkill::DEFAULT_PAD,
    };
    // 4. 비공식 16층 보스곡 (16.1, 16.2) 처리 및 인게임 표기(SC 15) 클램프 검증
    let str_16_1: std::sync::Arc<str> = "16.1".into();
    let str_16_2: std::sync::Arc<str> = "16.2".into();
    assert!(
        (LocalFloorRecommender::parse_floor_value(Some(&str_16_1)).unwrap() - 15.7).abs() < 1e-6
    );
    assert!(
        (LocalFloorRecommender::parse_floor_value(Some(&str_16_2)).unwrap() - 16.0).abs() < 1e-6
    );

    // DIE IN 만점(Rating = 206.0) 달성 시 Effective Floor 16.26층으로 온전히 인정됨 (99.0% 기준)
    let die_in_eff_floor =
        crate::service::recommend::scoring::rating_to_effective_floor(206.0, 99.0);
    assert!((die_in_eff_floor - 16.26).abs() < 0.05);

    // 인게임 권장 레벨은 인게임 공식 표기 레벨에 맞춰 "SC 15"로 안전하게 클램프됨
    let play_16 = vec![SessionPlayInfo {
        rating: 206.0,
        floor: 16.0,
        rate: 100.0,
        diff: Difficulty::SC,
        is_max_combo: true,
        updated_at: 1000,
    }];
    assert_eq!(
        derive_recommended_level(None, &play_16, Difficulty::SC, &empty_profile, 99.0),
        Some("SC 15".to_string())
    );
}

#[test]
fn test_recommended_level_with_different_target_rates() {
    use crate::service::recommend::scoring::{
        calculate_performance_rating, derive_recommended_level, derive_skill_profile,
        rating_to_effective_floor,
    };
    // SC 13 (13.0층) 99.0% 달성 시 Rating = 13.0 * (200 / 15) * 0.95 = 164.6667
    let rating = calculate_performance_rating(13.0, 99.0);
    assert!((rating - 164.6667).abs() < 0.01);

    // 4단계 target_rate에 따른 환산 난이도(Effective Floor) 변화 검증:
    // 97.0%: 164.6667 / (0.75 * 200/15) = 16.467 -> 상위 도전 레벨 (16.467 -> SC 15 clamp)
    let eff_97 = rating_to_effective_floor(rating, 97.0);
    assert!((eff_97 - 16.467).abs() < 0.05);

    // 99.0%: 164.6667 / (0.95 * 200/15) = 13.000 -> 기준 레벨 (SC 13)
    let eff_99 = rating_to_effective_floor(rating, 99.0);
    assert!((eff_99 - 13.0).abs() < 0.01);

    // 99.5%: 164.6667 / (0.975 * 200/15) = 12.667 -> SC 13
    let eff_99_5 = rating_to_effective_floor(rating, 99.5);
    assert!((eff_99_5 - 12.667).abs() < 0.05);

    // 100.0%: 164.6667 / (1.000 * 200/15) = 12.350 -> SC 12
    let eff_100 = rating_to_effective_floor(rating, 100.0);
    assert!((eff_100 - 12.350).abs() < 0.05);

    // Top 50 기반 SkillProfile 생성 및 derive_recommended_level 전체 흐름 검증
    let mut rank_map = HashMap::new();
    let mut rate_map = HashMap::new();
    for i in 1..=5 {
        rank_map.insert((i, Mode::B4, Difficulty::SC), i as usize);
        rate_map.insert((i, Mode::B4, Difficulty::SC), 99.0);
    }
    let top50 = crate::store::record_db::VArchiveTop50Summary {
        total_recorded_count: 5,
        cutoff_rating: rating,
        rank_map,
        rating_map: HashMap::new(),
        rate_map,
    };
    let find_floor = |_: i32, _: Mode, _: Difficulty| 13.0;

    // 97.0% 타깃: 실력 프로필 mu ~ 16.47 -> 권장 "SC 15"
    let profile_97 = derive_skill_profile(&top50, &find_floor, Mode::B4, 97.0);
    assert_eq!(
        derive_recommended_level(None, &[], Difficulty::SC, &profile_97, 97.0),
        Some("SC 15".to_string())
    );

    // 99.0% 타깃 (기본값): 실력 프로필 mu ~ 13.00 -> 권장 "SC 13"
    let profile_99 = derive_skill_profile(&top50, &find_floor, Mode::B4, 99.0);
    assert_eq!(
        derive_recommended_level(None, &[], Difficulty::SC, &profile_99, 99.0),
        Some("SC 13".to_string())
    );

    // 99.5% 타깃: 실력 프로필 mu ~ 12.67 -> 권장 "SC 13"
    let profile_99_5 = derive_skill_profile(&top50, &find_floor, Mode::B4, 99.5);
    assert_eq!(
        derive_recommended_level(None, &[], Difficulty::SC, &profile_99_5, 99.5),
        Some("SC 13".to_string())
    );

    // 100.0% 타깃: 실력 프로필 mu ~ 12.35 -> 권장 "SC 12"
    let profile_100 = derive_skill_profile(&top50, &find_floor, Mode::B4, 100.0);
    assert_eq!(
        derive_recommended_level(None, &[], Difficulty::SC, &profile_100, 100.0),
        Some("SC 12".to_string())
    );
}

#[test]
fn test_skill_profile_calibration_with_real_rate_map() {
    // 실제 Floor 12.0인 SC 곡에서 99.8%를 기록한 케이스 5개
    let mut rank_map = HashMap::new();
    let mut rate_map = HashMap::new();
    let mut rating_map = HashMap::new();

    for i in 1..=5 {
        rank_map.insert((i, Mode::B4, Difficulty::SC), i as usize);
        rate_map.insert((i, Mode::B4, Difficulty::SC), 99.8);
        // V-Archive 서버에서 185.0점(왜곡치)을 주더라도
        rating_map.insert((i, Mode::B4, Difficulty::SC), 185.0);
    }

    let top50 = crate::store::record_db::VArchiveTop50Summary {
        total_recorded_count: 5,
        cutoff_rating: 185.0,
        rank_map,
        rating_map,
        rate_map,
    };
    let find_floor = |_: i32, _: Mode, _: Difficulty| 12.0;

    // 99.5% 타깃 기준: 12.0 * (rate_ratio(99.8) / rate_ratio(99.5))
    // = 12.0 * (0.990 / 0.975) = 12.18층
    let profile = derive_skill_profile(&top50, &find_floor, Mode::B4, 99.5);

    // V-Archive 레이팅(185점 -> 14층 뻥튀기) 대신 실질 12.18층으로 정확하게 계산됨을 검증!
    assert_eq!(profile.sc.sample_count, 5);
    assert!((profile.sc.mu - 12.18).abs() < 0.05);

    let rec_lvl = derive_recommended_level(None, &[], Difficulty::SC, &profile, 99.5);
    assert_eq!(rec_lvl, Some("SC 12".to_string()));
}

use super::{DetectionPipeline, JacketMatchStatus, SleepHint};
use crate::jacket_index::{JacketHit, JacketIndex};
use overmax_frame::CapturedFrame;

fn jacket(song_id: i32) -> JacketHit {
    JacketHit {
        song_id,
        similarity: 1.0,
    }
}

/// 자켓이 하나도 없는 인덱스.
struct StubJacketIndex;

impl JacketIndex for StubJacketIndex {
    fn is_ready(&self) -> bool {
        false
    }
    fn match_jacket(&self, _: &overmax_frame::ImageRegion) -> Option<JacketHit> {
        None
    }
}

fn replay_result_observations(
    pipeline: &mut DetectionPipeline<StubJacketIndex>,
    now: f64,
    rate: f32,
    is_max_combo: bool,
) -> Vec<overmax_core::VerifiedPlayEvent> {
    replay_result_observations_with_frame(pipeline, &blank_frame(), now, rate, is_max_combo)
}

fn replay_result_observations_with_frame(
    pipeline: &mut DetectionPipeline<StubJacketIndex>,
    frame: &CapturedFrame,
    now: f64,
    rate: f32,
    is_max_combo: bool,
) -> Vec<overmax_core::VerifiedPlayEvent> {
    let mut events = Vec::new();
    for tick in 0..10 {
        let scene = pipeline.commit_scene(overmax_core::SceneType::ResultFreestyle);
        if scene.is_result() {
            pipeline.rois.update_window_size(frame.width, frame.height);
            pipeline.rois.set_scene(scene);
            pipeline.play_state.seed_result_observation_for_test(
                frame,
                &pipeline.rois,
                (7, overmax_core::Mode::B4, overmax_core::Difficulty::NM),
                rate,
                is_max_combo,
            );
        }
        pipeline.current_jacket = Some(jacket(7));
        let out = pipeline.process_frame_with_scene(frame, scene, now + f64::from(tick));
        if let Some(event) = out.event {
            assert!(out.state.is_stable);
            assert_eq!(out.stable_hits, 5);
            events.push(event);
        }
    }
    events
}

#[test]
fn repeat_play_after_unknown_gameplay_emits_another_completion() {
    let frame = CapturedFrame {
        width: 2560,
        height: 1440,
        bgra: vec![0; 2560 * 1440 * 4],
    };
    assert!(!crate::templates::gameplay_scene::supports_frame(&frame));
    for resume_before_replay in [false, true] {
        for (rate, is_max_combo) in [(99.86, true), (99.5, false)] {
            let mut pipeline = DetectionPipeline::with_jacket_index(StubJacketIndex);
            assert_eq!(
                replay_result_observations_with_frame(&mut pipeline, &frame, 10.0, 99.86, true)
                    .len(),
                1
            );

            if resume_before_replay {
                pipeline.suspend();
                pipeline.detect(&frame, 160.0);
                assert!(replay_result_observations_with_frame(
                    &mut pipeline,
                    &frame,
                    170.0,
                    99.86,
                    true
                )
                .is_empty());
                assert_eq!(pipeline.play_state.stable_hits(), 5);
            }

            // F5 from a result skips selection. Unsupported gameplay stays
            // Unknown, but sustained misses still close the previous play.
            for now in [200.0, 202.0, 204.0, 206.0] {
                let output = pipeline.detect(&frame, now);
                assert_eq!(pipeline.last_scene, overmax_core::SceneType::Unknown);
                assert!(output.event.is_none());
            }
            assert!(!pipeline.hysteresis.is_active);
            assert_eq!(pipeline.play_state.stable_hits(), 0);

            let events = replay_result_observations_with_frame(
                &mut pipeline,
                &frame,
                370.0,
                rate,
                is_max_combo,
            );
            assert_eq!(
                events.len(),
                1,
                "a repeat play must emit even without an improvement (resumed: {resume_before_replay})"
            );
            assert_eq!(events[0].rate, rate);
            assert_eq!(events[0].is_max_combo, is_max_combo);
        }
    }
}

#[test]
fn result_resume_revalidates_without_emitting_a_second_completion() {
    let mut pipeline = DetectionPipeline::with_jacket_index(StubJacketIndex);
    assert_eq!(
        replay_result_observations(&mut pipeline, 10.0, 99.86, true).len(),
        1
    );

    pipeline.suspend();
    assert_eq!(pipeline.play_state.stable_hits(), 0);
    assert!(pipeline.play_state.detected_cache_is_empty_for_test());
    assert!(pipeline.current_jacket.is_none());
    let unknown = pipeline.detect(&blank_frame(), 160.0);
    assert!(unknown.suspended);
    assert!(!unknown.state.is_stable);
    assert!(unknown.state.context.is_none());
    assert!(unknown.event.is_none());

    let events = replay_result_observations(&mut pipeline, 170.0, 99.86, true);
    assert!(
        events.is_empty(),
        "the same result after Alt-Tab is not a second play"
    );
    assert_eq!(pipeline.play_state.stable_hits(), 5);
}

#[test]
fn result_completion_rearms_after_a_new_play_or_target_reset() {
    use overmax_core::SceneType;
    for boundary in [
        SceneType::Gameplay,
        SceneType::Freestyle,
        SceneType::Unknown,
    ] {
        let mut pipeline = DetectionPipeline::with_jacket_index(StubJacketIndex);
        assert_eq!(
            replay_result_observations(&mut pipeline, 10.0, 99.86, true).len(),
            1
        );
        pipeline.suspend();
        if boundary == SceneType::Unknown {
            // A new capture session/target invalidates the completed event too.
            pipeline.reset();
        } else {
            for tick in 0..4 {
                let scene = pipeline.commit_scene(boundary);
                pipeline.process_frame_with_scene(&blank_frame(), scene, 160.0 + f64::from(tick));
            }
        }
        assert_eq!(
            replay_result_observations(&mut pipeline, 170.0, 99.86, true).len(),
            1,
            "the same score from a new play/target must still be recorded: {boundary:?}"
        );
    }
}

#[test]
fn result_resume_still_emits_verified_rate_and_max_combo_improvements() {
    let mut pipeline = DetectionPipeline::with_jacket_index(StubJacketIndex);
    assert_eq!(
        replay_result_observations(&mut pipeline, 10.0, 99.5, false).len(),
        1
    );
    for (now, rate, is_max_combo) in [(170.0, 99.86, false), (330.0, 99.86, true)] {
        pipeline.suspend();
        pipeline.detect(&blank_frame(), now - 10.0);
        let events = replay_result_observations(&mut pipeline, now, rate, is_max_combo);
        assert_eq!(events.len(), 1);
        assert_eq!(events[0].rate, rate);
        assert_eq!(events[0].is_max_combo, is_max_combo);
    }
}

#[test]
fn replace_image_db_keeps_recognition_history() {
    let mut pipeline = DetectionPipeline::with_jacket_index(StubJacketIndex);
    pipeline.current_jacket = Some(jacket(42));
    pipeline.last_scene = overmax_core::SceneType::Gameplay;

    pipeline.replace_jacket_index(StubJacketIndex);

    assert_eq!(pipeline.current_song_id(), Some(42));
    assert_eq!(pipeline.last_scene, overmax_core::SceneType::Gameplay);
}

#[test]
fn ingame_scenes_share_result_commitment_and_break_on_misses() {
    use overmax_core::SceneType;
    let mut pipeline = DetectionPipeline::with_jacket_index(StubJacketIndex);
    assert_eq!(
        pipeline.commit_scene(SceneType::Gameplay),
        SceneType::Unknown
    );
    assert_eq!(
        pipeline.commit_scene(SceneType::Gameplay),
        SceneType::Gameplay
    );
    assert_eq!(pipeline.commit_scene(SceneType::Paused), SceneType::Unknown);
    assert_eq!(
        pipeline.commit_scene(SceneType::Unknown),
        SceneType::Unknown
    );
    assert_eq!(pipeline.commit_scene(SceneType::Paused), SceneType::Unknown);
    assert_eq!(pipeline.commit_scene(SceneType::Paused), SceneType::Paused);
    pipeline.reset();
    assert_eq!(pipeline.commit_scene(SceneType::Paused), SceneType::Unknown);
}

/// 어떤 그림이든 7번 곡으로 아는 인덱스. 찾은 횟수를 센다.
#[derive(Default)]
struct OneSongIndex {
    searches: std::cell::Cell<u32>,
}

impl JacketIndex for OneSongIndex {
    fn is_ready(&self) -> bool {
        true
    }
    fn match_jacket(&self, _: &overmax_frame::ImageRegion) -> Option<JacketHit> {
        self.searches.set(self.searches.get() + 1);
        Some(jacket(7))
    }
}

/// 4B 색 띠가 있어 프리스타일 결과창으로 읽히는 화면.
fn result_frame() -> CapturedFrame {
    let mut frame = blank_frame();
    for y in 0..96 {
        for x in 60..66 {
            let i = (y * 1920 + x) * 4;
            frame.bgra[i..i + 3].copy_from_slice(&[0x76, 0xD4, 0x34]);
        }
    }
    // 자켓 자리는 다른 화면의 자켓 자리와 달라 보여야 한다
    for y in 14..74 {
        for x in 705..765 {
            frame.bgra[(y * 1920 + x) * 4 + 1] = 200;
        }
    }
    frame
}

/// 화면을 찾을 때 자켓도 찾았으므로, 확정된 뒤 같은 자켓을 또 찾지 않는다.
#[test]
fn a_new_screen_does_not_search_its_jacket_again() {
    let result = result_frame();
    let mut pipeline = DetectionPipeline::with_jacket_index(OneSongIndex::default());
    pipeline.detect(&result, 10.0);
    pipeline.detect(&result, 11.0);
    let searches = pipeline.jacket_index.searches.get();
    let out = pipeline.detect(&result, 11.5);
    assert!(out.is_result);
    assert_eq!(out.jacket_status, JacketMatchStatus::Unchanged);
    assert_eq!(pipeline.jacket_index.searches.get(), searches);
    assert_eq!(searches, 2, "화면을 찾은 두 번뿐이어야 한다");
    // 화면을 찾으며 얻은 유사도도 곡과 함께 남는다
    assert_eq!(out.current_song_id, Some(7));
    assert_eq!(out.top_jacket_similarity, Some(1.0));
}

/// 처음 들어간 결과창은 두 번 확인하지만, 잠깐 가려졌다 돌아온 결과창은 바로 이어 간다.
/// 다시 확인하느라 화면을 나간 것으로 치면 같은 플레이의 완료 이벤트가 한 번 더 나간다.
#[test]
fn a_result_screen_hidden_for_a_moment_needs_no_second_look() {
    use overmax_core::SceneType;
    let hidden = blank_frame();
    let result = result_frame();

    // (못 본 횟수, 돌아온 첫 화면에서 바로 인정하는가)
    for (misses, at_once) in [(1, true), (2, true), (3, false)] {
        let mut pipeline = DetectionPipeline::with_jacket_index(OneSongIndex::default());
        let mut now = 10.0;
        let mut look = |pipeline: &mut DetectionPipeline<OneSongIndex>, frame| {
            now += 2.1; // 가장 긴 폴링 주기(2초)보다 길어 매번 화면을 새로 본다
            pipeline.detect(frame, now)
        };
        assert!(!look(&mut pipeline, &result).is_result);
        for _ in 0..4 {
            assert!(look(&mut pipeline, &result).is_result);
        }
        for i in 1..=misses {
            let out = look(&mut pipeline, &hidden);
            assert_eq!(out.is_song_select, i < 3, "{i} misses");
        }
        assert_eq!(look(&mut pipeline, &result).is_result, at_once, "{misses}");
        assert!(look(&mut pipeline, &result).is_result);
        assert_eq!(pipeline.rois.current_scene(), SceneType::ResultFreestyle);
    }
}

#[test]
fn unsupported_format_switch_invalidates_ingame_history_even_on_cached_tick() {
    use overmax_core::SceneType;
    let mut pipeline = DetectionPipeline::with_jacket_index(StubJacketIndex);
    pipeline.commit_scene(SceneType::Gameplay);
    pipeline.commit_scene(SceneType::Gameplay);
    pipeline.last_scene_check_ts = 10.0;
    let unsupported = CapturedFrame {
        width: 1280,
        height: 720,
        bgra: vec![0; 1280 * 720 * 4],
    };
    let output = pipeline.detect(&unsupported, 10.01);
    assert_eq!(output.state.scene, SceneType::Unknown);
    assert_eq!(pipeline.scene_streak, 0);
    assert_eq!(
        pipeline.commit_scene(SceneType::Gameplay),
        SceneType::Unknown
    );
}

#[test]
fn incomplete_capture_clears_scene_before_any_pixel_reader_runs() {
    use overmax_core::SceneType;
    let mut pipeline = DetectionPipeline::with_jacket_index(StubJacketIndex);
    pipeline.commit_scene(SceneType::Gameplay);
    pipeline.commit_scene(SceneType::Gameplay);
    let frame = CapturedFrame {
        width: 1920,
        height: 1080,
        bgra: vec![0; 16],
    };
    let output = pipeline.detect(&frame, 100.0);
    assert_eq!(output.state.scene, SceneType::Unknown);
    assert_eq!(output.event, None);
    assert_eq!(pipeline.scene_streak, 0);
}

#[test]
fn ingame_candidate_closes_record_path_before_scene_is_confirmed() {
    use overmax_core::SceneType;
    let mut pipeline = DetectionPipeline::with_jacket_index(StubJacketIndex);
    let frame = blank_frame();
    pipeline.last_scene = SceneType::ResultFreestyle;
    pipeline.rois.set_scene(SceneType::ResultFreestyle);
    pipeline.hysteresis.update(true);
    pipeline.hysteresis.update(true);
    pipeline.current_jacket = Some(jacket(42));
    let scene = pipeline.commit_scene(SceneType::Gameplay);
    let first = pipeline.process_frame_with_scene(&frame, scene, 10.0);
    assert_eq!(first.state.scene, SceneType::Unknown);
    assert!(!first.is_song_select);
    assert!(!first.is_result);
    assert_eq!(first.current_song_id, None);
    assert_eq!(first.event, None);
    assert_eq!(first.jacket_status, JacketMatchStatus::NotSongSelect);

    // Cached ticks cannot confirm the pending candidate.
    let cached = pipeline.process_frame_cached(&frame, 10.1);
    assert_eq!(cached.state.scene, SceneType::Unknown);
    assert_eq!(pipeline.scene_streak, 1);
    let scene = pipeline.commit_scene(SceneType::Gameplay);
    let confirmed = pipeline.process_frame_with_scene(&frame, scene, 11.5);
    assert_eq!(confirmed.state.scene, SceneType::Gameplay);
    assert!(confirmed.scene_detected);
    assert!(!confirmed.is_song_select);
    assert!(!confirmed.state.is_stable);
    assert_eq!(confirmed.state.context, None);
    assert_eq!(confirmed.event, None);
    // Preserve relaxed capture scheduling during sustained play.
    assert_eq!(
        pipeline.process_frame_cached(&frame, 14.0).sleep_hint,
        SleepHint::Relaxed
    );
    let scene = pipeline.commit_scene(SceneType::Freestyle);
    pipeline.process_frame_with_scene(&frame, scene, 15.0);
    let recovered = pipeline.process_frame_with_scene(&frame, scene, 15.3);
    assert!(recovered.is_song_select);
}

#[test]
fn ingame_confirmation_uses_next_capture_then_restores_relaxed_polling() {
    use overmax_core::SceneType;
    let mut pipeline = DetectionPipeline::with_jacket_index(StubJacketIndex);
    let mut gameplay = blank_frame();
    for y in (80..=336).step_by(32) {
        for x in [705, 1214] {
            gameplay.bgra[(y * 1920 + x) * 4] = 255;
        }
    }
    let mut paused = blank_frame();
    let title = crate::templates::gameplay_scene::PAUSE_TITLE[0];
    for (i, &gray) in title.iter().enumerate() {
        let offset = ((177 + i / 148) * 1920 + 731 + i % 148) * 4;
        paused.bgra[offset..offset + 3].fill(gray);
    }
    pipeline.unknown_since = Some(0.0);
    for (frame, start, expected) in [
        (&gameplay, 10.0, SceneType::Gameplay),
        (&paused, 14.0, SceneType::Paused),
        (&gameplay, 18.0, SceneType::Gameplay),
    ] {
        let first = pipeline.detect(frame, start);
        assert_eq!(first.state.scene, SceneType::Unknown);
        assert_eq!(first.sleep_hint, SleepHint::Relaxed);
        assert_eq!(first.state.context, None);
        assert_eq!(first.event, None);

        let cached = pipeline.detect(frame, start + 0.99);
        assert_eq!(cached.state.scene, SceneType::Unknown);
        assert_eq!(pipeline.scene_streak, 1);
        assert_eq!(pipeline.last_scene_check_ts, start);

        let confirmed = pipeline.detect(frame, start + 1.0);
        assert_eq!(confirmed.state.scene, expected);
        assert_eq!(confirmed.sleep_hint, SleepHint::Relaxed);
        assert!(!confirmed.is_song_select);
        assert!(!confirmed.state.is_stable);
        assert_eq!(confirmed.state.context, None);
        assert_eq!(confirmed.event, None);

        assert_eq!(pipeline.detect(frame, start + 2.0).state.scene, expected);
        assert_eq!(pipeline.last_scene_check_ts, start + 1.0);
        assert_eq!(pipeline.detect(frame, start + 2.5).state.scene, expected);
        assert_eq!(pipeline.last_scene_check_ts, start + 2.5);
    }
}

#[test]
fn failed_confirmation_clears_candidate_and_result_timing_stays_unchanged() {
    use overmax_core::SceneType;
    let mut pipeline = DetectionPipeline::with_jacket_index(StubJacketIndex);
    let frame = blank_frame();
    pipeline.unknown_since = Some(0.0);
    pipeline.commit_scene(SceneType::Gameplay);
    pipeline.last_scene_check_ts = 10.0;
    assert_eq!(
        pipeline.detect(&frame, 11.0).state.scene,
        SceneType::Unknown
    );
    assert_eq!(pipeline.scene_streak, 0);
    assert_eq!(pipeline.pending_scene, SceneType::Unknown);
    pipeline.detect(&frame, 12.0);
    assert_eq!(pipeline.last_scene_check_ts, 11.0);
    pipeline.detect(&frame, 12.5);
    assert_eq!(pipeline.last_scene_check_ts, 12.5);

    pipeline.commit_scene(SceneType::ResultFreestyle);
    pipeline.detect(&frame, 13.5);
    assert_eq!(pipeline.last_scene_check_ts, 12.5);
    assert_eq!(pipeline.scene_streak, 1);
    pipeline.detect(&frame, 14.0);
    assert_eq!(pipeline.last_scene_check_ts, 14.0);
    assert_eq!(pipeline.scene_streak, 0);

    pipeline.reset();
    pipeline.unknown_since = Some(20.0);
    pipeline.commit_scene(SceneType::Gameplay);
    pipeline.last_scene_check_ts = 20.0;
    pipeline.detect(&frame, 20.31);
    assert_eq!(pipeline.last_scene_check_ts, 20.31);
    assert_eq!(pipeline.scene_streak, 0);
}

#[test]
fn scene_poll_miss_flips_to_unknown_and_records_diag() {
    let mut pipeline = DetectionPipeline::with_jacket_index(StubJacketIndex);
    let frame = blank_frame();
    use overmax_core::SceneType;

    pipeline.last_scene = SceneType::Freestyle;
    pipeline.hysteresis.is_active = true;
    pipeline.rois.set_scene(SceneType::Freestyle);

    // 파싱 실패 시 Unknown 전환 + 진단 지표(거절 단계) 집계 확인
    let out = pipeline.detect(&frame, 10.0);
    assert_eq!(pipeline.last_scene, SceneType::Unknown);
    assert_eq!(out.sleep_hint, SleepHint::Active);

    let snap = pipeline.stats.maybe_take_snapshot(0.0).unwrap();
    assert_eq!(snap.scene_poll_misses, 1);
    assert_eq!(snap.scene_miss_band_rejects, 1);
}

#[test]
fn sleep_hint_is_active_during_unknown_warmup_and_relaxed_after() {
    let mut pipeline = DetectionPipeline::with_jacket_index(StubJacketIndex);
    let frame = blank_frame();
    use overmax_core::SceneType;

    // Unknown 진입 초기(<3s): 고속 폴링 유지로 씬 전환 반응성 확보
    let warmup = pipeline.process_frame_with_scene(&frame, SceneType::Unknown, 1.0);
    assert_eq!(warmup.sleep_hint, SleepHint::Active);
    let late_warmup = pipeline.process_frame_with_scene(&frame, SceneType::Unknown, 2.9);
    assert_eq!(late_warmup.sleep_hint, SleepHint::Active);

    // 장기 Unknown(>=3s): 완화 주기 전환으로 캡처 비용 절감
    let relaxed = pipeline.process_frame_with_scene(&frame, SceneType::Unknown, 4.0);
    assert_eq!(relaxed.sleep_hint, SleepHint::Relaxed);

    // 씬 신호 복귀 시 즉시 Active 복원
    let recovered = pipeline.process_frame_with_scene(&frame, SceneType::Freestyle, 5.0);
    assert_eq!(recovered.sleep_hint, SleepHint::Active);
}

#[test]
fn stays_detecting_until_hysteresis_activates() {
    let mut pipeline = DetectionPipeline::with_jacket_index(StubJacketIndex);
    let frame = blank_frame();
    use overmax_core::SceneType;

    let first = pipeline.process_frame_with_scene(&frame, SceneType::Freestyle, 1.0);
    let second = pipeline.process_frame_with_scene(&frame, SceneType::Freestyle, 2.0);

    assert!(!first.is_song_select);
    assert_eq!(first.jacket_status, JacketMatchStatus::NotSongSelect);
    assert!(second.is_song_select);
    assert_eq!(second.jacket_status, JacketMatchStatus::DbNotReady);
}

#[test]
fn resets_state_when_song_select_is_lost() {
    let mut pipeline = DetectionPipeline::with_jacket_index(StubJacketIndex);
    let frame = blank_frame();
    use overmax_core::SceneType;

    for idx in 0..2 {
        pipeline.process_frame_with_scene(&frame, SceneType::Freestyle, idx as f64);
    }
    let output = pipeline.process_frame_with_scene(&frame, SceneType::Unknown, 10.0);

    assert!(output.is_song_select);
    assert!(output.state.context.is_none());
}

#[test]
fn cached_frames_do_not_repeat_a_scene_miss() {
    let mut pipeline = DetectionPipeline::with_jacket_index(StubJacketIndex);
    let frame = blank_frame();
    use overmax_core::SceneType;

    pipeline.process_frame_with_scene(&frame, SceneType::Freestyle, 1.0);
    pipeline.process_frame_with_scene(&frame, SceneType::Freestyle, 2.0);
    let miss = pipeline.process_frame_with_scene(&frame, SceneType::Unknown, 3.0);
    assert!(miss.is_song_select);
    assert!(!miss.is_leaving);

    for now in [3.1, 3.2, 3.3, 3.4] {
        let cached = pipeline.process_frame_cached(&frame, now);
        assert!(cached.is_song_select);
        assert!(!cached.is_leaving);
    }
}

#[test]
fn cached_frames_do_not_complete_scene_entry() {
    let mut pipeline = DetectionPipeline::with_jacket_index(StubJacketIndex);
    let frame = blank_frame();
    use overmax_core::SceneType;

    let fresh = pipeline.process_frame_with_scene(&frame, SceneType::Freestyle, 1.0);
    pipeline.last_scene = SceneType::Freestyle;
    let cached = pipeline.process_frame_cached(&frame, 1.1);
    let second_fresh = pipeline.process_frame_with_scene(&frame, SceneType::Freestyle, 1.2);

    assert!(!fresh.is_song_select);
    assert!(!cached.is_song_select);
    assert!(second_fresh.is_song_select);
}

#[test]
fn reset_clears_result_cache_and_roi_scene() {
    use overmax_core::SceneType;

    let mut pipeline = DetectionPipeline::with_jacket_index(StubJacketIndex);
    pipeline.rois.set_scene(SceneType::ResultFreestyle);
    pipeline.play_state.seed_detected_cache_for_test();

    pipeline.reset();

    assert_eq!(pipeline.rois.current_scene(), SceneType::Unknown);
    assert!(pipeline.play_state.detected_cache_is_empty_for_test());
}

#[test]
fn song_select_emits_verified_event_once_across_stable_frames() {
    use overmax_core::SceneType;
    use overmax_frame::RoiRect;

    let mut pipeline = DetectionPipeline::with_jacket_index(StubJacketIndex);
    let mut frame = blank_frame();
    let mut paint = |r: RoiRect, bgr: [u8; 3]| {
        for y in r.y1..r.y2 {
            for x in r.x1..r.x2 {
                let i = ((y * frame.width + x) * 4) as usize;
                frame.bgra[i..i + 3].copy_from_slice(&bgr);
                frame.bgra[i + 3] = 255;
            }
        }
    };
    paint(
        RoiRect {
            x1: 80,
            y1: 130,
            x2: 85,
            y2: 135,
        },
        [0x55, 0x4F, 0x2D],
    ); // 4B
    paint(
        RoiRect {
            x1: 98,
            y1: 488,
            x2: 208,
            y2: 516,
        },
        [0xDC, 0xDC, 0xDC],
    ); // NORMAL
    crate::play_state::paint_song_select_rate_zero(&mut frame); // 기록 없음 = 0.00%

    let mut stable = 0;
    let mut events = 0;
    for i in 0..30 {
        // 이미지 DB가 없으므로 곡 ID는 매 프레임 주입 (화면 이탈 시 초기화되기 때문)
        pipeline.current_jacket = Some(jacket(7));
        let out = pipeline.process_frame_with_scene(
            &frame,
            SceneType::Freestyle,
            10.0 + f64::from(i) * 0.1,
        );
        stable += usize::from(out.state.is_stable);
        events += usize::from(out.event.is_some());
    }
    assert!(stable > 1, "선곡 화면이 안정화되어야 검증 가능");
    assert_eq!(events, 1, "안정 상태에서 동일 패턴 이벤트가 중복 방출됨");
}

fn blank_frame() -> CapturedFrame {
    CapturedFrame {
        width: 1920,
        height: 1080,
        bgra: vec![0; 1920 * 1080 * 4],
    }
}

#[test]
fn gameplay_atlas_and_full_frame_return_same_candidate_for_equivalent_evidence() {
    use overmax_core::SceneType;
    let mut rois = crate::roi::RoiManager::new(1920, 1080);
    let mut full = CapturedFrame {
        width: 1920,
        height: 1080,
        bgra: vec![0; 1920 * 1080 * 4],
    };
    for y in (80..=336).step_by(32) {
        for x in [705, 1214] {
            full.bgra[(y * 1920 + x) * 4] = 255;
        }
    }
    assert_eq!(
        crate::templates::gameplay_scene::read_scene(&full, &rois),
        SceneType::Gameplay
    );
    let atlas = CapturedFrame {
        width: 512,
        height: 512,
        bgra: vec![0; 512 * 512 * 4],
    };
    rois.update_window_size(atlas.width, atlas.height);
    assert!(crate::templates::gameplay_scene::supports_frame(&atlas));
    assert_eq!(
        crate::templates::gameplay_scene::read_scene(&atlas, &rois),
        SceneType::Unknown
    );
}

#[test]
fn cached_tick_with_unsupported_frame_resets_ingame_to_unknown() {
    use overmax_core::SceneType;
    let mut pipeline = DetectionPipeline::with_jacket_index(StubJacketIndex);
    pipeline.commit_scene(SceneType::Gameplay);
    pipeline.commit_scene(SceneType::Gameplay);
    pipeline.last_scene_check_ts = 10.0;
    let unsupported = CapturedFrame {
        width: 1280,
        height: 720,
        bgra: vec![0; 1280 * 720 * 4],
    };
    let output = pipeline.detect(&unsupported, 10.01);
    assert_eq!(output.state.scene, SceneType::Unknown);
    assert_eq!(pipeline.scene_streak, 0);
    assert_eq!(
        pipeline.commit_scene(SceneType::Gameplay),
        SceneType::Unknown
    );
}

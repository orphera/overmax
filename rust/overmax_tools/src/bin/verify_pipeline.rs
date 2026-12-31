//! 스크린샷을 감지 파이프라인에 넣어 앱이 무엇으로 읽는지 본다.
//!
//! 사용법: `verify_pipeline [이미지 폴더 또는 파일]... (기본: scratch의 폴더 다섯)`
//!
//! 결과는 표준 출력으로 적는다. 저장하려면 파일로 돌린다. 디버그 빌드에서는 판독기의
//! 확인용 글이 표준 오류로 함께 나온다. 읽지 못한 폴더나 파일이 있거나 읽은 것이 없으면 1로 끝난다.

use overmax_core::SceneType;
use overmax_data::{ImageIndexDb, Settings};
use overmax_detect::{build_virtual_atlas_for_side, STABLE_READS};
use overmax_engine::DetectionPipeline;
use overmax_frame::CapturedFrame;
use overmax_tools::{image_files, load_frame};
use serde_json::Value;
use std::collections::HashMap;
use std::path::Path;
use std::process::ExitCode;

/// 화면 확인과 rate 판독의 최소 간격보다 길다.
const READ_INTERVAL_SEC: f64 = 0.5;

const DEFAULT_TARGETS: [&str; 5] = [
    "scratch/freestyle_songselect",
    "scratch/openmatch_songselect",
    "scratch/freestyle_results",
    "scratch/openmatch3_results",
    "scratch/other_screenshots",
];

#[derive(PartialEq)]
struct Verdict {
    scene: SceneType,
    song_id: String,
    title: String,
    mode: String,
    diff: String,
    info: String,
}

impl Verdict {
    fn describe(&self) -> String {
        format!(
            "Scene={:?}, SongID={:<5} ({}) | Mode={}, Diff={}, Info={}",
            self.scene, self.song_id, self.title, self.mode, self.diff, self.info
        )
    }
}

fn run_detection(
    pipeline: &mut DetectionPipeline,
    mut next_frame: impl FnMut(&DetectionPipeline) -> CapturedFrame,
    mut now: f64,
    song_titles: &HashMap<i32, String>,
) -> Verdict {
    pipeline.reset();
    let mut read = |pipeline: &mut DetectionPipeline| {
        now += READ_INTERVAL_SEC;
        let frame = next_frame(pipeline);
        pipeline.detect(&frame, now)
    };
    // 화면을 알아보는 첫 번에 더해, 앱이 확정하는 데 필요한 만큼 읽는다.
    for _ in 0..STABLE_READS {
        read(pipeline);
    }
    let out = read(pipeline);
    let song_id = match out.current_song_id {
        Some(id) => id.to_string(),
        None => "None".to_string(),
    };
    let title = out
        .current_song_id
        .and_then(|id| song_titles.get(&id))
        .cloned()
        .unwrap_or("None".to_string());

    let mut mode = "None".to_string();
    let mut diff = "None".to_string();
    let mut info = "None".to_string();
    if let Some(ref ctx) = out.state.context {
        mode = ctx.mode.to_string();
        diff = ctx.diff.to_string();
        let max_combo = if ctx.is_max_combo { " (MAX COMBO)" } else { "" };
        let unconfirmed = if out.state.is_stable {
            ""
        } else {
            " (not confirmed)"
        };
        info = format!("{:.2}%{max_combo}{unconfirmed}", ctx.rate);
    }

    Verdict {
        scene: out.state.scene,
        song_id,
        title,
        mode,
        diff,
        info,
    }
}

fn load_song_titles(path: &str) -> HashMap<i32, String> {
    let songs: Vec<Value> = std::fs::read_to_string(path)
        .ok()
        .and_then(|text| serde_json::from_str(&text).ok())
        .unwrap_or_default();
    songs
        .iter()
        .filter_map(|song| {
            let id = song.get("title")?.as_i64()? as i32;
            Some((id, song.get("name")?.as_str()?.to_string()))
        })
        .collect()
}

fn main() -> ExitCode {
    let song_titles = load_song_titles("cache/songs.json");
    let threshold = Settings::default().jacket_matcher.similarity_threshold;
    let mut image_db = ImageIndexDb::new("cache/image_index.db", threshold as f32);
    if image_db.load().is_err() {
        eprintln!("cannot load cache/image_index.db");
        return ExitCode::FAILURE;
    }
    let mut pipeline = DetectionPipeline::new(image_db);

    let mut targets: Vec<String> = std::env::args().skip(1).collect();
    if targets.is_empty() {
        targets = DEFAULT_TARGETS.map(String::from).to_vec();
    }

    let mut now = 0.0;
    let mut checked = 0;
    let mut failed = 0;
    let mut atlas_mismatches = 0;
    for target in &targets {
        let path = Path::new(target);
        if !path.exists() {
            eprintln!("{target}: not found");
            failed += 1;
            continue;
        }
        println!("== {target}");
        for file in image_files(path) {
            let Some(frame) = load_frame(&file) else {
                failed += 1;
                continue;
            };
            checked += 1;
            now += 10.0;

            // 실 캡처는 GPU 아틀라스(512x512) 경로를 타므로, 같은 프레임을 가상 아틀라스로도 판독해 비교한다.
            let full = run_detection(&mut pipeline, |_| frame.clone(), now, &song_titles);
            // 실 캡처처럼 매 프레임 직전에 파이프라인이 요청한 결과창 패널 쪽으로 만든다.
            let atlas = run_detection(
                &mut pipeline,
                |p| build_virtual_atlas_for_side(&frame, p.atlas_panel_side()),
                now + 5.0,
                &song_titles,
            );
            let name = file.file_name().unwrap_or_default().to_string_lossy();
            println!("{name}: {}", full.describe());
            if atlas != full {
                atlas_mismatches += 1;
                println!("  atlas differs: {}", atlas.describe());
            }
        }
    }
    println!("\natlas mismatches: {atlas_mismatches}");
    if failed == 0 && checked > 0 {
        ExitCode::SUCCESS
    } else {
        ExitCode::FAILURE
    }
}
